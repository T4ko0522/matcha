use std::fs;

use matcha_eval::{DataQuality, import_ajimee};
use tempfile::tempdir;

const SOURCE_URL: &str = "https://github.com/azooKey/AJIMEE-Bench";
const REVISION: &str = "401666cd56d1a570c2021798b64b6da4396bfd45";

#[test]
fn importer_preserves_answers_and_context_without_treating_helper_splits_as_gold() {
    let directory = tempdir().expect("temporary directory should be created");
    let input = directory.path().join("evaluation_items.json");
    fs::write(
        &input,
        r#"[
          {
            "index":"14",
            "context_text":"",
            "input":"キョウハハレル",
            "expected_output":["今日は晴れる","今日は晴れる"],
            "original_text":"今日は晴れる。",
            "splitted_input_for_limited_input_length":["キョウハ","アメ"]
          }
        ]"#,
    )
    .expect("fixture should be written");

    let imported = import_ajimee(&input, SOURCE_URL, REVISION).expect("fixture should import");

    let case = &imported.dataset.cases()[0];
    assert_eq!(case.id, "ajimee-jwtd-v2-v1:14");
    assert_eq!(case.reading, "キョウハハレル");
    assert_eq!(case.left_context.as_deref(), Some(""));
    assert_eq!(case.expected, ["今日は晴れる", "今日は晴れる"]);
    assert_eq!(case.categories, ["ajimee"]);
    assert_eq!(case.quality, DataQuality::Gold);
    assert_eq!(case.split, "test");
    assert_eq!(case.gold_boundaries, None);

    let provenance = &imported.provenance[0];
    assert_eq!(provenance.normalized_id, case.id);
    assert_eq!(provenance.original.original_text, "今日は晴れる。");
    assert_eq!(
        provenance.original.splitted_input_for_limited_input_length,
        ["キョウハ", "アメ"]
    );
    assert_eq!(imported.source.repository, SOURCE_URL);
    assert_eq!(imported.source.revision, REVISION);
    assert_eq!(imported.source.transform_version, 1);
}

#[test]
fn importer_rejects_duplicate_source_indices() {
    let directory = tempdir().expect("temporary directory should be created");
    let input = directory.path().join("evaluation_items.json");
    let item = r#"{
      "index":"1","context_text":"","input":"アメ",
      "expected_output":["雨"],"original_text":"雨。",
      "splitted_input_for_limited_input_length":[]
    }"#;
    fs::write(&input, format!("[{item},{item}]")).expect("fixture should be written");

    let error = import_ajimee(&input, SOURCE_URL, REVISION)
        .expect_err("duplicate source IDs must be rejected");

    assert_eq!(error.to_string(), "duplicate case id: ajimee-jwtd-v2-v1:1");
}
