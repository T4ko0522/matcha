use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CalibrationSplit {
    Train,
    Dev,
    Test,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationExample {
    pub family_id: String,
    pub split: CalibrationSplit,
    pub source_cost: i32,
    pub target_value: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationKnot {
    pub x: i64,
    pub value: f64,
    pub weight: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CalibrationSplitSpecification {
    pub fit_split: CalibrationSplit,
    pub evaluation_splits: [CalibrationSplit; 2],
    pub family_disjoint: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CostCalibrationModel {
    pub schema_version: u32,
    pub algorithm: String,
    pub input_sha256: String,
    pub split_specification: CalibrationSplitSpecification,
    pub support_min_x: i64,
    pub support_max_x: i64,
    pub train_mean_target: f64,
    pub knots: Vec<CalibrationKnot>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationMetrics {
    pub sample_count: usize,
    pub predicted_count: usize,
    pub out_of_support_rate: f64,
    pub mae: Option<f64>,
    pub rmse: Option<f64>,
    pub median_absolute_error: Option<f64>,
    pub p95_absolute_error: Option<f64>,
    pub signed_mean_error: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationSplitEvaluation {
    pub model: CalibrationMetrics,
    pub train_mean_baseline: CalibrationMetrics,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CalibrationEvaluation {
    pub dev: CalibrationSplitEvaluation,
    pub test: CalibrationSplitEvaluation,
}

#[derive(Debug, Error)]
pub enum CalibrationError {
    #[error("invalid target value for family {family_id}: {target_value}")]
    InvalidTarget {
        family_id: String,
        target_value: f32,
    },
    #[error("family {family_id} occurs in both {first:?} and {second:?}")]
    FamilySplitLeakage {
        family_id: String,
        first: CalibrationSplit,
        second: CalibrationSplit,
    },
    #[error("the calibration input has no train examples")]
    NoTrainExamples,
    #[error("calibration produced an invalid prediction: {0}")]
    InvalidPrediction(f64),
}

impl CostCalibrationModel {
    /// Predicts azooKey value from a Mozc cost. Values outside train support are
    /// deliberately held out rather than extrapolated.
    ///
    /// # Errors
    ///
    /// Returns an error if interpolation or the final `f32` conversion produces
    /// a non-finite or positive value.
    #[allow(clippy::cast_precision_loss)]
    pub fn predict(&self, source_cost: i32) -> Result<Option<f32>, CalibrationError> {
        let x = -i64::from(source_cost);
        if x < self.support_min_x || x > self.support_max_x {
            return Ok(None);
        }
        let value = match self.knots.binary_search_by_key(&x, |knot| knot.x) {
            Ok(index) => self.knots[index].value,
            Err(upper) => {
                let lower = upper
                    .checked_sub(1)
                    .ok_or(CalibrationError::InvalidPrediction(f64::NAN))?;
                let left = &self.knots[lower];
                let right = self
                    .knots
                    .get(upper)
                    .ok_or(CalibrationError::InvalidPrediction(f64::NAN))?;
                let distance = (right.x - left.x) as f64;
                let progress = (x - left.x) as f64 / distance;
                left.value + progress * (right.value - left.value)
            }
        };
        checked_prediction(value).map(Some)
    }
}

/// Fits an equal-example-weight isotonic mapping from `x = -source_cost` to
/// azooKey value using only the train split.
///
/// # Errors
///
/// Returns an error for invalid target values, family leakage across splits, or
/// an empty train split.
#[allow(clippy::cast_precision_loss)]
pub fn fit_cost_calibration(
    examples: &[CalibrationExample],
) -> Result<CostCalibrationModel, CalibrationError> {
    validate_examples(examples)?;
    let input_sha256 = hash_examples(examples);
    let observations = aggregate_train_ties(examples);
    if observations.is_empty() {
        return Err(CalibrationError::NoTrainExamples);
    }
    let train_sum = observations
        .iter()
        .map(|observation| observation.sum)
        .sum::<f64>();
    let train_count = observations
        .iter()
        .map(|observation| observation.weight)
        .sum::<usize>();
    let fitted_values = pava(&observations);
    let knots = observations
        .iter()
        .zip(fitted_values)
        .map(|(observation, value)| CalibrationKnot {
            x: observation.x,
            value,
            weight: observation.weight,
        })
        .collect::<Vec<_>>();
    Ok(CostCalibrationModel {
        schema_version: 1,
        algorithm: "global-weighted-isotonic-regression-pava-v1".to_owned(),
        input_sha256,
        split_specification: CalibrationSplitSpecification {
            fit_split: CalibrationSplit::Train,
            evaluation_splits: [CalibrationSplit::Dev, CalibrationSplit::Test],
            family_disjoint: true,
        },
        support_min_x: knots[0].x,
        support_max_x: knots[knots.len() - 1].x,
        train_mean_target: train_sum / train_count as f64,
        knots,
    })
}

/// Measures the fitted model and its train-mean constant baseline separately on
/// the dev and test splits.
///
/// # Errors
///
/// Returns an error if examples violate the value or split contract, or model
/// prediction validation fails.
pub fn evaluate_calibration(
    model: &CostCalibrationModel,
    examples: &[CalibrationExample],
) -> Result<CalibrationEvaluation, CalibrationError> {
    validate_examples(examples)?;
    Ok(CalibrationEvaluation {
        dev: evaluate_split(model, examples, CalibrationSplit::Dev)?,
        test: evaluate_split(model, examples, CalibrationSplit::Test)?,
    })
}

#[derive(Clone, Copy)]
struct Observation {
    x: i64,
    sum: f64,
    weight: usize,
}

#[derive(Clone, Copy)]
struct PavaBlock {
    start: usize,
    end: usize,
    sum: f64,
    weight: usize,
}

impl PavaBlock {
    #[allow(clippy::cast_precision_loss)]
    fn mean(self) -> f64 {
        self.sum / self.weight as f64
    }
}

fn validate_examples(examples: &[CalibrationExample]) -> Result<(), CalibrationError> {
    let mut family_splits = BTreeMap::new();
    for example in examples {
        if !example.target_value.is_finite() || example.target_value > 0.0 {
            return Err(CalibrationError::InvalidTarget {
                family_id: example.family_id.clone(),
                target_value: example.target_value,
            });
        }
        if let Some(first) = family_splits.insert(example.family_id.as_str(), example.split)
            && first != example.split
        {
            return Err(CalibrationError::FamilySplitLeakage {
                family_id: example.family_id.clone(),
                first,
                second: example.split,
            });
        }
    }
    Ok(())
}

fn hash_examples(examples: &[CalibrationExample]) -> String {
    let mut canonical = examples.iter().collect::<Vec<_>>();
    canonical.sort_by(|left, right| {
        left.split
            .cmp(&right.split)
            .then_with(|| left.family_id.cmp(&right.family_id))
            .then_with(|| left.source_cost.cmp(&right.source_cost))
            .then_with(|| {
                left.target_value
                    .to_bits()
                    .cmp(&right.target_value.to_bits())
            })
    });
    let mut hasher = Sha256::new();
    hasher.update(b"matcha-cost-calibration-input-v1\0");
    for example in canonical {
        hasher.update([split_tag(example.split)]);
        hasher.update(example.source_cost.to_le_bytes());
        hasher.update(example.target_value.to_bits().to_le_bytes());
        hasher.update(example.family_id.len().to_string().as_bytes());
        hasher.update([0]);
        hasher.update(example.family_id.as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

fn split_tag(split: CalibrationSplit) -> u8 {
    match split {
        CalibrationSplit::Train => 0,
        CalibrationSplit::Dev => 1,
        CalibrationSplit::Test => 2,
    }
}

fn aggregate_train_ties(examples: &[CalibrationExample]) -> Vec<Observation> {
    let mut grouped = BTreeMap::<i64, Vec<(&str, f32)>>::new();
    for example in examples
        .iter()
        .filter(|example| example.split == CalibrationSplit::Train)
    {
        grouped
            .entry(-i64::from(example.source_cost))
            .or_default()
            .push((&example.family_id, example.target_value));
    }
    grouped
        .into_iter()
        .map(|(x, mut values)| {
            values.sort_by(|left, right| {
                left.1.total_cmp(&right.1).then_with(|| left.0.cmp(right.0))
            });
            Observation {
                x,
                sum: values.iter().map(|(_, value)| f64::from(*value)).sum(),
                weight: values.len(),
            }
        })
        .collect()
}

fn pava(observations: &[Observation]) -> Vec<f64> {
    let mut blocks = Vec::<PavaBlock>::new();
    for (index, observation) in observations.iter().enumerate() {
        blocks.push(PavaBlock {
            start: index,
            end: index + 1,
            sum: observation.sum,
            weight: observation.weight,
        });
        while blocks.len() >= 2 && blocks[blocks.len() - 2].mean() > blocks[blocks.len() - 1].mean()
        {
            let right = blocks.pop().expect("length checked");
            let left = blocks.pop().expect("length checked");
            blocks.push(PavaBlock {
                start: left.start,
                end: right.end,
                sum: left.sum + right.sum,
                weight: left.weight + right.weight,
            });
        }
    }
    let mut fitted = vec![0.0; observations.len()];
    for block in blocks {
        fitted[block.start..block.end].fill(block.mean());
    }
    fitted
}

fn evaluate_split(
    model: &CostCalibrationModel,
    examples: &[CalibrationExample],
    split: CalibrationSplit,
) -> Result<CalibrationSplitEvaluation, CalibrationError> {
    let selected = examples
        .iter()
        .filter(|example| example.split == split)
        .collect::<Vec<_>>();
    let mut model_errors = Vec::new();
    let mut baseline_errors = Vec::with_capacity(selected.len());
    for example in &selected {
        let target = f64::from(example.target_value);
        if let Some(prediction) = model.predict(example.source_cost)? {
            model_errors.push(f64::from(prediction) - target);
        }
        baseline_errors.push(model.train_mean_target - target);
    }
    Ok(CalibrationSplitEvaluation {
        model: summarize_errors(selected.len(), &model_errors),
        train_mean_baseline: summarize_errors(selected.len(), &baseline_errors),
    })
}

#[allow(clippy::cast_precision_loss)]
fn summarize_errors(sample_count: usize, errors: &[f64]) -> CalibrationMetrics {
    let predicted_count = errors.len();
    let out_of_support_rate = if sample_count == 0 {
        0.0
    } else {
        (sample_count - predicted_count) as f64 / sample_count as f64
    };
    if errors.is_empty() {
        return CalibrationMetrics {
            sample_count,
            predicted_count,
            out_of_support_rate,
            mae: None,
            rmse: None,
            median_absolute_error: None,
            p95_absolute_error: None,
            signed_mean_error: None,
        };
    }
    let count = errors.len() as f64;
    let signed_mean_error = errors.iter().sum::<f64>() / count;
    let mut absolute = errors.iter().map(|error| error.abs()).collect::<Vec<_>>();
    absolute.sort_by(f64::total_cmp);
    let mae = absolute.iter().sum::<f64>() / count;
    let rmse = (errors.iter().map(|error| error * error).sum::<f64>() / count).sqrt();
    let middle = absolute.len() / 2;
    let median = if absolute.len().is_multiple_of(2) {
        absolute[middle - 1].midpoint(absolute[middle])
    } else {
        absolute[middle]
    };
    let p95_index = (absolute.len() * 95).div_ceil(100).saturating_sub(1);
    CalibrationMetrics {
        sample_count,
        predicted_count,
        out_of_support_rate,
        mae: Some(mae),
        rmse: Some(rmse),
        median_absolute_error: Some(median),
        p95_absolute_error: Some(absolute[p95_index]),
        signed_mean_error: Some(signed_mean_error),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn checked_prediction(value: f64) -> Result<f32, CalibrationError> {
    if !value.is_finite() || value > 0.0 {
        return Err(CalibrationError::InvalidPrediction(value));
    }
    let prediction = value as f32;
    if !prediction.is_finite() || prediction > 0.0 {
        return Err(CalibrationError::InvalidPrediction(value));
    }
    Ok(prediction)
}
