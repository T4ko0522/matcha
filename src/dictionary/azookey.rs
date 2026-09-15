use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ArtifactError, sha256_file, write_json_atomic, write_jsonl_atomic};

static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AzooKeyDictionaryEntry {
    pub source_file: String,
    pub slot_index: usize,
    pub row_index: usize,
    pub ruby: String,
    pub word: String,
    pub lcid: u16,
    pub rcid: u16,
    pub mid: u16,
    pub value: f32,
    pub value_bits: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AzooKeyShardManifest {
    pub name: String,
    pub sha256: String,
    pub entry_count: usize,
    pub output: String,
    pub output_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AzooKeyImportManifest {
    pub schema_version: u32,
    pub total_entry_count: usize,
    pub shards: Vec<AzooKeyShardManifest>,
}

#[derive(Debug, Error)]
pub enum AzooKeyDictionaryError {
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to access {path}: {source}")]
    FileSystem {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("no *.loudstxt3 shards found in {0}")]
    NoShards(PathBuf),
    #[error("invalid header in {file}: {reason}")]
    InvalidHeader { file: String, reason: String },
    #[error("invalid slot {slot} offset in {file}: {reason}")]
    InvalidOffset {
        file: String,
        slot: usize,
        reason: String,
    },
    #[error("truncated slot {slot} payload in {file}: {reason}")]
    TruncatedPayload {
        file: String,
        slot: usize,
        reason: String,
    },
    #[error("non-finite value in {file}, slot {slot}, row {row}: bits {value_bits:#010x}")]
    NonFiniteValue {
        file: String,
        slot: usize,
        row: usize,
        value_bits: u32,
    },
    #[error("invalid UTF-8 in {file}, slot {slot}: {source}")]
    InvalidUtf8 {
        file: String,
        slot: usize,
        #[source]
        source: std::str::Utf8Error,
    },
    #[error("invalid text field count in {file}, slot {slot}: expected {expected}, got {actual}")]
    InvalidTextFields {
        file: String,
        slot: usize,
        expected: usize,
        actual: usize,
    },
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
}

/// Decodes one azooKey `loudstxt3` shard without normalizing any stored value.
///
/// # Errors
///
/// Returns an error when the header, offsets, fixed-width records, text fields,
/// UTF-8, or floating-point values violate the file format.
pub fn parse_azookey_loudstxt3(
    bytes: &[u8],
    source_file: &str,
) -> Result<Vec<AzooKeyDictionaryEntry>, AzooKeyDictionaryError> {
    let offsets = decode_offsets(bytes, source_file)?;
    let mut entries = Vec::new();
    for (slot_index, start) in offsets.iter().copied().enumerate() {
        let end = offsets.get(slot_index + 1).copied().unwrap_or(bytes.len());
        decode_slot(&bytes[start..end], source_file, slot_index, &mut entries)?;
    }
    Ok(entries)
}

fn decode_offsets(bytes: &[u8], source_file: &str) -> Result<Vec<usize>, AzooKeyDictionaryError> {
    let slot_count = usize::from(
        read_u16(bytes, 0).ok_or_else(|| invalid_header(source_file, "missing slot count"))?,
    );
    let offset_bytes = slot_count
        .checked_mul(4)
        .ok_or_else(|| invalid_header(source_file, "offset table size overflow"))?;
    let header_length = 2_usize
        .checked_add(offset_bytes)
        .ok_or_else(|| invalid_header(source_file, "header size overflow"))?;
    if bytes.len() < header_length {
        return Err(invalid_header(
            source_file,
            &format!(
                "offset table ends at byte {header_length}, file ends at byte {}",
                bytes.len()
            ),
        ));
    }
    if slot_count == 0 {
        return if bytes.len() == header_length {
            Ok(Vec::new())
        } else {
            Err(invalid_header(
                source_file,
                "zero-slot file contains unreferenced payload bytes",
            ))
        };
    }

    let mut offsets = Vec::with_capacity(slot_count);
    for slot in 0..slot_count {
        let table_position = 2 + slot * 4;
        let raw_offset = read_u32(bytes, table_position)
            .ok_or_else(|| invalid_header(source_file, "truncated offset table"))?;
        let offset = usize::try_from(raw_offset)
            .map_err(|_| invalid_header(source_file, "offset does not fit this platform"))?;
        validate_offset(
            source_file,
            slot,
            offset,
            header_length,
            bytes.len(),
            offsets.last().copied(),
        )?;
        offsets.push(offset);
    }
    Ok(offsets)
}

fn validate_offset(
    source_file: &str,
    slot: usize,
    offset: usize,
    header_length: usize,
    file_length: usize,
    previous: Option<usize>,
) -> Result<(), AzooKeyDictionaryError> {
    let reason = if slot == 0 && offset != header_length {
        Some(format!(
            "first payload starts at {offset}, expected {header_length}"
        ))
    } else if offset >= file_length {
        Some(format!(
            "offset {offset} is outside file length {file_length}"
        ))
    } else if previous.is_some_and(|previous| previous >= offset) {
        Some(format!(
            "offset {offset} does not follow the previous payload"
        ))
    } else {
        None
    };
    match reason {
        Some(reason) => Err(AzooKeyDictionaryError::InvalidOffset {
            file: source_file.to_owned(),
            slot,
            reason,
        }),
        None => Ok(()),
    }
}

fn decode_slot(
    payload: &[u8],
    source_file: &str,
    slot_index: usize,
    entries: &mut Vec<AzooKeyDictionaryEntry>,
) -> Result<(), AzooKeyDictionaryError> {
    let entry_count = usize::from(
        read_u16(payload, 0)
            .ok_or_else(|| truncated(source_file, slot_index, "missing entry count"))?,
    );
    let records_length = entry_count
        .checked_mul(10)
        .ok_or_else(|| truncated(source_file, slot_index, "record table size overflow"))?;
    let text_start = 2_usize
        .checked_add(records_length)
        .ok_or_else(|| truncated(source_file, slot_index, "payload size overflow"))?;
    if payload.len() < text_start {
        return Err(truncated(
            source_file,
            slot_index,
            &format!(
                "record table ends at byte {text_start}, payload ends at byte {}",
                payload.len()
            ),
        ));
    }
    let text = std::str::from_utf8(&payload[text_start..]).map_err(|source| {
        AzooKeyDictionaryError::InvalidUtf8 {
            file: source_file.to_owned(),
            slot: slot_index,
            source,
        }
    })?;
    let fields = decode_text_fields(text, entry_count, source_file, slot_index)?;
    if entry_count == 0 {
        return Ok(());
    }
    append_records(payload, source_file, slot_index, &fields, entries)
}

fn decode_text_fields<'a>(
    text: &'a str,
    entry_count: usize,
    source_file: &str,
    slot_index: usize,
) -> Result<Vec<&'a str>, AzooKeyDictionaryError> {
    let fields = if entry_count == 0 && text.is_empty() {
        Vec::new()
    } else {
        text.split('\t').collect::<Vec<_>>()
    };
    let expected = if entry_count == 0 { 0 } else { entry_count + 1 };
    if fields.len() != expected {
        return Err(AzooKeyDictionaryError::InvalidTextFields {
            file: source_file.to_owned(),
            slot: slot_index,
            expected,
            actual: fields.len(),
        });
    }
    Ok(fields)
}

fn append_records(
    payload: &[u8],
    source_file: &str,
    slot_index: usize,
    fields: &[&str],
    entries: &mut Vec<AzooKeyDictionaryEntry>,
) -> Result<(), AzooKeyDictionaryError> {
    let ruby = fields[0];
    for (row_index, stored_word) in fields[1..].iter().copied().enumerate() {
        let record_start = 2 + row_index * 10;
        let lcid = read_u16(payload, record_start)
            .ok_or_else(|| truncated(source_file, slot_index, "missing lcid"))?;
        let rcid = read_u16(payload, record_start + 2)
            .ok_or_else(|| truncated(source_file, slot_index, "missing rcid"))?;
        let mid = read_u16(payload, record_start + 4)
            .ok_or_else(|| truncated(source_file, slot_index, "missing mid"))?;
        let value_bits = read_u32(payload, record_start + 6)
            .ok_or_else(|| truncated(source_file, slot_index, "missing value"))?;
        let value = f32::from_bits(value_bits);
        if !value.is_finite() {
            return Err(AzooKeyDictionaryError::NonFiniteValue {
                file: source_file.to_owned(),
                slot: slot_index,
                row: row_index,
                value_bits,
            });
        }
        entries.push(AzooKeyDictionaryEntry {
            source_file: source_file.to_owned(),
            slot_index,
            row_index,
            ruby: ruby.to_owned(),
            word: if stored_word.is_empty() {
                ruby
            } else {
                stored_word
            }
            .to_owned(),
            lcid,
            rcid,
            mid,
            value,
            value_bits,
        });
    }
    Ok(())
}

fn invalid_header(source_file: &str, reason: &str) -> AzooKeyDictionaryError {
    AzooKeyDictionaryError::InvalidHeader {
        file: source_file.to_owned(),
        reason: reason.to_owned(),
    }
}

fn truncated(source_file: &str, slot: usize, reason: &str) -> AzooKeyDictionaryError {
    AzooKeyDictionaryError::TruncatedPayload {
        file: source_file.to_owned(),
        slot,
        reason: reason.to_owned(),
    }
}

/// Decodes `louds/*.loudstxt3` in filename order and atomically publishes one
/// JSONL file per source shard plus a hash manifest.
///
/// # Errors
///
/// Returns an error for an existing destination, directory or file access
/// failures, malformed shards, or artifact write failures.
pub fn import_azookey_dictionary_directory(
    input_directory: impl AsRef<Path>,
    output_directory: impl AsRef<Path>,
) -> Result<AzooKeyImportManifest, AzooKeyDictionaryError> {
    let input_directory = input_directory.as_ref();
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(AzooKeyDictionaryError::OutputExists(
            output_directory.to_path_buf(),
        ));
    }
    let louds_directory = input_directory.join("louds");
    let mut shard_paths = fs::read_dir(&louds_directory)
        .map_err(|source| AzooKeyDictionaryError::FileSystem {
            path: louds_directory.clone(),
            source,
        })?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|source| AzooKeyDictionaryError::FileSystem {
                    path: louds_directory.clone(),
                    source,
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    shard_paths.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "loudstxt3")
    });
    shard_paths.sort();
    if shard_paths.is_empty() {
        return Err(AzooKeyDictionaryError::NoShards(louds_directory));
    }

    let staging = staging_path(output_directory);
    fs::create_dir(&staging).map_err(|source| AzooKeyDictionaryError::FileSystem {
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
                .ok_or_else(|| AzooKeyDictionaryError::FileSystem {
                    path: shard_path.clone(),
                    source: io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 filename"),
                })?;
            let bytes =
                fs::read(&shard_path).map_err(|source| AzooKeyDictionaryError::FileSystem {
                    path: shard_path.clone(),
                    source,
                })?;
            let entries = parse_azookey_loudstxt3(&bytes, name)?;
            let source_hash = sha256_file(&shard_path)?;
            let stem = name.strip_suffix(".loudstxt3").ok_or_else(|| {
                AzooKeyDictionaryError::FileSystem {
                    path: shard_path.clone(),
                    source: io::Error::new(io::ErrorKind::InvalidData, "unexpected extension"),
                }
            })?;
            let output_name = format!("{stem}.jsonl");
            let output_path = staging.join(&output_name);
            write_jsonl_atomic(&output_path, &entries)?;
            let output_sha256 = sha256_file(&output_path)?;
            total_entry_count = total_entry_count.saturating_add(entries.len());
            shards.push(AzooKeyShardManifest {
                name: name.to_owned(),
                sha256: source_hash,
                entry_count: entries.len(),
                output: output_name,
                output_sha256,
            });
        }
        let manifest = AzooKeyImportManifest {
            schema_version: 1,
            total_entry_count,
            shards,
        };
        write_json_atomic(staging.join("manifest.json"), &manifest)?;
        fs::rename(&staging, output_directory).map_err(|source| {
            AzooKeyDictionaryError::FileSystem {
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

fn staging_path(output_directory: &Path) -> PathBuf {
    let parent = output_directory.parent().unwrap_or_else(|| Path::new("."));
    let name = output_directory
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("azookey-dictionary");
    let sequence = STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{}.{}.partial",
        std::process::id(),
        sequence
    ))
}

fn read_u16(bytes: &[u8], start: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(start..start.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

fn read_u32(bytes: &[u8], start: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(start..start.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}
