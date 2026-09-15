use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ArtifactError, sha256_file};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReleaseGateStatus {
    Pass,
    Fail,
    Unmeasured,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseArtifactInput {
    pub id: String,
    pub path: String,
    pub expected_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseGateInput {
    pub id: String,
    #[serde(default)]
    pub unmeasured: bool,
    #[serde(default)]
    pub checks: Vec<ReleaseGateCheck>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReleaseCheckOperator {
    Equals,
    GreaterThanOrEqual,
    LessThanOrEqual,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseGateCheck {
    pub artifact_id: String,
    pub json_pointer: String,
    pub operator: ReleaseCheckOperator,
    pub expected: serde_json::Value,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ResolvedReleaseGate {
    pub id: String,
    pub status: ReleaseGateStatus,
    pub checks: Vec<ReleaseGateCheck>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleasePlan {
    pub schema_version: u32,
    pub candidate_id: String,
    pub current_release_id: String,
    pub rollback_release_id: String,
    pub artifacts: Vec<ReleaseArtifactInput>,
    pub gates: Vec<ReleaseGateInput>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VerifiedReleaseArtifact {
    pub id: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub candidate_id: String,
    pub current_release_id: String,
    pub rollback_release_id: String,
    pub artifacts: Vec<VerifiedReleaseArtifact>,
    pub gates: Vec<ResolvedReleaseGate>,
    pub blocking_gates: Vec<String>,
    pub promotable: bool,
}

#[derive(Debug, Error)]
pub enum ReleaseError {
    #[error("unsupported release plan schema version {0}")]
    UnsupportedSchema(u32),
    #[error("release plan field {0} must not be empty")]
    EmptyField(&'static str),
    #[error("release plan must contain at least one artifact and one gate")]
    EmptyCollection,
    #[error("duplicate artifact id: {0}")]
    DuplicateArtifact(String),
    #[error("duplicate gate id: {0}")]
    DuplicateGate(String),
    #[error("artifact path must be a relative path without parent traversal: {0}")]
    InvalidArtifactPath(String),
    #[error("artifact {artifact_id} has invalid expected SHA-256: {value}")]
    InvalidHash { artifact_id: String, value: String },
    #[error("gate {gate_id} refers to unknown evidence artifact: {artifact_id}")]
    UnknownEvidence {
        gate_id: String,
        artifact_id: String,
    },
    #[error("gate {gate_id} must contain checks or be marked unmeasured")]
    EmptyGate { gate_id: String },
    #[error("gate {gate_id} cannot be unmeasured and contain checks")]
    AmbiguousGate { gate_id: String },
    #[error("failed to parse JSON evidence {artifact_id}: {source}")]
    JsonEvidence {
        artifact_id: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("gate {gate_id} JSON pointer not found in {artifact_id}: {pointer}")]
    MissingJsonPointer {
        gate_id: String,
        artifact_id: String,
        pointer: String,
    },
    #[error("gate {gate_id} requires numeric values for {operator:?}")]
    NonNumericComparison {
        gate_id: String,
        operator: ReleaseCheckOperator,
    },
    #[error("artifact hash mismatch for {artifact_id}: expected {expected}, got {actual}")]
    HashMismatch {
        artifact_id: String,
        expected: String,
        actual: String,
    },
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
}

/// Verifies every evidence artifact and produces a deterministic promotion decision.
///
/// # Errors
///
/// Returns an error when the plan is invalid, evidence is missing, or an evidence
/// digest differs from its pinned value.
pub fn build_release_manifest(
    plan: &ReleasePlan,
    project_root: impl AsRef<Path>,
) -> Result<ReleaseManifest, ReleaseError> {
    validate_plan(plan)?;
    let project_root = project_root.as_ref();
    let mut artifacts = Vec::with_capacity(plan.artifacts.len());
    let mut evidence = BTreeMap::new();
    for artifact in &plan.artifacts {
        let actual = sha256_file(project_root.join(&artifact.path))?;
        if actual != artifact.expected_sha256 {
            return Err(ReleaseError::HashMismatch {
                artifact_id: artifact.id.clone(),
                expected: artifact.expected_sha256.clone(),
                actual,
            });
        }
        artifacts.push(VerifiedReleaseArtifact {
            id: artifact.id.clone(),
            path: artifact.path.clone(),
            sha256: artifact.expected_sha256.clone(),
        });
        evidence.insert(artifact.id.as_str(), project_root.join(&artifact.path));
    }

    let mut parsed_evidence = BTreeMap::new();
    let mut gates = Vec::with_capacity(plan.gates.len());
    for gate in &plan.gates {
        let status = if gate.unmeasured {
            ReleaseGateStatus::Unmeasured
        } else {
            let mut passed = true;
            for check in &gate.checks {
                if !parsed_evidence.contains_key(check.artifact_id.as_str()) {
                    let bytes =
                        fs::read(&evidence[check.artifact_id.as_str()]).map_err(|source| {
                            ArtifactError::Read {
                                path: evidence[check.artifact_id.as_str()].clone(),
                                source,
                            }
                        })?;
                    let value: serde_json::Value =
                        serde_json::from_slice(&bytes).map_err(|source| {
                            ReleaseError::JsonEvidence {
                                artifact_id: check.artifact_id.clone(),
                                source,
                            }
                        })?;
                    parsed_evidence.insert(check.artifact_id.as_str(), value);
                }
                let document = &parsed_evidence[check.artifact_id.as_str()];
                let actual = document.pointer(&check.json_pointer).ok_or_else(|| {
                    ReleaseError::MissingJsonPointer {
                        gate_id: gate.id.clone(),
                        artifact_id: check.artifact_id.clone(),
                        pointer: check.json_pointer.clone(),
                    }
                })?;
                passed &= compare(actual, &check.expected, check.operator, &gate.id)?;
            }
            if passed {
                ReleaseGateStatus::Pass
            } else {
                ReleaseGateStatus::Fail
            }
        };
        gates.push(ResolvedReleaseGate {
            id: gate.id.clone(),
            status,
            checks: gate.checks.clone(),
        });
    }

    let blocking_gates = gates
        .iter()
        .filter(|gate| gate.status != ReleaseGateStatus::Pass)
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();

    Ok(ReleaseManifest {
        schema_version: 1,
        candidate_id: plan.candidate_id.clone(),
        current_release_id: plan.current_release_id.clone(),
        rollback_release_id: plan.rollback_release_id.clone(),
        artifacts,
        gates,
        promotable: blocking_gates.is_empty(),
        blocking_gates,
    })
}

fn validate_plan(plan: &ReleasePlan) -> Result<(), ReleaseError> {
    if plan.schema_version != 1 {
        return Err(ReleaseError::UnsupportedSchema(plan.schema_version));
    }
    for (name, value) in [
        ("candidate_id", plan.candidate_id.as_str()),
        ("current_release_id", plan.current_release_id.as_str()),
        ("rollback_release_id", plan.rollback_release_id.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ReleaseError::EmptyField(name));
        }
    }
    if plan.artifacts.is_empty() || plan.gates.is_empty() {
        return Err(ReleaseError::EmptyCollection);
    }

    let mut artifact_ids = BTreeSet::new();
    for artifact in &plan.artifacts {
        if !artifact_ids.insert(artifact.id.as_str()) {
            return Err(ReleaseError::DuplicateArtifact(artifact.id.clone()));
        }
        let path = PathBuf::from(&artifact.path);
        if path.as_os_str().is_empty()
            || path.is_absolute()
            || path
                .components()
                .any(|component| matches!(component, Component::ParentDir | Component::RootDir))
        {
            return Err(ReleaseError::InvalidArtifactPath(artifact.path.clone()));
        }
        if artifact.expected_sha256.len() != 64
            || !artifact
                .expected_sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(ReleaseError::InvalidHash {
                artifact_id: artifact.id.clone(),
                value: artifact.expected_sha256.clone(),
            });
        }
    }

    let mut gate_ids = BTreeSet::new();
    for gate in &plan.gates {
        if !gate_ids.insert(gate.id.as_str()) {
            return Err(ReleaseError::DuplicateGate(gate.id.clone()));
        }
        if gate.unmeasured && !gate.checks.is_empty() {
            return Err(ReleaseError::AmbiguousGate {
                gate_id: gate.id.clone(),
            });
        }
        if !gate.unmeasured && gate.checks.is_empty() {
            return Err(ReleaseError::EmptyGate {
                gate_id: gate.id.clone(),
            });
        }
        for check in &gate.checks {
            if !artifact_ids.contains(check.artifact_id.as_str()) {
                return Err(ReleaseError::UnknownEvidence {
                    gate_id: gate.id.clone(),
                    artifact_id: check.artifact_id.clone(),
                });
            }
        }
    }
    Ok(())
}

fn compare(
    actual: &serde_json::Value,
    expected: &serde_json::Value,
    operator: ReleaseCheckOperator,
    gate_id: &str,
) -> Result<bool, ReleaseError> {
    if operator == ReleaseCheckOperator::Equals {
        return Ok(actual == expected);
    }
    let actual = actual
        .as_f64()
        .ok_or_else(|| ReleaseError::NonNumericComparison {
            gate_id: gate_id.to_owned(),
            operator,
        })?;
    let expected = expected
        .as_f64()
        .ok_or_else(|| ReleaseError::NonNumericComparison {
            gate_id: gate_id.to_owned(),
            operator,
        })?;
    Ok(match operator {
        ReleaseCheckOperator::Equals => unreachable!(),
        ReleaseCheckOperator::GreaterThanOrEqual => actual >= expected,
        ReleaseCheckOperator::LessThanOrEqual => actual <= expected,
    })
}
