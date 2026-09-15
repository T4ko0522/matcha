use std::fs;
use std::io::Cursor;

use matcha_eval::{
    MozcEntryDecision, import_mozc_dictionary_directory, parse_mozc_dictionary,
    parse_mozc_id_definitions, sha256_file,
};
use tempfile::tempdir;

#[test]
fn mozc_import_preserves_ids_cost_raw_text_and_pos_features() {
    let definitions = parse_mozc_id_definitions(Cursor::new(
        "10 名詞,固有名詞,地域,一般,*,*,*\n20 名詞,一般,*,*,*,*,*\n",
    ))
    .expect("id.def fixture should parse");
    let entries = parse_mozc_dictionary(
        Cursor::new("とうきょう\t10\t20\t-15\t東京\n"),
        "dictionary00.txt",
        "source-hash",
        "source-revision",
        &definitions,
    )
    .expect("dictionary fixture should parse");

    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.source_revision, "source-revision");
    assert_eq!(entry.source_file, "dictionary00.txt");
    assert_eq!(entry.source_line, 1);
    assert_eq!(entry.source_file_sha256, "source-hash");
    assert_eq!(entry.raw_reading, "とうきょう");
    assert_eq!(entry.reading_katakana, "トウキョウ");
    assert_eq!(entry.raw_surface, "東京");
    assert_eq!(entry.surface, "東京");
    assert_eq!(entry.source_lid, 10);
    assert_eq!(entry.source_rid, 20);
    assert_eq!(entry.source_cost, -15);
    assert_eq!(entry.source_label, None);
    assert_eq!(
        entry.source_left_features,
        ["名詞", "固有名詞", "地域", "一般", "*", "*", "*"]
    );
    assert_eq!(
        entry.source_right_features,
        ["名詞", "一般", "*", "*", "*", "*", "*"]
    );
    assert_eq!(entry.decision, MozcEntryDecision::Unclassified);
}

#[test]
fn mozc_import_preserves_the_optional_special_token_label() {
    let definitions = parse_mozc_id_definitions(Cursor::new("1841 名詞,固有名詞,一般,*,*,*,*\n"))
        .expect("id.def fixture should parse");

    let entries = parse_mozc_dictionary(
        Cursor::new("あばんしあ\t1841\t1841\t8852\tアヴァンシア\tSPELLING_CORRECTION\n"),
        "dictionary09.txt",
        "source-hash",
        "source-revision",
        &definitions,
    )
    .expect("Mozc's optional sixth label column should parse");

    assert_eq!(
        entries[0].source_label.as_deref(),
        Some("SPELLING_CORRECTION")
    );
    assert_eq!(entries[0].raw_surface, "アヴァンシア");
}

#[test]
fn mozc_import_rejects_unknown_ids_instead_of_dropping_metadata() {
    let definitions = parse_mozc_id_definitions(Cursor::new("10 名詞,固有名詞,地域,一般,*,*,*\n"))
        .expect("id.def fixture should parse");

    let error = parse_mozc_dictionary(
        Cursor::new("とうきょう\t10\t999\t5000\t東京\n"),
        "dictionary00.txt",
        "source-hash",
        "source-revision",
        &definitions,
    )
    .expect_err("unknown right ID must be rejected");

    assert!(error.to_string().contains("unknown right ID 999"));
    assert!(error.to_string().contains("line 1"));
}

#[test]
fn directory_import_writes_shards_and_manifest_atomically() {
    let directory = tempdir().expect("temporary directory should be created");
    let input = directory.path().join("input");
    let output = directory.path().join("output");
    fs::create_dir(&input).expect("input directory should be created");
    fs::write(
        input.join("id.def"),
        "10 名詞,固有名詞,地域,一般,*,*,*\n20 名詞,一般,*,*,*,*,*\n",
    )
    .expect("id.def should be written");
    fs::write(
        input.join("dictionary00.txt"),
        "とうきょう\t10\t20\t5000\t東京\n",
    )
    .expect("dictionary shard should be written");
    let id_hash = sha256_file(input.join("id.def")).expect("id.def should hash");

    let manifest = import_mozc_dictionary_directory(&input, &output, "revision", &id_hash)
        .expect("directory import should complete");

    assert_eq!(manifest.total_entry_count, 1);
    assert_eq!(manifest.shards.len(), 1);
    assert_eq!(manifest.shards[0].name, "dictionary00.txt");
    assert_eq!(manifest.shards[0].entry_count, 1);
    assert!(output.join("dictionary00.jsonl").is_file());
    assert_eq!(
        manifest.shards[0].output_sha256,
        sha256_file(output.join("dictionary00.jsonl")).unwrap()
    );
    assert!(output.join("manifest.json").is_file());
}
