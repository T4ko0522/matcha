use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    AggregateMetrics, ArtifactError, CaseMetrics, Dataset, EngineResponse, EvaluationError,
    aggregate_metrics, evaluate_case, load_responses_jsonl, sha256_file, write_json_atomic,
    write_jsonl_atomic,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HashedInput {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HashedArtifacts {
    pub case_metrics_sha256: String,
    pub summary_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunManifest {
    pub schema_version: u32,
    pub evaluator_version: String,
    pub engine_id: String,
    pub engine_build_id: String,
    pub candidate_limit: usize,
    pub dataset: HashedInput,
    pub responses: HashedInput,
    pub artifacts: HashedArtifacts,
    pub target_os: String,
    pub target_arch: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EvaluationArtifacts {
    pub case_metrics: Vec<CaseMetrics>,
    pub summary: AggregateMetrics,
    pub manifest: RunManifest,
}

#[derive(Debug, Error)]
pub enum RunError {
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Evaluation(#[from] EvaluationError),
    #[error("duplicate response for case: {0}")]
    DuplicateResponse(String),
    #[error("responses do not match dataset cases; missing={missing:?}, extra={extra:?}")]
    ResponseSetMismatch {
        missing: Vec<String>,
        extra: Vec<String>,
    },
    #[error("engine ID and build ID must be non-empty")]
    EmptyEngineIdentity,
    #[error("candidate limit must be greater than zero")]
    ZeroCandidateLimit,
    #[error("failed to create output directory {path}: {source}")]
    CreateOutputDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

pub struct EvaluationRun<'a> {
    pub dataset_path: &'a Path,
    pub responses_path: &'a Path,
    pub output_directory: &'a Path,
    pub engine_id: &'a str,
    pub engine_build_id: &'a str,
    pub candidate_limit: usize,
}

/// Validates, evaluates, and writes a self-describing artifact set.
///
/// # Errors
///
/// Returns an error before creating the output directory when input validation fails.
pub fn run_evaluation(
    dataset: &Dataset,
    config: &EvaluationRun<'_>,
) -> Result<EvaluationArtifacts, RunError> {
    if config.engine_id.is_empty() || config.engine_build_id.is_empty() {
        return Err(RunError::EmptyEngineIdentity);
    }
    if config.candidate_limit == 0 {
        return Err(RunError::ZeroCandidateLimit);
    }
    let responses = load_responses_jsonl(config.responses_path)?;
    let indexed = index_responses(&responses)?;
    validate_response_ids(dataset, &indexed)?;

    let case_metrics = dataset
        .cases()
        .iter()
        .map(|case| evaluate_case(case, indexed[case.id.as_str()], config.candidate_limit))
        .collect::<Result<Vec<_>, _>>()?;
    let summary = aggregate_metrics(&case_metrics);

    std::fs::create_dir_all(config.output_directory).map_err(|source| {
        RunError::CreateOutputDirectory {
            path: config.output_directory.to_path_buf(),
            source,
        }
    })?;
    let case_metrics_path = config.output_directory.join("case-metrics.jsonl");
    let summary_path = config.output_directory.join("summary.json");
    write_jsonl_atomic(&case_metrics_path, &case_metrics)?;
    write_json_atomic(&summary_path, &summary)?;

    let manifest = RunManifest {
        schema_version: 1,
        evaluator_version: env!("CARGO_PKG_VERSION").to_owned(),
        engine_id: config.engine_id.to_owned(),
        engine_build_id: config.engine_build_id.to_owned(),
        candidate_limit: config.candidate_limit,
        dataset: hashed_input(config.dataset_path)?,
        responses: hashed_input(config.responses_path)?,
        artifacts: HashedArtifacts {
            case_metrics_sha256: sha256_file(&case_metrics_path)?,
            summary_sha256: sha256_file(&summary_path)?,
        },
        target_os: std::env::consts::OS.to_owned(),
        target_arch: std::env::consts::ARCH.to_owned(),
    };
    write_json_atomic(config.output_directory.join("manifest.json"), &manifest)?;

    Ok(EvaluationArtifacts {
        case_metrics,
        summary,
        manifest,
    })
}

fn index_responses(
    responses: &[EngineResponse],
) -> Result<HashMap<&str, &EngineResponse>, RunError> {
    let mut indexed = HashMap::with_capacity(responses.len());
    for response in responses {
        if indexed
            .insert(response.case_id.as_str(), response)
            .is_some()
        {
            return Err(RunError::DuplicateResponse(response.case_id.clone()));
        }
    }
    Ok(indexed)
}

fn validate_response_ids(
    dataset: &Dataset,
    responses: &HashMap<&str, &EngineResponse>,
) -> Result<(), RunError> {
    let expected = dataset
        .cases()
        .iter()
        .map(|case| case.id.as_str())
        .collect::<HashSet<_>>();
    let actual = responses.keys().copied().collect::<HashSet<_>>();
    if expected == actual {
        return Ok(());
    }
    let mut missing = expected
        .difference(&actual)
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let mut extra = actual
        .difference(&expected)
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    missing.sort();
    extra.sort();
    Err(RunError::ResponseSetMismatch { missing, extra })
}

fn hashed_input(path: &Path) -> Result<HashedInput, ArtifactError> {
    Ok(HashedInput {
        path: path.display().to_string(),
        sha256: sha256_file(path)?,
    })
}
