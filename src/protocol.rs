use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Conversion operation requested from an engine adapter.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConversionMode {
    Classical,
    Prediction,
}

/// One conversion request sent to an engine adapter.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EngineRequest {
    pub case_id: String,
    pub request_id: String,
    pub mode: ConversionMode,
    pub reading: String,
    #[serde(default)]
    pub left_context: Option<String>,
    pub candidate_limit: usize,
    pub deadline_ms: u64,
}

impl EngineRequest {
    /// Validates fields shared by all adapters and requested optional features.
    ///
    /// # Errors
    ///
    /// Returns [`ProtocolError`] when an identifier or the reading is empty,
    /// the candidate limit is zero, or the request uses an unsupported feature.
    pub fn validate(&self, capabilities: &AdapterCapabilities) -> Result<(), ProtocolError> {
        if self.case_id.trim().is_empty() {
            return Err(ProtocolError::EmptyCaseId);
        }
        if self.request_id.trim().is_empty() {
            return Err(ProtocolError::EmptyRequestId);
        }
        if self.reading.trim().is_empty() {
            return Err(ProtocolError::EmptyReading);
        }
        if self.candidate_limit == 0 {
            return Err(ProtocolError::ZeroCandidateLimit);
        }
        if self.left_context.is_some() && !capabilities.left_context {
            return Err(ProtocolError::LeftContextUnsupported);
        }
        if self.mode == ConversionMode::Prediction && !capabilities.prediction {
            return Err(ProtocolError::PredictionUnsupported);
        }
        Ok(())
    }
}

/// Features implemented by an adapter and available to benchmark scenarios.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AdapterCapabilities {
    pub full_text_n_best: bool,
    pub segment_candidates: bool,
    pub boundaries: bool,
    pub left_context: bool,
    pub learning: bool,
    pub prediction: bool,
    pub scores: bool,
}

/// Direction in which numeric candidate scores are ordered.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScoreOrder {
    HigherIsBetter,
    LowerIsBetter,
    Unspecified,
}

/// Point in the engine pipeline represented by candidate scores.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScoreStage {
    CandidateGeneration,
    FinalRanking,
    Unspecified,
}

/// Stable identity and behavior declaration for one adapter build.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AdapterDescriptor {
    pub engine_id: String,
    pub build_id: String,
    pub capabilities: AdapterCapabilities,
    pub score_order: ScoreOrder,
    pub score_stage: ScoreStage,
}

/// Invalid or unsupported request at the adapter protocol boundary.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ProtocolError {
    #[error("case_id must not be empty")]
    EmptyCaseId,
    #[error("request_id must not be empty")]
    EmptyRequestId,
    #[error("reading must not be empty")]
    EmptyReading,
    #[error("candidate_limit must be greater than zero")]
    ZeroCandidateLimit,
    #[error("adapter does not support left context")]
    LeftContextUnsupported,
    #[error("adapter does not support prediction")]
    PredictionUnsupported,
}
