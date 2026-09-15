use std::fs;

use matcha_eval::{
    BenchmarkCase, DataQuality, load_dataset_jsonl, sha256_file, write_jsonl_atomic,
};
use serde::Serialize;
use tempfile::tempdir;

fn valid_case(id: &str) -> BenchmarkCase {
    BenchmarkCase {
        id: id.to_owned(),
        reading: "きょうははれる".to_owned(),
        left_context: Some("天気予報では".to_owned()),
        expected: vec!["今日は晴れる".to_owned()],
        categories: vec!["general-short".to_owned()],
        quality: DataQuality::Gold,
        split: "test".to_owned(),
        source: "fixture".to_owned(),
        document_id: Some("doc-1".to_owned()),
        entity_id: None,
        gold_boundaries: None,
    }
}

#[test]
fn jsonl_loader_returns_a_validated_dataset() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("cases.jsonl");
    let records = [valid_case("case-1"), valid_case("case-2")];
    let jsonl = records
        .iter()
        .map(|record| serde_json::to_string(record).expect("fixture should serialize"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, format!("{jsonl}\n")).expect("fixture should be written");

    let dataset = load_dataset_jsonl(&path).expect("valid JSONL should load");

    assert_eq!(dataset.cases(), records);
}

#[test]
fn jsonl_parse_errors_identify_the_source_line() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("cases.jsonl");
    let first = serde_json::to_string(&valid_case("case-1")).expect("fixture should serialize");
    fs::write(&path, format!("{first}\n{{not-json}}\n")).expect("fixture should be written");

    let error = load_dataset_jsonl(&path).expect_err("invalid JSON must be rejected");

    assert!(
        error.to_string().contains("line 2"),
        "error did not include its line: {error}"
    );
}

#[test]
fn jsonl_loader_applies_dataset_validation() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("cases.jsonl");
    let case = serde_json::to_string(&valid_case("duplicate")).expect("fixture should serialize");
    fs::write(&path, format!("{case}\n{case}\n")).expect("fixture should be written");

    let error = load_dataset_jsonl(&path).expect_err("duplicate IDs must be rejected");

    assert_eq!(error.to_string(), "duplicate case id: duplicate");
}

#[test]
fn records_are_written_as_newline_delimited_json() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("results.jsonl");
    let records = [valid_case("case-1"), valid_case("case-2")];

    write_jsonl_atomic(&path, &records).expect("records should be written");

    let contents = fs::read_to_string(&path).expect("artifact should be readable");
    assert_eq!(contents.lines().count(), 2);
    assert!(contents.ends_with('\n'));
    let decoded = contents
        .lines()
        .map(|line| serde_json::from_str::<BenchmarkCase>(line).expect("line should be JSON"))
        .collect::<Vec<_>>();
    assert_eq!(decoded, records);
}

#[derive(Debug)]
struct FailingRecord;

impl Serialize for FailingRecord {
    fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        Err(serde::ser::Error::custom(
            "intentional serialization failure",
        ))
    }
}

#[test]
fn failed_atomic_write_does_not_replace_a_completed_artifact() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("results.jsonl");
    fs::write(&path, "completed\n").expect("existing artifact should be written");

    let error = write_jsonl_atomic(&path, &[FailingRecord])
        .expect_err("serialization failure must be reported");

    assert!(
        error
            .to_string()
            .contains("intentional serialization failure")
    );
    assert_eq!(
        fs::read_to_string(&path).expect("existing artifact should remain"),
        "completed\n"
    );
    let entries = fs::read_dir(directory.path())
        .expect("directory should remain readable")
        .collect::<Result<Vec<_>, _>>()
        .expect("entries should be readable");
    assert_eq!(entries.len(), 1, "temporary artifact must be cleaned up");
}

#[test]
fn file_hash_is_lowercase_sha256() {
    let directory = tempdir().expect("temporary directory should be created");
    let path = directory.path().join("artifact");
    fs::write(&path, b"abc").expect("fixture should be written");

    let digest = sha256_file(&path).expect("hash should be calculated");

    assert_eq!(
        digest,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
