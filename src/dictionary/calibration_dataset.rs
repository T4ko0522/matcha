use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::{
    AzooKeyDictionaryEntry, CalibrationError, CalibrationEvaluation, CalibrationExample,
    CalibrationSplit, CalibrationSplitEvaluation, CostCalibrationModel, MozcDictionaryEntry,
    evaluate_calibration, fit_cost_calibration,
};
use crate::{ArtifactError, write_json_atomic};

static CALIBRATION_RUN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CalibrationDatasetConfig {
    pub schema_version: u32,
    pub split_schema_version: u32,
    pub seed: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationTeacher {
    pub reading: String,
    pub surface: String,
    pub source_cost: i32,
    pub target_value: f32,
    pub family_id: String,
    pub split: CalibrationSplit,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CalibrationDatasetSummary {
    pub source_entry_count: usize,
    pub target_entry_count: usize,
    pub excluded_special_label_entry_count: usize,
    pub excluded_invalid_target_entry_count: usize,
    pub excluded_ambiguous_source_cost_pair_count: usize,
    pub excluded_ambiguous_target_value_pair_count: usize,
    pub teacher_pair_count: usize,
    pub family_count: usize,
    pub train_teacher_count: usize,
    pub dev_teacher_count: usize,
    pub test_teacher_count: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CostCalibrationDataset {
    pub schema_version: u32,
    pub input_sha256: String,
    pub config: CalibrationDatasetConfig,
    pub teachers: Vec<CalibrationTeacher>,
    pub summary: CalibrationDatasetSummary,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CalibrationGateDecision {
    Pass,
    Hold,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationGate {
    pub decision: CalibrationGateDecision,
    pub mae_improved: bool,
    pub rmse_improved: bool,
    pub out_of_support_within_limit: bool,
    pub maximum_out_of_support_rate: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CostCalibrationRunSummary {
    pub dataset: CalibrationDatasetSummary,
    pub gate: CalibrationGate,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CostCalibrationArtifacts {
    pub dataset: CostCalibrationDataset,
    pub model: CostCalibrationModel,
    pub evaluation: CalibrationEvaluation,
    pub summary: CostCalibrationRunSummary,
}

#[derive(Debug, Error)]
pub enum CalibrationDatasetError {
    #[error(transparent)]
    Calibration(#[from] CalibrationError),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to access {path}: {source}")]
    FileSystem {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("calibration split seed must not be empty")]
    EmptySplitSeed,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Pair {
    reading: String,
    surface: String,
}

struct UnassignedTeacher {
    pair: Pair,
    source_cost: i32,
    target_value: f32,
}

struct TeacherExtraction {
    teachers: Vec<UnassignedTeacher>,
    excluded_special_labels: usize,
    excluded_invalid_targets: usize,
    ambiguous_source_pairs: usize,
    ambiguous_target_pairs: usize,
}

/// Builds exact-pair calibration teachers with component-disjoint splits.
///
/// # Errors
///
/// Returns an error when the deterministic split seed is empty.
pub fn build_cost_calibration_dataset(
    source_entries: &[MozcDictionaryEntry],
    target_entries: &[AzooKeyDictionaryEntry],
    config: CalibrationDatasetConfig,
) -> Result<CostCalibrationDataset, CalibrationDatasetError> {
    if config.seed.is_empty() {
        return Err(CalibrationDatasetError::EmptySplitSeed);
    }
    let input_sha256 = hash_inputs(source_entries, target_entries);
    let extraction = extract_teachers(source_entries, target_entries);
    let unassigned = extraction.teachers;

    let components = connected_components(&unassigned);
    let family_count = components.len();
    let mut teachers = Vec::with_capacity(unassigned.len());
    for component in components {
        let family_id = hash_family(&component, &unassigned);
        let split = split_family(&family_id, &config);
        for index in component {
            let teacher = &unassigned[index];
            teachers.push(CalibrationTeacher {
                reading: teacher.pair.reading.clone(),
                surface: teacher.pair.surface.clone(),
                source_cost: teacher.source_cost,
                target_value: teacher.target_value,
                family_id: family_id.clone(),
                split,
            });
        }
    }
    teachers.sort_by(|left, right| {
        left.reading
            .cmp(&right.reading)
            .then_with(|| left.surface.cmp(&right.surface))
    });
    let summary = CalibrationDatasetSummary {
        source_entry_count: source_entries.len(),
        target_entry_count: target_entries.len(),
        excluded_special_label_entry_count: extraction.excluded_special_labels,
        excluded_invalid_target_entry_count: extraction.excluded_invalid_targets,
        excluded_ambiguous_source_cost_pair_count: extraction.ambiguous_source_pairs,
        excluded_ambiguous_target_value_pair_count: extraction.ambiguous_target_pairs,
        teacher_pair_count: teachers.len(),
        family_count,
        train_teacher_count: count_split(&teachers, CalibrationSplit::Train),
        dev_teacher_count: count_split(&teachers, CalibrationSplit::Dev),
        test_teacher_count: count_split(&teachers, CalibrationSplit::Test),
    };
    Ok(CostCalibrationDataset {
        schema_version: config.schema_version,
        input_sha256,
        config,
        teachers,
        summary,
    })
}

fn extract_teachers(
    source_entries: &[MozcDictionaryEntry],
    target_entries: &[AzooKeyDictionaryEntry],
) -> TeacherExtraction {
    let excluded_special_labels = source_entries
        .iter()
        .filter(|entry| entry.source_label.is_some())
        .count();
    let excluded_invalid_targets = target_entries
        .iter()
        .filter(|entry| !entry.value.is_finite() || entry.value > 0.0)
        .count();
    let mut source_by_pair = BTreeMap::<Pair, BTreeSet<i32>>::new();
    for entry in source_entries
        .iter()
        .filter(|entry| entry.source_label.is_none())
    {
        source_by_pair
            .entry(Pair {
                reading: entry.reading_katakana.clone(),
                surface: entry.surface.clone(),
            })
            .or_default()
            .insert(entry.source_cost);
    }
    let mut target_by_pair = BTreeMap::<Pair, BTreeSet<u32>>::new();
    for entry in target_entries
        .iter()
        .filter(|entry| entry.value.is_finite() && entry.value <= 0.0)
    {
        target_by_pair
            .entry(Pair {
                reading: entry.ruby.clone(),
                surface: entry.word.clone(),
            })
            .or_default()
            .insert(entry.value.to_bits());
    }
    let mut result = TeacherExtraction {
        teachers: Vec::new(),
        excluded_special_labels,
        excluded_invalid_targets,
        ambiguous_source_pairs: 0,
        ambiguous_target_pairs: 0,
    };
    for (pair, source_costs) in source_by_pair {
        let Some(target_values) = target_by_pair.get(&pair) else {
            continue;
        };
        let source_is_ambiguous = source_costs.len() != 1;
        let target_is_ambiguous = target_values.len() != 1;
        result.ambiguous_source_pairs += usize::from(source_is_ambiguous);
        result.ambiguous_target_pairs += usize::from(target_is_ambiguous);
        if source_is_ambiguous || target_is_ambiguous {
            continue;
        }
        if let (Some(source_cost), Some(target_bits)) =
            (source_costs.first(), target_values.first())
        {
            result.teachers.push(UnassignedTeacher {
                pair,
                source_cost: *source_cost,
                target_value: f32::from_bits(*target_bits),
            });
        }
    }
    result
}

/// Builds, fits, evaluates, and gates one cost-calibration run.
///
/// # Errors
///
/// Returns an error when the generated train split is empty or calibration
/// fitting/evaluation rejects its inputs.
pub fn train_cost_calibration(
    source_entries: &[MozcDictionaryEntry],
    target_entries: &[AzooKeyDictionaryEntry],
    config: CalibrationDatasetConfig,
) -> Result<CostCalibrationArtifacts, CalibrationDatasetError> {
    let dataset = build_cost_calibration_dataset(source_entries, target_entries, config)?;
    let examples = dataset
        .teachers
        .iter()
        .map(|teacher| CalibrationExample {
            family_id: teacher.family_id.clone(),
            split: teacher.split,
            source_cost: teacher.source_cost,
            target_value: teacher.target_value,
        })
        .collect::<Vec<_>>();
    let model = fit_cost_calibration(&examples)?;
    let evaluation = evaluate_calibration(&model, &examples)?;
    let gate = evaluate_calibration_gate(&evaluation.dev);
    let summary = CostCalibrationRunSummary {
        dataset: dataset.summary.clone(),
        gate,
    };
    Ok(CostCalibrationArtifacts {
        dataset,
        model,
        evaluation,
        summary,
    })
}

/// Applies the fixed development gate against the train-mean baseline.
#[must_use]
pub fn evaluate_calibration_gate(dev: &CalibrationSplitEvaluation) -> CalibrationGate {
    let mae_improved = strictly_less(dev.model.mae, dev.train_mean_baseline.mae);
    let rmse_improved = strictly_less(dev.model.rmse, dev.train_mean_baseline.rmse);
    let out_of_support_within_limit = dev.model.out_of_support_rate <= 0.01;
    CalibrationGate {
        decision: if mae_improved && rmse_improved && out_of_support_within_limit {
            CalibrationGateDecision::Pass
        } else {
            CalibrationGateDecision::Hold
        },
        mae_improved,
        rmse_improved,
        out_of_support_within_limit,
        maximum_out_of_support_rate: 0.01,
    }
}

/// Atomically publishes dataset, model, evaluation, and summary JSON artifacts.
///
/// # Errors
///
/// Returns an error for an existing destination or filesystem/artifact failure.
pub fn write_cost_calibration_artifacts(
    output_directory: impl AsRef<Path>,
    artifacts: &CostCalibrationArtifacts,
) -> Result<(), CalibrationDatasetError> {
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(CalibrationDatasetError::OutputExists(
            output_directory.to_path_buf(),
        ));
    }
    let parent = output_directory.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| CalibrationDatasetError::FileSystem {
        path: parent.to_path_buf(),
        source,
    })?;
    let sequence = CALIBRATION_RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let staging = parent.join(format!(
        ".cost-calibration.{}.{}.partial",
        std::process::id(),
        sequence
    ));
    fs::create_dir(&staging).map_err(|source| CalibrationDatasetError::FileSystem {
        path: staging.clone(),
        source,
    })?;
    let result = (|| {
        write_json_atomic(staging.join("dataset.json"), &artifacts.dataset)?;
        write_json_atomic(staging.join("model.json"), &artifacts.model)?;
        write_json_atomic(staging.join("evaluation.json"), &artifacts.evaluation)?;
        write_json_atomic(staging.join("summary.json"), &artifacts.summary)?;
        fs::rename(&staging, output_directory).map_err(|source| {
            CalibrationDatasetError::FileSystem {
                path: output_directory.to_path_buf(),
                source,
            }
        })?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn connected_components(teachers: &[UnassignedTeacher]) -> Vec<Vec<usize>> {
    let mut union_find = UnionFind::new(teachers.len());
    let mut readings = BTreeMap::<&str, usize>::new();
    let mut surfaces = BTreeMap::<&str, usize>::new();
    for (index, teacher) in teachers.iter().enumerate() {
        if let Some(previous) = readings.insert(&teacher.pair.reading, index) {
            union_find.union(index, previous);
        }
        if let Some(previous) = surfaces.insert(&teacher.pair.surface, index) {
            union_find.union(index, previous);
        }
    }
    let mut components = BTreeMap::<usize, Vec<usize>>::new();
    for index in 0..teachers.len() {
        components
            .entry(union_find.find(index))
            .or_default()
            .push(index);
    }
    components.into_values().collect()
}

struct UnionFind {
    parents: Vec<usize>,
    ranks: Vec<u8>,
}

impl UnionFind {
    fn new(size: usize) -> Self {
        Self {
            parents: (0..size).collect(),
            ranks: vec![0; size],
        }
    }

    fn find(&mut self, item: usize) -> usize {
        if self.parents[item] != item {
            self.parents[item] = self.find(self.parents[item]);
        }
        self.parents[item]
    }

    fn union(&mut self, left: usize, right: usize) {
        let left = self.find(left);
        let right = self.find(right);
        if left == right {
            return;
        }
        if self.ranks[left] < self.ranks[right] {
            self.parents[left] = right;
        } else {
            self.parents[right] = left;
            if self.ranks[left] == self.ranks[right] {
                self.ranks[left] += 1;
            }
        }
    }
}

fn hash_family(component: &[usize], teachers: &[UnassignedTeacher]) -> String {
    let mut pairs = component
        .iter()
        .map(|index| &teachers[*index].pair)
        .collect::<Vec<_>>();
    pairs.sort();
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"matcha-calibration-family-v1");
    for pair in pairs {
        hash_field(&mut hasher, pair.reading.as_bytes());
        hash_field(&mut hasher, pair.surface.as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

fn split_family(family_id: &str, config: &CalibrationDatasetConfig) -> CalibrationSplit {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"matcha-calibration-split");
    hasher.update(config.split_schema_version.to_be_bytes());
    hash_field(&mut hasher, config.seed.as_bytes());
    hash_field(&mut hasher, family_id.as_bytes());
    let digest = hasher.finalize();
    let bucket = u64::from_be_bytes(digest[..8].try_into().expect("eight digest bytes")) % 100;
    match bucket {
        0..70 => CalibrationSplit::Train,
        70..85 => CalibrationSplit::Dev,
        _ => CalibrationSplit::Test,
    }
}

fn hash_inputs(source: &[MozcDictionaryEntry], target: &[AzooKeyDictionaryEntry]) -> String {
    let mut source_records = source
        .iter()
        .map(|entry| {
            (
                entry.reading_katakana.as_str(),
                entry.surface.as_str(),
                entry.source_cost,
                entry.source_label.as_deref(),
            )
        })
        .collect::<Vec<_>>();
    source_records.sort();
    let mut target_records = target
        .iter()
        .map(|entry| {
            (
                entry.ruby.as_str(),
                entry.word.as_str(),
                entry.value.to_bits(),
            )
        })
        .collect::<Vec<_>>();
    target_records.sort_unstable();
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"matcha-calibration-dataset-input-v1");
    for (reading, surface, cost, label) in source_records {
        hash_field(&mut hasher, reading.as_bytes());
        hash_field(&mut hasher, surface.as_bytes());
        hasher.update(cost.to_be_bytes());
        hash_field(&mut hasher, label.unwrap_or_default().as_bytes());
        hasher.update([u8::from(label.is_some())]);
    }
    hash_field(&mut hasher, b"azookey");
    for (reading, surface, value_bits) in target_records {
        hash_field(&mut hasher, reading.as_bytes());
        hash_field(&mut hasher, surface.as_bytes());
        hasher.update(value_bits.to_be_bytes());
    }
    format!("{:x}", hasher.finalize())
}

fn hash_field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(
        u64::try_from(bytes.len())
            .expect("field length fits UInt64")
            .to_be_bytes(),
    );
    hasher.update(bytes);
}

fn count_split(teachers: &[CalibrationTeacher], split: CalibrationSplit) -> usize {
    teachers
        .iter()
        .filter(|teacher| teacher.split == split)
        .count()
}

fn strictly_less(left: Option<f64>, right: Option<f64>) -> bool {
    matches!((left, right), (Some(left), Some(right)) if left < right)
}
