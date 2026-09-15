use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DataQuality {
    Gold,
    Silver,
    Coverage,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CandidateUnit {
    FullText,
    Segment,
    Prediction,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Candidate {
    pub text: String,
    pub unit: CandidateUnit,
    pub score: Option<f64>,
    pub boundaries: Option<Vec<usize>>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BenchmarkCase {
    pub id: String,
    pub reading: String,
    #[serde(default)]
    pub left_context: Option<String>,
    pub expected: Vec<String>,
    pub categories: Vec<String>,
    pub quality: DataQuality,
    pub split: String,
    pub source: String,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub entity_id: Option<String>,
    #[serde(default)]
    pub gold_boundaries: Option<Vec<usize>>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResponseStatus {
    Success,
    Timeout,
    Error,
    Unsupported,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct EngineResponse {
    pub case_id: String,
    pub request_id: String,
    pub status: ResponseStatus,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub duration_ns: Option<u64>,
    /// Adapter-observed conversion trigger to candidate response duration.
    #[serde(default)]
    pub engine_duration_ns: Option<u64>,
}
