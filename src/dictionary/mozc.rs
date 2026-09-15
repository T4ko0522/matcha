use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ArtifactError, sha256_file, write_json_atomic, write_jsonl_atomic};

pub type MozcPosDefinitions = HashMap<u32, Vec<String>>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MozcEntryDecision {
    Unclassified,
    Accepted,
    OverlapTeacher,
    Quarantined,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MozcDictionaryEntry {
    pub source_revision: String,
    pub source_file: String,
    pub source_line: usize,
    pub source_file_sha256: String,
    pub raw_reading: String,
    pub raw_surface: String,
    pub reading_katakana: String,
    pub surface: String,
    pub source_lid: u32,
    pub source_rid: u32,
    pub source_cost: i32,
    pub source_label: Option<String>,
    pub source_left_features: Vec<String>,
    pub source_right_features: Vec<String>,
    pub target_lcid: Option<u16>,
    pub target_rcid: Option<u16>,
    pub target_mid: Option<u16>,
    pub target_value: Option<f32>,
    pub mapping_model_hash: Option<String>,
    pub calibration_model_hash: Option<String>,
    pub decision: MozcEntryDecision,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MozcShardManifest {
    pub name: String,
    pub sha256: String,
    pub entry_count: usize,
    pub output: String,
    pub output_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MozcImportManifest {
    pub schema_version: u32,
    pub source_revision: String,
    pub id_def_sha256: String,
    pub total_entry_count: usize,
    pub shards: Vec<MozcShardManifest>,
}

#[derive(Debug, Error)]
pub enum DictionaryImportError {
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to access {path}: {source}")]
    FileSystem {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("id.def hash mismatch: expected {expected}, got {actual}")]
    IdDefinitionHashMismatch { expected: String, actual: String },
    #[error("no dictionaryNN.txt shards found in {0}")]
    NoShards(PathBuf),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error("failed to read source line {line}: {source}")]
    Read {
        line: usize,
        #[source]
        source: io::Error,
    },
    #[error("invalid id.def line {line}: {reason}")]
    InvalidIdDefinition { line: usize, reason: String },
    #[error("duplicate id {id} at id.def line {line}")]
    DuplicateId { line: usize, id: u32 },
    #[error("invalid dictionary line {line}: {reason}")]
    InvalidEntry { line: usize, reason: String },
    #[error("unknown {side} ID {id} at dictionary line {line}")]
    UnknownId {
        line: usize,
        side: &'static str,
        id: u32,
    },
}

/// Imports every `dictionaryNN.txt` shard into normalized, independently hashed JSONL.
///
/// The completed output directory becomes visible only after every shard and the
/// manifest have been written successfully.
///
/// # Errors
///
/// Returns an error for an existing destination, a source/hash/parse failure, or
/// an artifact write failure.
#[allow(clippy::too_many_lines)]
pub fn import_mozc_dictionary_directory(
    input_directory: impl AsRef<Path>,
    output_directory: impl AsRef<Path>,
    source_revision: &str,
    expected_id_def_sha256: &str,
) -> Result<MozcImportManifest, DictionaryImportError> {
    let input_directory = input_directory.as_ref();
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(DictionaryImportError::OutputExists(
            output_directory.to_path_buf(),
        ));
    }
    let id_path = input_directory.join("id.def");
    let actual_id_hash = sha256_file(&id_path)?;
    if actual_id_hash != expected_id_def_sha256 {
        return Err(DictionaryImportError::IdDefinitionHashMismatch {
            expected: expected_id_def_sha256.to_owned(),
            actual: actual_id_hash,
        });
    }
    let definitions = parse_mozc_id_definitions(BufReader::new(open(&id_path)?))?;
    let mut shard_paths = fs::read_dir(input_directory)
        .map_err(|source| DictionaryImportError::FileSystem {
            path: input_directory.to_path_buf(),
            source,
        })?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|source| DictionaryImportError::FileSystem {
                    path: input_directory.to_path_buf(),
                    source,
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    shard_paths.retain(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("dictionary"))
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("txt"))
    });
    shard_paths.sort();
    if shard_paths.is_empty() {
        return Err(DictionaryImportError::NoShards(
            input_directory.to_path_buf(),
        ));
    }

    let staging = output_directory.with_extension(format!("partial.{}", std::process::id()));
    fs::create_dir_all(&staging).map_err(|source| DictionaryImportError::FileSystem {
        path: staging.clone(),
        source,
    })?;
    let result = (|| {
        let mut shards = Vec::with_capacity(shard_paths.len());
        let mut total_entry_count = 0_usize;
        for shard_path in shard_paths {
            let name = shard_path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| DictionaryImportError::FileSystem {
                    path: shard_path.clone(),
                    source: io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 filename"),
                })?;
            let source_hash = sha256_file(&shard_path)?;
            let entries = parse_mozc_dictionary(
                BufReader::new(open(&shard_path)?),
                name,
                &source_hash,
                source_revision,
                &definitions,
            )?;
            let output_name = format!("{}.jsonl", name.trim_end_matches(".txt"));
            let output_path = staging.join(&output_name);
            write_jsonl_atomic(&output_path, &entries)?;
            let output_sha256 = sha256_file(&output_path)?;
            total_entry_count = total_entry_count.saturating_add(entries.len());
            shards.push(MozcShardManifest {
                name: name.to_owned(),
                sha256: source_hash,
                entry_count: entries.len(),
                output: output_name,
                output_sha256,
            });
        }
        let manifest = MozcImportManifest {
            schema_version: 1,
            source_revision: source_revision.to_owned(),
            id_def_sha256: actual_id_hash,
            total_entry_count,
            shards,
        };
        write_json_atomic(staging.join("manifest.json"), &manifest)?;
        fs::rename(&staging, output_directory).map_err(|source| {
            DictionaryImportError::FileSystem {
                path: output_directory.to_path_buf(),
                source,
            }
        })?;
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn open(path: &Path) -> Result<File, DictionaryImportError> {
    File::open(path).map_err(|source| DictionaryImportError::FileSystem {
        path: path.to_path_buf(),
        source,
    })
}

/// Parses Mozc's ID-to-POS feature table without shortening its feature list.
///
/// # Errors
///
/// Returns an error for I/O failures, malformed lines, or duplicate IDs.
pub fn parse_mozc_id_definitions(
    reader: impl BufRead,
) -> Result<MozcPosDefinitions, DictionaryImportError> {
    let mut definitions = HashMap::new();
    for (index, line) in reader.lines().enumerate() {
        let line_number = index + 1;
        let line = line.map_err(|source| DictionaryImportError::Read {
            line: line_number,
            source,
        })?;
        let (raw_id, raw_features) =
            line.split_once(' ')
                .ok_or_else(|| DictionaryImportError::InvalidIdDefinition {
                    line: line_number,
                    reason: "expected ID followed by features".to_owned(),
                })?;
        let id =
            raw_id
                .parse::<u32>()
                .map_err(|error| DictionaryImportError::InvalidIdDefinition {
                    line: line_number,
                    reason: format!("invalid ID: {error}"),
                })?;
        let features = raw_features.split(',').map(str::to_owned).collect();
        if definitions.insert(id, features).is_some() {
            return Err(DictionaryImportError::DuplicateId {
                line: line_number,
                id,
            });
        }
    }
    Ok(definitions)
}

/// Parses one Mozc dictionary shard while retaining source and POS metadata.
///
/// # Errors
///
/// Returns an error for I/O failures, malformed entries, or IDs absent from
/// the matching `id.def` snapshot.
pub fn parse_mozc_dictionary(
    reader: impl BufRead,
    source_file: &str,
    source_file_sha256: &str,
    source_revision: &str,
    definitions: &MozcPosDefinitions,
) -> Result<Vec<MozcDictionaryEntry>, DictionaryImportError> {
    reader
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let line_number = index + 1;
            let line = line.map_err(|source| DictionaryImportError::Read {
                line: line_number,
                source,
            })?;
            parse_entry(
                &line,
                line_number,
                source_file,
                source_file_sha256,
                source_revision,
                definitions,
            )
        })
        .collect()
}

fn parse_entry(
    line: &str,
    line_number: usize,
    source_file: &str,
    source_file_sha256: &str,
    source_revision: &str,
    definitions: &MozcPosDefinitions,
) -> Result<MozcDictionaryEntry, DictionaryImportError> {
    let columns = line.split('\t').collect::<Vec<_>>();
    if !(5..=6).contains(&columns.len()) {
        return Err(DictionaryImportError::InvalidEntry {
            line: line_number,
            reason: format!(
                "expected 5 columns plus an optional Mozc token label, got {}",
                columns.len()
            ),
        });
    }
    let source_ids = [
        parse_entry_number(columns[1], line_number, "left ID")?,
        parse_entry_number(columns[2], line_number, "right ID")?,
    ];
    let source_cost = parse_entry_number(columns[3], line_number, "cost")?;
    let source_left_features =
        definitions
            .get(&source_ids[0])
            .cloned()
            .ok_or(DictionaryImportError::UnknownId {
                line: line_number,
                side: "left",
                id: source_ids[0],
            })?;
    let source_right_features =
        definitions
            .get(&source_ids[1])
            .cloned()
            .ok_or(DictionaryImportError::UnknownId {
                line: line_number,
                side: "right",
                id: source_ids[1],
            })?;

    Ok(MozcDictionaryEntry {
        source_revision: source_revision.to_owned(),
        source_file: source_file.to_owned(),
        source_line: line_number,
        source_file_sha256: source_file_sha256.to_owned(),
        raw_reading: columns[0].to_owned(),
        raw_surface: columns[4].to_owned(),
        reading_katakana: hiragana_to_katakana(columns[0]),
        surface: columns[4].to_owned(),
        source_lid: source_ids[0],
        source_rid: source_ids[1],
        source_cost,
        source_label: columns.get(5).map(|label| (*label).to_owned()),
        source_left_features,
        source_right_features,
        target_lcid: None,
        target_rcid: None,
        target_mid: None,
        target_value: None,
        mapping_model_hash: None,
        calibration_model_hash: None,
        decision: MozcEntryDecision::Unclassified,
        reason: None,
    })
}

fn parse_entry_number<T: std::str::FromStr>(
    raw: &str,
    line: usize,
    name: &str,
) -> Result<T, DictionaryImportError>
where
    T::Err: std::fmt::Display,
{
    raw.parse()
        .map_err(|error| DictionaryImportError::InvalidEntry {
            line,
            reason: format!("invalid {name}: {error}"),
        })
}

fn hiragana_to_katakana(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if ('ぁ'..='ゖ').contains(&character) {
                char::from_u32(u32::from(character) + 0x60).unwrap_or(character)
            } else {
                character
            }
        })
        .collect()
}
