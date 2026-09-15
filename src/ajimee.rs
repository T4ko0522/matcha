use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    BenchmarkCase, DataQuality, Dataset, DatasetError, sha256_file, write_json_atomic,
    write_jsonl_atomic,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AjimeeItem {
    pub index: String,
    pub context_text: String,
    pub input: String,
    pub expected_output: Vec<String>,
    pub original_text: String,
    pub splitted_input_for_limited_input_length: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AjimeeProvenanceRecord {
    pub normalized_id: String,
    pub original: AjimeeItem,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AjimeeSourceManifest {
    pub repository: String,
    pub revision: String,
    pub source_file: String,
    pub source_sha256: String,
    pub transform_version: u32,
    pub data_license: String,
    pub upstream_dataset: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AjimeeArtifactManifest {
    pub source: AjimeeSourceManifest,
    pub normalized_sha256: String,
    pub provenance_sha256: String,
}

#[derive(Debug)]
pub struct ImportedAjimee {
    pub dataset: Dataset,
    pub provenance: Vec<AjimeeProvenanceRecord>,
    pub source: AjimeeSourceManifest,
}

#[derive(Debug, Error)]
pub enum AjimeeError {
    #[error("failed to open {path}: {source}")]
    Open {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error(transparent)]
    Dataset(#[from] DatasetError),
    #[error(transparent)]
    Artifact(#[from] crate::ArtifactError),
    #[error("source hash mismatch: expected {expected}, got {actual}")]
    SourceHashMismatch { expected: String, actual: String },
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to create output directory {path}: {source}")]
    CreateOutputDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Verifies that an imported source matches the revision's pinned content hash.
///
/// # Errors
///
/// Returns an error when the actual and expected SHA-256 digests differ.
pub fn verify_ajimee_source_hash(
    source: &AjimeeSourceManifest,
    expected: &str,
) -> Result<(), AjimeeError> {
    if source.source_sha256 == expected {
        Ok(())
    } else {
        Err(AjimeeError::SourceHashMismatch {
            expected: expected.to_owned(),
            actual: source.source_sha256.clone(),
        })
    }
}

/// Writes a complete normalized dataset and provenance bundle into a new directory.
///
/// # Errors
///
/// Returns an error when the destination exists or an artifact cannot be written.
pub fn write_ajimee_artifacts(
    output_directory: impl AsRef<Path>,
    imported: &ImportedAjimee,
) -> Result<AjimeeArtifactManifest, AjimeeError> {
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(AjimeeError::OutputExists(output_directory.to_path_buf()));
    }
    std::fs::create_dir_all(output_directory).map_err(|source| {
        AjimeeError::CreateOutputDirectory {
            path: output_directory.to_path_buf(),
            source,
        }
    })?;
    let normalized_path = output_directory.join("dataset.jsonl");
    let provenance_path = output_directory.join("provenance.jsonl");
    write_jsonl_atomic(&normalized_path, imported.dataset.cases())?;
    write_jsonl_atomic(&provenance_path, &imported.provenance)?;
    let manifest = AjimeeArtifactManifest {
        source: imported.source.clone(),
        normalized_sha256: sha256_file(&normalized_path)?,
        provenance_sha256: sha256_file(&provenance_path)?,
    };
    write_json_atomic(output_directory.join("source.json"), &manifest)?;
    Ok(manifest)
}

/// Imports AJIMEE-Bench without exposing source-only answer fields to adapters.
///
/// # Errors
///
/// Returns an error when the source cannot be read, parsed, hashed, or validated.
pub fn import_ajimee(
    path: impl AsRef<Path>,
    repository: &str,
    revision: &str,
) -> Result<ImportedAjimee, AjimeeError> {
    let path = path.as_ref();
    let file = File::open(path).map_err(|source| AjimeeError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    let items: Vec<AjimeeItem> =
        serde_json::from_reader(file).map_err(|source| AjimeeError::Parse {
            path: path.to_path_buf(),
            source,
        })?;

    let mut cases = Vec::with_capacity(items.len());
    let mut provenance = Vec::with_capacity(items.len());
    for item in items {
        let id = format!("ajimee-jwtd-v2-v1:{}", item.index);
        cases.push(BenchmarkCase {
            id: id.clone(),
            reading: item.input.clone(),
            left_context: Some(item.context_text.clone()),
            expected: item.expected_output.clone(),
            categories: vec!["ajimee".to_owned()],
            quality: DataQuality::Gold,
            split: "test".to_owned(),
            source: format!("AJIMEE-Bench@{revision}:JWTD_v2/v1"),
            document_id: None,
            entity_id: None,
            gold_boundaries: None,
        });
        provenance.push(AjimeeProvenanceRecord {
            normalized_id: id,
            original: item,
        });
    }

    Ok(ImportedAjimee {
        dataset: Dataset::new(cases)?,
        provenance,
        source: AjimeeSourceManifest {
            repository: repository.to_owned(),
            revision: revision.to_owned(),
            source_file: "JWTD_v2/v1/evaluation_items.json".to_owned(),
            source_sha256: sha256_file(path)?,
            transform_version: 1,
            data_license: "CC-BY-SA-3.0".to_owned(),
            upstream_dataset: "Japanese Wikipedia Typo Dataset v2".to_owned(),
        },
    })
}
