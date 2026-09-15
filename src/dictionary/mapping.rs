use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::{AzooKeyDictionaryEntry, MozcDictionaryEntry, MozcEntryDecision};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingSplitConfig {
    pub schema_version: u32,
    pub seed: String,
    pub bucket_count: u32,
    pub train_buckets: u32,
    pub dev_buckets: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingConfig {
    pub schema_version: u32,
    pub split: MappingSplitConfig,
    pub minimum_support_candidates: Vec<usize>,
    pub confidence_candidates: Vec<f64>,
    pub dev_accuracy_floor: f64,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct SourceIdPair {
    pub lid: u32,
    pub rid: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct TargetCidPair {
    pub lcid: u16,
    pub rcid: u16,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingPrediction<T> {
    pub value: T,
    pub support: usize,
    pub confidence: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingRule {
    pub source: SourceIdPair,
    pub cid: MappingPrediction<TargetCidPair>,
    pub mid: MappingPrediction<u16>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingThresholds {
    pub minimum_support: usize,
    pub minimum_confidence: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingEvaluationMetrics {
    pub teacher_count: usize,
    pub classified_count: usize,
    pub correct_count: usize,
    pub accuracy: Option<f64>,
    pub coverage: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingTrainingMetrics {
    pub teacher_pair_count: usize,
    pub excluded_ambiguous_source_pair_count: usize,
    pub excluded_ambiguous_target_pair_count: usize,
    pub train_teacher_count: usize,
    pub dev: MappingEvaluationMetrics,
    pub test: MappingEvaluationMetrics,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MappingDiagnosticDecision {
    Selected,
    Hold,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingTargetDiagnostic {
    pub decision: MappingDiagnosticDecision,
    pub selected_thresholds: Option<MappingThresholds>,
    pub dev: Option<MappingEvaluationMetrics>,
    pub test: Option<MappingEvaluationMetrics>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingDiagnostics {
    pub cid_pair: MappingTargetDiagnostic,
    pub mid: MappingTargetDiagnostic,
    pub joint: MappingTargetDiagnostic,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MozcMappingModel {
    pub schema_version: u32,
    pub model_hash: String,
    pub input_hash: String,
    pub config: MappingConfig,
    pub selected_thresholds: MappingThresholds,
    pub diagnostics: MappingDiagnostics,
    pub rules: Vec<MappingRule>,
    pub metrics: MappingTrainingMetrics,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MappingDecisionReason {
    Accepted,
    OverlapTeacher,
    UnobservedSourceIds,
    CidBelowThreshold,
    MidBelowThreshold,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingDecision {
    pub entry_index: usize,
    pub reason: MappingDecisionReason,
    pub cid_support: Option<usize>,
    pub cid_confidence: Option<f64>,
    pub mid_support: Option<usize>,
    pub mid_confidence: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MappingApplicationMetrics {
    pub overlap_teacher_count: usize,
    pub accepted_novel_count: usize,
    pub quarantined_novel_count: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MappingApplication {
    pub entries: Vec<MozcDictionaryEntry>,
    pub decisions: Vec<MappingDecision>,
    pub metrics: MappingApplicationMetrics,
}

#[derive(Debug, Error)]
pub enum MappingError {
    #[error("split bucket count must be positive")]
    EmptySplitBuckets,
    #[error("train and dev bucket counts exceed the total bucket count")]
    InvalidSplitBuckets,
    #[error("at least one support and confidence candidate is required")]
    EmptyThresholdCandidates,
    #[error("confidence values and accuracy floor must be finite and within 0..=1")]
    InvalidProbability,
    #[error("no configured joint threshold candidate meets the development accuracy floor")]
    NoThresholdMeetsAccuracyFloor,
    #[error("failed to serialize mapping input or model: {0}")]
    Serialization(#[from] serde_json::Error),
}

#[derive(Clone, Copy)]
enum Split {
    Train,
    Dev,
    Test,
}

#[derive(Clone, Copy)]
enum DiagnosticTarget {
    CidPair,
    Mid,
    Joint,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Pair {
    reading: String,
    surface: String,
}

#[derive(Clone)]
struct Teacher {
    pair: Pair,
    source: SourceIdPair,
    cid: TargetCidPair,
    mid: u16,
}

type Counts<T> = BTreeMap<T, usize>;
type Observations = BTreeMap<SourceIdPair, (Counts<TargetCidPair>, Counts<u16>)>;

/// Learns deterministic Mozc ID to azooKey CID/MID rules from unambiguous overlaps.
///
/// # Errors
///
/// Returns an error for invalid configuration, unavailable joint threshold, or
/// canonical serialization failure.
pub fn train_mozc_mapping(
    source_entries: &[MozcDictionaryEntry],
    standard_entries: &[AzooKeyDictionaryEntry],
    config: MappingConfig,
) -> Result<MozcMappingModel, MappingError> {
    validate_config(&config)?;
    let input_hash = hash_inputs(source_entries, standard_entries)?;
    let (teachers, ambiguous_sources, ambiguous_targets) =
        extract_teachers(source_entries, standard_entries);
    let (mut train, mut dev, mut test) = (Vec::new(), Vec::new(), Vec::new());
    for teacher in teachers {
        match split_pair(&teacher.pair, &config.split) {
            Split::Train => train.push(teacher),
            Split::Dev => dev.push(teacher),
            Split::Test => test.push(teacher),
        }
    }
    let rules = learn_rules(&train);
    let diagnostics = MappingDiagnostics {
        cid_pair: diagnose(&rules, &dev, &test, &config, DiagnosticTarget::CidPair),
        mid: diagnose(&rules, &dev, &test, &config, DiagnosticTarget::Mid),
        joint: diagnose(&rules, &dev, &test, &config, DiagnosticTarget::Joint),
    };
    let selected_thresholds = diagnostics
        .joint
        .selected_thresholds
        .clone()
        .ok_or(MappingError::NoThresholdMeetsAccuracyFloor)?;
    let dev_metrics = diagnostics
        .joint
        .dev
        .clone()
        .ok_or(MappingError::NoThresholdMeetsAccuracyFloor)?;
    let test_metrics = diagnostics
        .joint
        .test
        .clone()
        .ok_or(MappingError::NoThresholdMeetsAccuracyFloor)?;
    let metrics = MappingTrainingMetrics {
        teacher_pair_count: train.len() + dev.len() + test.len(),
        excluded_ambiguous_source_pair_count: ambiguous_sources,
        excluded_ambiguous_target_pair_count: ambiguous_targets,
        train_teacher_count: train.len(),
        dev: dev_metrics,
        test: test_metrics,
    };
    let mut model = MozcMappingModel {
        schema_version: config.schema_version,
        model_hash: String::new(),
        input_hash,
        config,
        selected_thresholds,
        diagnostics,
        rules,
        metrics,
    };
    model.model_hash = hash_serializable(&model)?;
    Ok(model)
}

/// Applies the selected joint threshold to novel pairs and preserves overlaps.
///
/// # Errors
///
/// This currently returns no runtime errors; the result type preserves a stable
/// boundary for future model validation.
pub fn apply_mozc_mapping(
    model: &MozcMappingModel,
    source_entries: &[MozcDictionaryEntry],
    standard_entries: &[AzooKeyDictionaryEntry],
) -> Result<MappingApplication, MappingError> {
    let overlaps = standard_entries
        .iter()
        .map(|entry| Pair {
            reading: entry.ruby.clone(),
            surface: entry.word.clone(),
        })
        .collect::<BTreeSet<_>>();
    let rules = model
        .rules
        .iter()
        .map(|rule| (rule.source.clone(), rule))
        .collect::<BTreeMap<_, _>>();
    let mut entries = Vec::with_capacity(source_entries.len());
    let mut decisions = Vec::with_capacity(source_entries.len());
    let mut metrics = MappingApplicationMetrics {
        overlap_teacher_count: 0,
        accepted_novel_count: 0,
        quarantined_novel_count: 0,
    };
    for (entry_index, original) in source_entries.iter().enumerate() {
        let mut entry = original.clone();
        let pair = Pair {
            reading: entry.reading_katakana.clone(),
            surface: entry.surface.clone(),
        };
        let source = SourceIdPair {
            lid: entry.source_lid,
            rid: entry.source_rid,
        };
        let rule = rules.get(&source).copied();
        let reason = if overlaps.contains(&pair) {
            metrics.overlap_teacher_count += 1;
            entry.decision = MozcEntryDecision::OverlapTeacher;
            entry.reason = Some("standard dictionary overlap".into());
            MappingDecisionReason::OverlapTeacher
        } else if let Some(rule) = rule {
            if !passes(&rule.cid, &model.selected_thresholds) {
                quarantine(&mut entry, "CID prediction below selected threshold");
                metrics.quarantined_novel_count += 1;
                MappingDecisionReason::CidBelowThreshold
            } else if !passes(&rule.mid, &model.selected_thresholds) {
                quarantine(&mut entry, "MID prediction below selected threshold");
                metrics.quarantined_novel_count += 1;
                MappingDecisionReason::MidBelowThreshold
            } else {
                entry.target_lcid = Some(rule.cid.value.lcid);
                entry.target_rcid = Some(rule.cid.value.rcid);
                entry.target_mid = Some(rule.mid.value);
                entry.mapping_model_hash = Some(model.model_hash.clone());
                entry.decision = MozcEntryDecision::Accepted;
                entry.reason = None;
                metrics.accepted_novel_count += 1;
                MappingDecisionReason::Accepted
            }
        } else {
            quarantine(
                &mut entry,
                "source left/right IDs were not observed in training",
            );
            metrics.quarantined_novel_count += 1;
            MappingDecisionReason::UnobservedSourceIds
        };
        decisions.push(MappingDecision {
            entry_index,
            reason,
            cid_support: rule.map(|item| item.cid.support),
            cid_confidence: rule.map(|item| item.cid.confidence),
            mid_support: rule.map(|item| item.mid.support),
            mid_confidence: rule.map(|item| item.mid.confidence),
        });
        entries.push(entry);
    }
    Ok(MappingApplication {
        entries,
        decisions,
        metrics,
    })
}

fn validate_config(config: &MappingConfig) -> Result<(), MappingError> {
    if config.split.bucket_count == 0 {
        return Err(MappingError::EmptySplitBuckets);
    }
    if config.split.train_buckets + config.split.dev_buckets > config.split.bucket_count {
        return Err(MappingError::InvalidSplitBuckets);
    }
    if config.minimum_support_candidates.is_empty() || config.confidence_candidates.is_empty() {
        return Err(MappingError::EmptyThresholdCandidates);
    }
    let valid = |value: f64| value.is_finite() && (0.0..=1.0).contains(&value);
    if !valid(config.dev_accuracy_floor)
        || config
            .confidence_candidates
            .iter()
            .copied()
            .any(|v| !valid(v))
    {
        return Err(MappingError::InvalidProbability);
    }
    Ok(())
}

fn extract_teachers(
    source_entries: &[MozcDictionaryEntry],
    standard_entries: &[AzooKeyDictionaryEntry],
) -> (Vec<Teacher>, usize, usize) {
    let mut sources = BTreeMap::<Pair, BTreeSet<SourceIdPair>>::new();
    for entry in source_entries {
        sources
            .entry(Pair {
                reading: entry.reading_katakana.clone(),
                surface: entry.surface.clone(),
            })
            .or_default()
            .insert(SourceIdPair {
                lid: entry.source_lid,
                rid: entry.source_rid,
            });
    }
    let mut targets = BTreeMap::<Pair, BTreeSet<(TargetCidPair, u16)>>::new();
    for entry in standard_entries {
        targets
            .entry(Pair {
                reading: entry.ruby.clone(),
                surface: entry.word.clone(),
            })
            .or_default()
            .insert((
                TargetCidPair {
                    lcid: entry.lcid,
                    rcid: entry.rcid,
                },
                entry.mid,
            ));
    }
    let (mut teachers, mut ambiguous_sources, mut ambiguous_targets) = (Vec::new(), 0, 0);
    for (pair, source_ids) in sources {
        let Some(target_ids) = targets.get(&pair) else {
            continue;
        };
        let source_ambiguous = source_ids.len() != 1;
        let target_ambiguous = target_ids.len() != 1;
        ambiguous_sources += usize::from(source_ambiguous);
        ambiguous_targets += usize::from(target_ambiguous);
        if source_ambiguous || target_ambiguous {
            continue;
        }
        if let (Some(source), Some((cid, mid))) = (source_ids.first(), target_ids.first()) {
            teachers.push(Teacher {
                pair,
                source: source.clone(),
                cid: cid.clone(),
                mid: *mid,
            });
        }
    }
    (teachers, ambiguous_sources, ambiguous_targets)
}

fn learn_rules(teachers: &[Teacher]) -> Vec<MappingRule> {
    let mut observations = Observations::new();
    for teacher in teachers {
        let (cids, mids) = observations.entry(teacher.source.clone()).or_default();
        *cids.entry(teacher.cid.clone()).or_default() += 1;
        *mids.entry(teacher.mid).or_default() += 1;
    }
    observations
        .into_iter()
        .filter_map(|(source, (cids, mids))| {
            Some(MappingRule {
                source,
                cid: prediction(cids)?,
                mid: prediction(mids)?,
            })
        })
        .collect()
}

fn prediction<T: Ord>(counts: Counts<T>) -> Option<MappingPrediction<T>> {
    let support = counts.values().sum::<usize>();
    let (value, winner_count) = counts
        .into_iter()
        .max_by(|left, right| left.1.cmp(&right.1).then_with(|| right.0.cmp(&left.0)))?;
    Some(MappingPrediction {
        value,
        support,
        confidence: ratio(winner_count, support),
    })
}

fn diagnose(
    rules: &[MappingRule],
    dev: &[Teacher],
    test: &[Teacher],
    config: &MappingConfig,
    target: DiagnosticTarget,
) -> MappingTargetDiagnostic {
    let Some(thresholds) = select_thresholds(rules, dev, config, target) else {
        return MappingTargetDiagnostic {
            decision: MappingDiagnosticDecision::Hold,
            selected_thresholds: None,
            dev: None,
            test: None,
        };
    };
    MappingTargetDiagnostic {
        decision: MappingDiagnosticDecision::Selected,
        dev: Some(evaluate(rules, dev, &thresholds, target)),
        test: Some(evaluate(rules, test, &thresholds, target)),
        selected_thresholds: Some(thresholds),
    }
}

fn select_thresholds(
    rules: &[MappingRule],
    dev: &[Teacher],
    config: &MappingConfig,
    target: DiagnosticTarget,
) -> Option<MappingThresholds> {
    let mut candidates = config
        .minimum_support_candidates
        .iter()
        .flat_map(|support| {
            config
                .confidence_candidates
                .iter()
                .map(move |confidence| MappingThresholds {
                    minimum_support: *support,
                    minimum_confidence: *confidence,
                })
        })
        .collect::<Vec<_>>();
    candidates.sort_by(strictest_first);
    candidates
        .into_iter()
        .filter_map(|thresholds| {
            let metrics = evaluate(rules, dev, &thresholds, target);
            (metrics.accuracy.unwrap_or(1.0) >= config.dev_accuracy_floor)
                .then_some((thresholds, metrics.coverage))
        })
        .max_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(Ordering::Equal)
                .then_with(|| left.0.minimum_support.cmp(&right.0.minimum_support))
                .then_with(|| {
                    left.0
                        .minimum_confidence
                        .partial_cmp(&right.0.minimum_confidence)
                        .unwrap_or(Ordering::Equal)
                })
        })
        .map(|(thresholds, _)| thresholds)
}

fn strictest_first(left: &MappingThresholds, right: &MappingThresholds) -> Ordering {
    right
        .minimum_support
        .cmp(&left.minimum_support)
        .then_with(|| {
            right
                .minimum_confidence
                .partial_cmp(&left.minimum_confidence)
                .unwrap_or(Ordering::Equal)
        })
}

fn evaluate(
    rules: &[MappingRule],
    teachers: &[Teacher],
    thresholds: &MappingThresholds,
    target: DiagnosticTarget,
) -> MappingEvaluationMetrics {
    let index = rules
        .iter()
        .map(|rule| (rule.source.clone(), rule))
        .collect::<BTreeMap<_, _>>();
    let (mut classified_count, mut correct_count) = (0, 0);
    for teacher in teachers {
        let Some(rule) = index.get(&teacher.source) else {
            continue;
        };
        let classified = match target {
            DiagnosticTarget::CidPair => passes(&rule.cid, thresholds),
            DiagnosticTarget::Mid => passes(&rule.mid, thresholds),
            DiagnosticTarget::Joint => {
                passes(&rule.cid, thresholds) && passes(&rule.mid, thresholds)
            }
        };
        if !classified {
            continue;
        }
        classified_count += 1;
        let correct = match target {
            DiagnosticTarget::CidPair => rule.cid.value == teacher.cid,
            DiagnosticTarget::Mid => rule.mid.value == teacher.mid,
            DiagnosticTarget::Joint => {
                rule.cid.value == teacher.cid && rule.mid.value == teacher.mid
            }
        };
        correct_count += usize::from(correct);
    }
    MappingEvaluationMetrics {
        teacher_count: teachers.len(),
        classified_count,
        correct_count,
        accuracy: (classified_count > 0).then(|| ratio(correct_count, classified_count)),
        coverage: if teachers.is_empty() {
            0.0
        } else {
            ratio(classified_count, teachers.len())
        },
    }
}

#[allow(clippy::cast_precision_loss)]
fn ratio(numerator: usize, denominator: usize) -> f64 {
    numerator as f64 / denominator as f64
}

fn passes<T>(prediction: &MappingPrediction<T>, thresholds: &MappingThresholds) -> bool {
    prediction.support >= thresholds.minimum_support
        && prediction.confidence >= thresholds.minimum_confidence
}

fn quarantine(entry: &mut MozcDictionaryEntry, reason: &str) {
    entry.target_lcid = None;
    entry.target_rcid = None;
    entry.target_mid = None;
    entry.mapping_model_hash = None;
    entry.decision = MozcEntryDecision::Quarantined;
    entry.reason = Some(reason.into());
}

fn split_pair(pair: &Pair, config: &MappingSplitConfig) -> Split {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"matcha-mapping-split");
    hasher.update(config.schema_version.to_be_bytes());
    hash_field(&mut hasher, config.seed.as_bytes());
    hash_field(&mut hasher, pair.reading.as_bytes());
    hash_field(&mut hasher, pair.surface.as_bytes());
    let digest = hasher.finalize();
    let bucket = u64::from_be_bytes(digest[..8].try_into().expect("eight digest bytes"))
        % u64::from(config.bucket_count);
    if bucket < u64::from(config.train_buckets) {
        Split::Train
    } else if bucket < u64::from(config.train_buckets + config.dev_buckets) {
        Split::Dev
    } else {
        Split::Test
    }
}

fn hash_inputs(
    source_entries: &[MozcDictionaryEntry],
    standard_entries: &[AzooKeyDictionaryEntry],
) -> Result<String, serde_json::Error> {
    let mut source = source_entries
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()?;
    let mut standard = standard_entries
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()?;
    source.sort();
    standard.sort();
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"matcha-mapping-input-v1");
    for record in source {
        hash_field(&mut hasher, &record);
    }
    hash_field(&mut hasher, b"azookey");
    for record in standard {
        hash_field(&mut hasher, &record);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn hash_serializable(value: &impl Serialize) -> Result<String, serde_json::Error> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

fn hash_field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(
        u64::try_from(bytes.len())
            .expect("field length fits UInt64")
            .to_be_bytes(),
    );
    hasher.update(bytes);
}
