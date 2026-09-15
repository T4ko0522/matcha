use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{BenchmarkCase, CandidateUnit, EngineResponse, ResponseStatus};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CaseMetrics {
    pub case_id: String,
    pub top1: bool,
    pub correct_rank: Option<usize>,
    pub reciprocal_rank: f64,
    pub recall_at_k: bool,
    pub candidate_count: usize,
    pub min_cer: f64,
    pub failed: bool,
    pub duration_ns: Option<u64>,
    #[serde(default)]
    pub engine_duration_ns: Option<u64>,
}

/// Evaluates canonical full-text candidates in engine order.
///
/// # Errors
///
/// Returns an error when case IDs differ or `k` is zero.
pub fn evaluate_case(
    case: &BenchmarkCase,
    response: &EngineResponse,
    k: usize,
) -> Result<CaseMetrics, EvaluationError> {
    if case.id != response.case_id {
        return Err(EvaluationError::CaseIdMismatch {
            response: response.case_id.clone(),
            expected: case.id.clone(),
        });
    }
    if k == 0 {
        return Err(EvaluationError::ZeroCandidateLimit);
    }

    let failed = response.status != ResponseStatus::Success;
    let candidates = canonical_full_text_candidates(response);
    let correct_rank = if failed {
        None
    } else {
        candidates
            .iter()
            .position(|candidate| case.expected.contains(candidate))
            .map(|index| index + 1)
    };
    let first = candidates.first().map_or("", String::as_str);
    let min_cer = case
        .expected
        .iter()
        .map(|expected| character_error_rate(expected, first))
        .fold(f64::INFINITY, f64::min);

    Ok(CaseMetrics {
        case_id: case.id.clone(),
        top1: !failed && correct_rank == Some(1),
        correct_rank,
        reciprocal_rank: correct_rank
            .filter(|rank| *rank <= k)
            .map_or(0.0, |rank| 1.0 / usize_to_f64(rank)),
        recall_at_k: correct_rank.is_some_and(|rank| rank <= k),
        candidate_count: candidates.len(),
        min_cer,
        failed,
        duration_ns: response.duration_ns,
        engine_duration_ns: response.engine_duration_ns,
    })
}

fn canonical_full_text_candidates(response: &EngineResponse) -> Vec<String> {
    let mut seen = HashSet::new();
    response
        .candidates
        .iter()
        .filter(|candidate| candidate.unit == CandidateUnit::FullText)
        .filter(|candidate| seen.insert(candidate.text.as_str()))
        .map(|candidate| candidate.text.clone())
        .collect()
}

fn character_error_rate(expected: &str, actual: &str) -> f64 {
    let expected: Vec<char> = expected.chars().collect();
    let actual: Vec<char> = actual.chars().collect();
    if expected.is_empty() {
        return if actual.is_empty() {
            0.0
        } else {
            f64::INFINITY
        };
    }
    usize_to_f64(levenshtein_distance(&expected, &actual)) / usize_to_f64(expected.len())
}

fn usize_to_f64(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap_or(u32::MAX))
}

fn levenshtein_distance(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];

    for (left_index, left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution = previous[right_index] + usize::from(left_char != right_char);
            let insertion = current[right_index] + 1;
            let deletion = previous[right_index + 1] + 1;
            current[right_index + 1] = substitution.min(insertion).min(deletion);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum EvaluationError {
    #[error("response case id {response} does not match case {expected}")]
    CaseIdMismatch { response: String, expected: String },
    #[error("candidate limit must be greater than zero")]
    ZeroCandidateLimit,
}
