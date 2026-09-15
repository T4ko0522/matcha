use std::path::Path;
use std::time::Instant;

use anyhow::{Context, ensure};
use ime_reranker::Reranker;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct ScoreRequest {
    context: String,
    reading: String,
    candidates: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ScoreResponse {
    scores: Vec<f32>,
    engine_duration_ns: u64,
}

pub trait TimedScorer {
    /// Scores one candidate batch and reports inference-only duration.
    ///
    /// # Errors
    ///
    /// Returns an error when the scoring backend cannot produce logits.
    fn score(
        &self,
        context: &str,
        reading: &str,
        candidates: &[&str],
    ) -> anyhow::Result<(Vec<f32>, u64)>;
}

pub struct WarabiScorer {
    reranker: Box<dyn Reranker>,
}

impl WarabiScorer {
    /// Loads the pinned Warabi reranker, runs its parity gate, then warms it up.
    ///
    /// # Errors
    ///
    /// Returns an error when model files, ONNX Runtime initialization, or the
    /// upstream parity gate fail.
    pub fn load(model_dir: &Path) -> anyhow::Result<Self> {
        let reranker = ime_reranker::create_reranker(model_dir)
            .with_context(|| format!("failed to load reranker from {}", model_dir.display()))?;
        reranker.warm_up();
        Ok(Self { reranker })
    }
}

impl TimedScorer for WarabiScorer {
    fn score(
        &self,
        context: &str,
        reading: &str,
        candidates: &[&str],
    ) -> anyhow::Result<(Vec<f32>, u64)> {
        let started = Instant::now();
        let scores = self.reranker.score_batch(context, reading, candidates);
        let duration = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        Ok((scores, duration))
    }
}

/// Processes one JSONL scoring request.
///
/// # Errors
///
/// Returns an error for invalid JSON, an empty candidate batch, scorer
/// failures, or a score count that differs from the candidate count.
pub fn process_line(line: &str, scorer: &dyn TimedScorer) -> anyhow::Result<String> {
    let request: ScoreRequest = serde_json::from_str(line).context("invalid score request")?;
    ensure!(
        !request.candidates.is_empty(),
        "candidates must not be empty"
    );
    let candidates: Vec<&str> = request.candidates.iter().map(String::as_str).collect();
    let (logits, engine_duration_ns) =
        scorer.score(&request.context, &request.reading, &candidates)?;
    ensure!(
        logits.len() == candidates.len(),
        "reranker returned {} scores for {} candidates",
        logits.len(),
        candidates.len()
    );
    serde_json::to_string(&ScoreResponse {
        scores: logits,
        engine_duration_ns,
    })
    .context("failed to encode score response")
}

#[cfg(test)]
mod tests {
    use super::{TimedScorer, process_line};

    struct FakeScorer;

    impl TimedScorer for FakeScorer {
        fn score(
            &self,
            context: &str,
            reading: &str,
            candidates: &[&str],
        ) -> anyhow::Result<(Vec<f32>, u64)> {
            assert_eq!(context, "前文");
            assert_eq!(reading, "へんかん");
            assert_eq!(candidates, ["変換", "返還"]);
            Ok((vec![0.25, 0.75], 42))
        }
    }

    #[test]
    fn scores_one_json_request_and_emits_one_json_response() {
        let output = process_line(
            r#"{"context":"前文","reading":"へんかん","candidates":["変換","返還"]}"#,
            &FakeScorer,
        )
        .unwrap();

        assert_eq!(output, r#"{"scores":[0.25,0.75],"engine_duration_ns":42}"#);
    }

    struct WrongCountScorer;

    impl TimedScorer for WrongCountScorer {
        fn score(
            &self,
            _context: &str,
            _reading: &str,
            _candidates: &[&str],
        ) -> anyhow::Result<(Vec<f32>, u64)> {
            Ok((vec![1.0], 1))
        }
    }

    #[test]
    fn rejects_a_score_count_that_does_not_match_candidates() {
        let error = process_line(
            r#"{"context":"","reading":"a","candidates":["A","B"]}"#,
            &WrongCountScorer,
        )
        .unwrap_err();

        assert!(error.to_string().contains("1 scores for 2 candidates"));
    }

    #[test]
    fn rejects_an_empty_candidate_batch() {
        let error = process_line(
            r#"{"context":"","reading":"a","candidates":[]}"#,
            &WrongCountScorer,
        )
        .unwrap_err();

        assert!(error.to_string().contains("candidates must not be empty"));
    }
}
