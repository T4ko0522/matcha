use std::fs;

use matcha_eval::{
    AzooKeyDictionaryEntry, RebuildFileOrigin, rebuild_azookey_dictionary, sha256_file,
};
use tempfile::tempdir;

fn entry() -> AzooKeyDictionaryEntry {
    AzooKeyDictionaryEntry {
        source_file: "import.jsonl".into(),
        slot_index: 2,
        row_index: 0,
        ruby: "ア".into(),
        word: "阿".into(),
        lcid: 1,
        rcid: 2,
        mid: 3,
        value: -1.25,
        value_bits: (-1.25_f32).to_bits(),
    }
}

#[test]
fn rebuild_copies_assets_regenerates_only_louds_and_publishes_hash_manifest() {
    let temporary = tempdir().unwrap();
    let source = temporary.path().join("standard/Dictionary");
    fs::create_dir_all(source.join("louds")).unwrap();
    fs::create_dir_all(source.join("cb")).unwrap();
    fs::create_dir_all(source.join("p")).unwrap();
    fs::write(source.join("louds/charID.chid"), "\0ア").unwrap();
    fs::write(source.join("louds/[30A2].louds"), b"old-generated").unwrap();
    fs::write(source.join("louds/stale.loudstxt3"), b"stale").unwrap();
    fs::write(source.join("cb/0.binary"), [1, 2, 3]).unwrap();
    fs::write(source.join("p/0.binary"), [4, 5]).unwrap();
    fs::write(source.join("mm.binary"), [6, 7, 8]).unwrap();
    fs::write(source.join("rebuild-manifest.json"), b"stale-manifest").unwrap();
    let output = temporary.path().join("rebuilt/Dictionary");

    let manifest = rebuild_azookey_dictionary(&[entry()], &source, &output).unwrap();

    assert_eq!(fs::read(output.join("cb/0.binary")).unwrap(), [1, 2, 3]);
    assert_eq!(fs::read(output.join("p/0.binary")).unwrap(), [4, 5]);
    assert_eq!(fs::read(output.join("mm.binary")).unwrap(), [6, 7, 8]);
    assert_eq!(
        fs::read(output.join("louds/charID.chid")).unwrap(),
        "\0ア".as_bytes()
    );
    assert!(output.join("louds/[30A2].louds").is_file());
    assert!(output.join("louds/[30A2].loudschars2").is_file());
    assert!(output.join("louds/[30A2]0.loudstxt3").is_file());
    assert!(!output.join("louds/stale.loudstxt3").exists());

    assert_eq!(manifest.entry_count, 1);
    assert_eq!(manifest.files.len(), 7);
    assert_eq!(manifest.comparison.source_file_count, 7);
    assert_eq!(manifest.comparison.rebuilt_file_count, 7);
    assert_eq!(manifest.comparison.identical_file_count, 4);
    assert_eq!(manifest.comparison.changed_file_count, 1);
    assert_eq!(manifest.comparison.added_file_count, 2);
    assert_eq!(manifest.comparison.removed_file_count, 2);
    let copied = manifest
        .files
        .iter()
        .find(|file| file.path == "cb/0.binary")
        .unwrap();
    assert_eq!(copied.origin, RebuildFileOrigin::Copied);
    assert_eq!(
        copied.sha256,
        sha256_file(output.join("cb/0.binary")).unwrap()
    );
    assert_eq!(copied.source_sha256.as_ref(), Some(&copied.sha256));
    assert_eq!(copied.matches_source, Some(true));

    let on_disk: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("rebuild-manifest.json")).unwrap()).unwrap();
    assert_eq!(on_disk, serde_json::to_value(&manifest).unwrap());
}
