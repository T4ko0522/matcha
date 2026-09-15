use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{CaseMetrics, Dataset, DatasetError, EngineResponse};

static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum ArtifactError {
    #[error("failed to read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to parse {path} at line {line}: {source}")]
    Parse {
        path: PathBuf,
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error(transparent)]
    Dataset(#[from] DatasetError),
    #[error("failed to write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to serialize a record for {path}: {source}")]
    Serialize {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// Loads newline-delimited benchmark cases and validates the complete dataset.
///
/// # Errors
///
/// Returns an error when the file cannot be read, a line is not a benchmark case,
/// or the complete set of cases violates the dataset contract.
pub fn load_dataset_jsonl(path: impl AsRef<Path>) -> Result<Dataset, ArtifactError> {
    let path = path.as_ref();
    let cases = load_jsonl(path)?;
    Dataset::new(cases).map_err(ArtifactError::from)
}

/// Loads raw engine responses without changing their order or candidates.
///
/// # Errors
///
/// Returns an error when the file cannot be read or a line is not an engine response.
pub fn load_responses_jsonl(path: impl AsRef<Path>) -> Result<Vec<EngineResponse>, ArtifactError> {
    load_jsonl(path.as_ref())
}

/// Loads case-level evaluation metrics for a paired comparison.
///
/// # Errors
///
/// Returns an error when the file cannot be read or a line is not a case metric.
pub fn load_case_metrics_jsonl(path: impl AsRef<Path>) -> Result<Vec<CaseMetrics>, ArtifactError> {
    load_jsonl_records(path)
}

/// Loads a typed JSONL artifact without changing record order.
///
/// # Errors
///
/// Returns an error when the file cannot be read or a line cannot be decoded.
pub fn load_jsonl_records<T: DeserializeOwned>(
    path: impl AsRef<Path>,
) -> Result<Vec<T>, ArtifactError> {
    load_jsonl(path.as_ref())
}

/// Replaces a JSONL artifact only after every record has been serialized and synced.
///
/// # Errors
///
/// Returns an error when a temporary file cannot be created, a record cannot be
/// serialized, the data cannot be written, or the completed file cannot be renamed.
pub fn write_jsonl_atomic<T: Serialize>(
    path: impl AsRef<Path>,
    records: &[T],
) -> Result<(), ArtifactError> {
    let path = path.as_ref();
    let (temporary_path, mut file) = create_temporary_file(path)?;

    let write_result = (|| {
        {
            let mut writer = BufWriter::new(&mut file);
            for record in records {
                serde_json::to_writer(&mut writer, record).map_err(|source| {
                    ArtifactError::Serialize {
                        path: path.to_path_buf(),
                        source,
                    }
                })?;
                writer
                    .write_all(b"\n")
                    .map_err(|source| ArtifactError::Write {
                        path: path.to_path_buf(),
                        source,
                    })?;
            }
            writer.flush().map_err(|source| ArtifactError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        }
        file.sync_all().map_err(|source| ArtifactError::Write {
            path: path.to_path_buf(),
            source,
        })?;
        fs::rename(&temporary_path, path).map_err(|source| ArtifactError::Write {
            path: path.to_path_buf(),
            source,
        })
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }

    write_result
}

/// Replaces a JSON artifact only after serialization and a durable file sync.
///
/// # Errors
///
/// Returns an error when the temporary file cannot be written or atomically renamed.
pub fn write_json_atomic<T: Serialize>(
    path: impl AsRef<Path>,
    value: &T,
) -> Result<(), ArtifactError> {
    let path = path.as_ref();
    let (temporary_path, mut file) = create_temporary_file(path)?;
    let write_result = (|| {
        serde_json::to_writer_pretty(&mut file, value).map_err(|source| {
            ArtifactError::Serialize {
                path: path.to_path_buf(),
                source,
            }
        })?;
        file.write_all(b"\n")
            .map_err(|source| ArtifactError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        file.sync_all().map_err(|source| ArtifactError::Write {
            path: path.to_path_buf(),
            source,
        })?;
        fs::rename(&temporary_path, path).map_err(|source| ArtifactError::Write {
            path: path.to_path_buf(),
            source,
        })
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    write_result
}

/// Calculates the lowercase hexadecimal SHA-256 digest of a file.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or read.
pub fn sha256_file(path: impl AsRef<Path>) -> Result<String, ArtifactError> {
    let path = path.as_ref();
    let mut file = File::open(path).map_err(|source| ArtifactError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];

    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|source| ArtifactError::Read {
                path: path.to_path_buf(),
                source,
            })?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

fn create_temporary_file(path: &Path) -> Result<(PathBuf, File), ArtifactError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("artifact");

    loop {
        let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary_path = parent.join(format!(
            ".{file_name}.{}.{}.tmp",
            std::process::id(),
            sequence
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
        {
            Ok(file) => return Ok((temporary_path, file)),
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {}
            Err(source) => {
                return Err(ArtifactError::Write {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
}

fn load_jsonl<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, ArtifactError> {
    let file = File::open(path).map_err(|source| ArtifactError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    BufReader::new(file)
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let line = line.map_err(|source| ArtifactError::Read {
                path: path.to_path_buf(),
                source,
            })?;
            serde_json::from_str(&line).map_err(|source| ArtifactError::Parse {
                path: path.to_path_buf(),
                line: index + 1,
                source,
            })
        })
        .collect()
}
