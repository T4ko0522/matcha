use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::AzooKeyDictionaryEntry;

const SHARD_SHIFT: usize = 11;
const ENTRIES_PER_SHARD: usize = 1 << SHARD_SHIFT;
const ENTRIES_PER_SHARD_U16: u16 = 1 << SHARD_SHIFT;
const LOCAL_MASK: usize = ENTRIES_PER_SHARD - 1;
static REBUILD_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub type AzooKeyDictionaryFiles = BTreeMap<String, Vec<u8>>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RebuildFileOrigin {
    Copied,
    Generated,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RebuildFileRecord {
    pub path: String,
    pub origin: RebuildFileOrigin,
    pub sha256: String,
    pub source_sha256: Option<String>,
    pub matches_source: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RebuildComparisonSummary {
    pub source_file_count: usize,
    pub rebuilt_file_count: usize,
    pub identical_file_count: usize,
    pub changed_file_count: usize,
    pub added_file_count: usize,
    pub removed_file_count: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AzooKeyRebuildManifest {
    pub schema_version: u32,
    pub entry_count: usize,
    pub files: Vec<RebuildFileRecord>,
    pub comparison: RebuildComparisonSummary,
}

#[derive(Debug, Error)]
pub enum AzooKeyBuilderError {
    #[error("charID.chid is not valid UTF-8: {0}")]
    InvalidCharacterIdUtf8(#[from] std::str::Utf8Error),
    #[error("charID.chid contains more than 256 Unicode scalars")]
    CharacterIdOverflow,
    #[error("charID.chid contains duplicate character {character:?}")]
    DuplicateCharacterId { character: char },
    #[error("reading {reading:?} contains character {character:?} absent from charID.chid")]
    UnknownCharacter { reading: String, character: char },
    #[error("reading {reading:?} has {count} rows, exceeding UInt16")]
    RowCountOverflow { reading: String, count: usize },
    #[error("loudstxt3 offset exceeds UInt32 for shard {shard}")]
    OffsetOverflow { shard: usize },
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to access {path}: {source}")]
    FileSystem {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("unsupported non-regular source entry: {0}")]
    UnsupportedSourceEntry(PathBuf),
    #[error("required character ID file is missing: {0}")]
    MissingCharacterIds(PathBuf),
    #[error("failed to serialize rebuild manifest: {0}")]
    ManifestSerialization(#[from] serde_json::Error),
}

#[derive(Default)]
struct TrieNode {
    children: BTreeMap<u8, TrieNode>,
}

struct EncodedEntry<'a> {
    entry: &'a AzooKeyDictionaryEntry,
    ids: Vec<u8>,
    first: char,
}

/// Builds azooKey `DictionaryBuilder` compatible LOUDS files in memory.
///
/// The character mapping is read from the exact UTF-8 scalar order in
/// `charID.chid`. Unknown reading characters fail the build instead of being
/// silently skipped.
///
/// # Errors
///
/// Returns an error for an invalid character table, unknown reading character,
/// row-count overflow, or loudstxt3 offset overflow.
pub fn build_azookey_dictionary(
    entries: &[AzooKeyDictionaryEntry],
    character_ids: &[u8],
) -> Result<AzooKeyDictionaryFiles, AzooKeyBuilderError> {
    let character_ids = parse_character_ids(character_ids)?;
    let encoded = encode_entries(entries, &character_ids)?;
    let mut groups = BTreeMap::<char, Vec<&EncodedEntry<'_>>>::new();
    for entry in &encoded {
        groups.entry(entry.first).or_default().push(entry);
    }

    let mut files = BTreeMap::new();
    for (first, group) in groups {
        let identifier = escape_azookey_identifier(&first.to_string());
        let (louds, characters, node_indices) = build_louds(&group);
        files.insert(format!("{identifier}.louds"), pack_louds(&louds));
        files.insert(format!("{identifier}.loudschars2"), characters);
        for (shard, bytes) in build_text_shards(&group, &node_indices)? {
            files.insert(format!("{identifier}{shard}.loudstxt3"), bytes);
        }
    }
    Ok(files)
}

/// Rebuilds a complete Dictionary directory through a staging directory.
///
/// Non-LOUDS regular files and `louds/charID.chid` are copied byte-for-byte.
/// Every other file below `louds/` is generated solely from `entries`, so stale
/// source or destination artifacts cannot enter the published directory.
///
/// # Errors
///
/// Returns an error for an existing destination, invalid source tree, builder
/// failure, filesystem operation, or manifest serialization failure.
pub fn rebuild_azookey_dictionary(
    entries: &[AzooKeyDictionaryEntry],
    source_directory: impl AsRef<Path>,
    output_directory: impl AsRef<Path>,
) -> Result<AzooKeyRebuildManifest, AzooKeyBuilderError> {
    let source_directory = source_directory.as_ref();
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(AzooKeyBuilderError::OutputExists(
            output_directory.to_path_buf(),
        ));
    }
    let character_id_path = source_directory.join("louds/charID.chid");
    if !character_id_path.is_file() {
        return Err(AzooKeyBuilderError::MissingCharacterIds(character_id_path));
    }
    let character_ids = read_file(&character_id_path)?;
    let generated = build_azookey_dictionary(entries, &character_ids)?;
    let source_files = collect_files(source_directory)?;

    let parent = output_directory.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| file_error(parent, source))?;
    let staging = staging_path(output_directory);
    fs::create_dir(&staging).map_err(|source| file_error(&staging, source))?;
    let result = (|| {
        for relative in source_files.keys().filter(|relative| should_copy(relative)) {
            let source = source_directory.join(relative);
            let destination = staging.join(relative);
            create_parent(&destination)?;
            fs::copy(&source, &destination).map_err(|error| file_error(&destination, error))?;
        }
        let louds_directory = staging.join("louds");
        fs::create_dir_all(&louds_directory)
            .map_err(|source| file_error(&louds_directory, source))?;
        for (name, bytes) in generated {
            let path = louds_directory.join(name);
            fs::write(&path, bytes).map_err(|source| file_error(&path, source))?;
        }

        let rebuilt_files = collect_files(&staging)?;
        let mut files = Vec::with_capacity(rebuilt_files.len());
        for (path, sha256) in &rebuilt_files {
            let source_sha256 = source_files.get(path).cloned();
            files.push(RebuildFileRecord {
                path: path.clone(),
                origin: if should_copy(path) {
                    RebuildFileOrigin::Copied
                } else {
                    RebuildFileOrigin::Generated
                },
                matches_source: source_sha256
                    .as_ref()
                    .map(|source_hash| source_hash == sha256),
                source_sha256,
                sha256: sha256.clone(),
            });
        }
        let comparison = compare_file_sets(&source_files, &rebuilt_files);
        let manifest = AzooKeyRebuildManifest {
            schema_version: 1,
            entry_count: entries.len(),
            files,
            comparison,
        };
        let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        manifest_bytes.push(b'\n');
        let manifest_path = staging.join("rebuild-manifest.json");
        fs::write(&manifest_path, manifest_bytes)
            .map_err(|source| file_error(&manifest_path, source))?;
        fs::rename(&staging, output_directory)
            .map_err(|source| file_error(output_directory, source))?;
        Ok(manifest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Encodes a shard identifier as uppercase, four-digit UTF-16 code units.
#[must_use]
pub fn escape_azookey_identifier(identifier: &str) -> String {
    let chunks = identifier
        .encode_utf16()
        .map(|unit| format!("{unit:04X}"))
        .collect::<Vec<_>>();
    format!("[{}]", chunks.join("_"))
}

fn parse_character_ids(bytes: &[u8]) -> Result<BTreeMap<char, u8>, AzooKeyBuilderError> {
    let text = std::str::from_utf8(bytes)?;
    let mut result = BTreeMap::new();
    for (index, character) in text.chars().enumerate() {
        let id = u8::try_from(index).map_err(|_| AzooKeyBuilderError::CharacterIdOverflow)?;
        if result.insert(character, id).is_some() {
            return Err(AzooKeyBuilderError::DuplicateCharacterId { character });
        }
    }
    Ok(result)
}

fn encode_entries<'a>(
    entries: &'a [AzooKeyDictionaryEntry],
    character_ids: &BTreeMap<char, u8>,
) -> Result<Vec<EncodedEntry<'a>>, AzooKeyBuilderError> {
    entries
        .iter()
        .map(|entry| {
            let mut ids = Vec::with_capacity(entry.ruby.chars().count());
            for character in entry.ruby.chars() {
                let id = character_ids.get(&character).copied().ok_or_else(|| {
                    AzooKeyBuilderError::UnknownCharacter {
                        reading: entry.ruby.clone(),
                        character,
                    }
                })?;
                ids.push(id);
            }
            Ok(EncodedEntry {
                entry,
                ids,
                first: entry.ruby.chars().next().unwrap_or('\0'),
            })
        })
        .collect()
}

fn build_louds(entries: &[&EncodedEntry<'_>]) -> (Vec<bool>, Vec<u8>, BTreeMap<Vec<u8>, usize>) {
    let mut root = TrieNode::default();
    for entry in entries {
        let mut node = &mut root;
        for id in &entry.ids {
            node = node.children.entry(*id).or_default();
        }
    }

    let mut bits = vec![true, false];
    let mut characters = vec![0, 0];
    let mut node_indices = BTreeMap::new();
    let mut current = root
        .children
        .iter()
        .map(|(id, node)| (vec![*id], *id, node))
        .collect::<Vec<_>>();
    bits.extend(std::iter::repeat_n(true, current.len()));
    bits.push(false);
    while !current.is_empty() {
        let mut next = Vec::new();
        for (prefix, character, node) in current {
            characters.push(character);
            node_indices.insert(prefix.clone(), characters.len() - 1);
            bits.extend(std::iter::repeat_n(true, node.children.len()));
            bits.push(false);
            for (child, child_node) in &node.children {
                let mut child_prefix = prefix.clone();
                child_prefix.push(*child);
                next.push((child_prefix, *child, child_node));
            }
        }
        current = next;
    }
    (bits, characters, node_indices)
}

fn pack_louds(bits: &[bool]) -> Vec<u8> {
    let mut result = Vec::with_capacity(bits.len().div_ceil(64) * 8);
    for chunk in bits.chunks(64) {
        let mut word = 0_u64;
        for (index, bit) in chunk.iter().copied().enumerate() {
            if bit {
                word |= 1 << (63 - index);
            }
        }
        for index in chunk.len()..64 {
            word |= 1 << (63 - index);
        }
        result.extend_from_slice(&word.to_le_bytes());
    }
    result
}

fn build_text_shards(
    entries: &[&EncodedEntry<'_>],
    node_indices: &BTreeMap<Vec<u8>, usize>,
) -> Result<BTreeMap<usize, Vec<u8>>, AzooKeyBuilderError> {
    let mut rows_by_reading = BTreeMap::<String, Vec<&AzooKeyDictionaryEntry>>::new();
    let mut ids_by_reading = BTreeMap::<String, Vec<u8>>::new();
    for encoded in entries {
        rows_by_reading
            .entry(encoded.entry.ruby.clone())
            .or_default()
            .push(encoded.entry);
        ids_by_reading
            .entry(encoded.entry.ruby.clone())
            .or_insert_with(|| encoded.ids.clone());
    }

    let mut shard_items = BTreeMap::<usize, BTreeMap<usize, Vec<u8>>>::new();
    for (reading, rows) in rows_by_reading {
        let count =
            u16::try_from(rows.len()).map_err(|_| AzooKeyBuilderError::RowCountOverflow {
                reading: reading.clone(),
                count: rows.len(),
            })?;
        let ids = &ids_by_reading[&reading];
        let node_index = node_indices.get(ids).copied().unwrap_or(1);
        let shard = node_index >> SHARD_SHIFT;
        let local = node_index & LOCAL_MASK;
        shard_items
            .entry(shard)
            .or_default()
            .insert(local, make_payload(&reading, &rows, count));
    }

    shard_items
        .into_iter()
        .map(|(shard, items)| build_aligned_shard(shard, &items).map(|bytes| (shard, bytes)))
        .collect()
}

fn make_payload(reading: &str, rows: &[&AzooKeyDictionaryEntry], count: u16) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&count.to_le_bytes());
    for row in rows {
        payload.extend_from_slice(&row.lcid.to_le_bytes());
        payload.extend_from_slice(&row.rcid.to_le_bytes());
        payload.extend_from_slice(&row.mid.to_le_bytes());
        payload.extend_from_slice(&row.value_bits.to_le_bytes());
    }
    payload.extend_from_slice(reading.as_bytes());
    for row in rows {
        payload.push(b'\t');
        if row.word != reading {
            payload.extend_from_slice(row.word.as_bytes());
        }
    }
    payload
}

fn build_aligned_shard(
    shard: usize,
    items: &BTreeMap<usize, Vec<u8>>,
) -> Result<Vec<u8>, AzooKeyBuilderError> {
    let empty = 0_u16.to_le_bytes();
    let header_size = 2_usize + ENTRIES_PER_SHARD * 4;
    let mut offset =
        u32::try_from(header_size).map_err(|_| AzooKeyBuilderError::OffsetOverflow { shard })?;
    let mut offsets = Vec::with_capacity(ENTRIES_PER_SHARD);
    for local in 0..ENTRIES_PER_SHARD {
        offsets.push(offset);
        let payload_length = items.get(&local).map_or(empty.len(), Vec::len);
        let payload_length = u32::try_from(payload_length)
            .map_err(|_| AzooKeyBuilderError::OffsetOverflow { shard })?;
        offset = offset
            .checked_add(payload_length)
            .ok_or(AzooKeyBuilderError::OffsetOverflow { shard })?;
    }
    let mut result = Vec::with_capacity(offset as usize);
    result.extend_from_slice(&ENTRIES_PER_SHARD_U16.to_le_bytes());
    for offset in offsets {
        result.extend_from_slice(&offset.to_le_bytes());
    }
    for local in 0..ENTRIES_PER_SHARD {
        result.extend_from_slice(items.get(&local).map_or(empty.as_slice(), Vec::as_slice));
    }
    Ok(result)
}

fn collect_files(root: &Path) -> Result<BTreeMap<String, String>, AzooKeyBuilderError> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = BTreeMap::new();
    while let Some(directory) = pending.pop() {
        let mut entries = fs::read_dir(&directory)
            .map_err(|source| file_error(&directory, source))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| file_error(&directory, source))?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|source| file_error(&path, source))?;
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() {
                let relative = relative_path(root, &path)?;
                files.insert(relative, hash_file(&path)?);
            } else {
                return Err(AzooKeyBuilderError::UnsupportedSourceEntry(path));
            }
        }
    }
    Ok(files)
}

fn relative_path(root: &Path, path: &Path) -> Result<String, AzooKeyBuilderError> {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .map_err(|error| {
            file_error(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, error.to_string()),
            )
        })
}

fn should_copy(relative: &str) -> bool {
    relative != "rebuild-manifest.json"
        && (!relative.starts_with("louds/") || relative == "louds/charID.chid")
}

fn compare_file_sets(
    source: &BTreeMap<String, String>,
    rebuilt: &BTreeMap<String, String>,
) -> RebuildComparisonSummary {
    let identical_file_count = rebuilt
        .iter()
        .filter(|(path, hash)| source.get(*path).is_some_and(|source| source == *hash))
        .count();
    let changed_file_count = rebuilt
        .iter()
        .filter(|(path, hash)| source.get(*path).is_some_and(|source| source != *hash))
        .count();
    let added_file_count = rebuilt
        .keys()
        .filter(|path| !source.contains_key(*path))
        .count();
    let removed_file_count = source
        .keys()
        .filter(|path| !rebuilt.contains_key(*path))
        .count();
    RebuildComparisonSummary {
        source_file_count: source.len(),
        rebuilt_file_count: rebuilt.len(),
        identical_file_count,
        changed_file_count,
        added_file_count,
        removed_file_count,
    }
}

fn staging_path(output: &Path) -> PathBuf {
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let name = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Dictionary");
    let sequence = REBUILD_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{}.{}.partial",
        std::process::id(),
        sequence
    ))
}

fn create_parent(path: &Path) -> Result<(), AzooKeyBuilderError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| file_error(parent, source))
}

fn read_file(path: &Path) -> Result<Vec<u8>, AzooKeyBuilderError> {
    fs::read(path).map_err(|source| file_error(path, source))
}

fn hash_file(path: &Path) -> Result<String, AzooKeyBuilderError> {
    Ok(format!("{:x}", Sha256::digest(read_file(path)?)))
}

fn file_error(path: &Path, source: io::Error) -> AzooKeyBuilderError {
    AzooKeyBuilderError::FileSystem {
        path: path.to_path_buf(),
        source,
    }
}
