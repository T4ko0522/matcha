use std::collections::HashSet;

use thiserror::Error;

use crate::BenchmarkCase;

#[derive(Debug)]
pub struct Dataset {
    cases: Vec<BenchmarkCase>,
}

impl Dataset {
    /// Validates benchmark cases before they can reach an engine adapter.
    ///
    /// # Errors
    ///
    /// Returns an error when IDs, required fields, splits, or boundaries are invalid.
    pub fn new(cases: Vec<BenchmarkCase>) -> Result<Self, DatasetError> {
        let mut ids = HashSet::with_capacity(cases.len());
        for case in &cases {
            if !ids.insert(case.id.as_str()) {
                return Err(DatasetError::DuplicateId(case.id.clone()));
            }
            if case.expected.is_empty() {
                return Err(DatasetError::MissingExpected(case.id.clone()));
            }
            if case.reading.is_empty() {
                return Err(DatasetError::EmptyReading(case.id.clone()));
            }
            if !matches!(case.split.as_str(), "train" | "dev" | "test") {
                return Err(DatasetError::UnknownSplit {
                    id: case.id.clone(),
                    split: case.split.clone(),
                });
            }
            if case.gold_boundaries.as_ref().is_some_and(|boundaries| {
                !valid_boundaries(boundaries, case.reading.chars().count())
            }) {
                return Err(DatasetError::InvalidBoundaries(case.id.clone()));
            }
        }
        Ok(Self { cases })
    }

    #[must_use]
    pub fn cases(&self) -> &[BenchmarkCase] {
        &self.cases
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum DatasetError {
    #[error("duplicate case id: {0}")]
    DuplicateId(String),
    #[error("case {0} has no expected output")]
    MissingExpected(String),
    #[error("case {0} has an empty reading")]
    EmptyReading(String),
    #[error("case {id} has unknown split: {split}")]
    UnknownSplit { id: String, split: String },
    #[error("case {0} has invalid gold boundaries")]
    InvalidBoundaries(String),
}

fn valid_boundaries(boundaries: &[usize], reading_length: usize) -> bool {
    boundaries
        .iter()
        .copied()
        .try_fold(0, |previous, boundary| {
            (boundary > previous && boundary < reading_length).then_some(boundary)
        })
        .is_some()
}
