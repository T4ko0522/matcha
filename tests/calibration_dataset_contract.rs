use matcha_eval::{
    AzooKeyDictionaryEntry, CalibrationDatasetConfig, CalibrationGateDecision, CalibrationMetrics,
    CalibrationSplit, CalibrationSplitEvaluation, MozcDictionaryEntry, MozcEntryDecision,
    build_cost_calibration_dataset, evaluate_calibration_gate, train_cost_calibration,
    write_cost_calibration_artifacts,
};

fn mozc(reading: &str, surface: &str, cost: i32) -> MozcDictionaryEntry {
    MozcDictionaryEntry {
        source_revision: "fixture".into(),
        source_file: "dictionary00.txt".into(),
        source_line: 1,
        source_file_sha256: "hash".into(),
        raw_reading: reading.into(),
        raw_surface: surface.into(),
        reading_katakana: reading.into(),
        surface: surface.into(),
        source_lid: 1,
        source_rid: 1,
        source_cost: cost,
        source_label: None,
        source_left_features: vec![],
        source_right_features: vec![],
        target_lcid: None,
        target_rcid: None,
        target_mid: None,
        target_value: None,
        mapping_model_hash: None,
        calibration_model_hash: None,
        decision: MozcEntryDecision::Unclassified,
        reason: None,
    }
}

fn azoo(reading: &str, surface: &str, value: f32) -> AzooKeyDictionaryEntry {
    AzooKeyDictionaryEntry {
        source_file: "fixture".into(),
        slot_index: 0,
        row_index: 0,
        ruby: reading.into(),
        word: surface.into(),
        lcid: 1,
        rcid: 1,
        mid: 1,
        value,
        value_bits: value.to_bits(),
    }
}

fn config() -> CalibrationDatasetConfig {
    CalibrationDatasetConfig {
        schema_version: 1,
        split_schema_version: 1,
        seed: "calibration-contract-v1".into(),
    }
}

#[test]
fn excludes_ambiguous_pairs_and_keeps_connected_families_in_one_split() {
    let mut source = vec![
        mozc("アメ", "飴", 100),
        mozc("アメ", "雨", 200),
        mozc("キャンディ", "飴", 300),
        mozc("ハシ", "橋", 400),
        mozc("ハシ", "橋", 401),
        mozc("カミ", "紙", 500),
        mozc("トクシュ", "特殊", 600),
    ];
    source.last_mut().unwrap().source_label = Some("SPELLING_CORRECTION".into());
    let standard = vec![
        azoo("アメ", "飴", -1.0),
        azoo("アメ", "雨", -2.0),
        azoo("キャンディ", "飴", -3.0),
        azoo("ハシ", "橋", -4.0),
        azoo("カミ", "紙", -5.0),
        azoo("カミ", "紙", -5.5),
        azoo("トクシュ", "特殊", -6.0),
        azoo("ムコウ", "無効", 1.0),
    ];

    let dataset = build_cost_calibration_dataset(&source, &standard, config()).unwrap();
    assert_eq!(
        dataset.input_sha256,
        "53fe8f9bb69df84dc6047a45667372c0596074488ee95f2cc738b6557b32faf0"
    );
    assert_eq!(dataset.summary.teacher_pair_count, 3);
    assert_eq!(dataset.summary.excluded_special_label_entry_count, 1);
    assert_eq!(dataset.summary.excluded_ambiguous_source_cost_pair_count, 1);
    assert_eq!(
        dataset.summary.excluded_ambiguous_target_value_pair_count,
        1
    );
    assert_eq!(dataset.summary.excluded_invalid_target_entry_count, 1);
    let family_ids = dataset
        .teachers
        .iter()
        .map(|teacher| teacher.family_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(family_ids.len(), 1);
    let splits = dataset
        .teachers
        .iter()
        .map(|teacher| teacher.split)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(splits.len(), 1);

    let mut reversed_source = source.clone();
    let mut reversed_standard = standard.clone();
    reversed_source.reverse();
    reversed_standard.reverse();
    assert_eq!(
        dataset,
        build_cost_calibration_dataset(&reversed_source, &reversed_standard, config()).unwrap()
    );
}

fn metrics(mae: f64, rmse: f64, out_of_support_rate: f64) -> CalibrationMetrics {
    CalibrationMetrics {
        sample_count: 100,
        predicted_count: 100,
        out_of_support_rate,
        mae: Some(mae),
        rmse: Some(rmse),
        median_absolute_error: None,
        p95_absolute_error: None,
        signed_mean_error: None,
    }
}

#[test]
fn gate_requires_both_dev_errors_to_improve_and_support_loss_at_most_one_percent() {
    let pass = CalibrationSplitEvaluation {
        model: metrics(1.0, 2.0, 0.01),
        train_mean_baseline: metrics(1.1, 2.1, 0.0),
    };
    assert_eq!(
        evaluate_calibration_gate(&pass).decision,
        CalibrationGateDecision::Pass
    );

    let equal_mae = CalibrationSplitEvaluation {
        model: metrics(1.1, 2.0, 0.0),
        train_mean_baseline: metrics(1.1, 2.1, 0.0),
    };
    assert_eq!(
        evaluate_calibration_gate(&equal_mae).decision,
        CalibrationGateDecision::Hold
    );
    let unsupported = CalibrationSplitEvaluation {
        model: metrics(1.0, 2.0, 0.011),
        train_mean_baseline: metrics(1.1, 2.1, 0.0),
    };
    assert_eq!(
        evaluate_calibration_gate(&unsupported).decision,
        CalibrationGateDecision::Hold
    );
}

#[test]
fn split_ratio_is_fixed_to_seventy_fifteen_fifteen() {
    let mut source = Vec::new();
    let mut standard = Vec::new();
    for index in 0..5000 {
        let reading = format!("ヨミ{index}");
        let surface = format!("語{index}");
        source.push(mozc(&reading, &surface, index));
        let target = f32::from(i16::try_from(index).unwrap());
        standard.push(azoo(&reading, &surface, -(target + 1.0)));
    }
    let dataset = build_cost_calibration_dataset(&source, &standard, config()).unwrap();
    let as_f64 = |count| f64::from(u32::try_from(count).unwrap());
    let total = as_f64(dataset.summary.teacher_pair_count);
    let train = as_f64(dataset.summary.train_teacher_count) / total;
    let dev = as_f64(dataset.summary.dev_teacher_count) / total;
    let test = as_f64(dataset.summary.test_teacher_count) / total;
    assert!((train - 0.70).abs() < 0.03, "train={train}");
    assert!((dev - 0.15).abs() < 0.03, "dev={dev}");
    assert!((test - 0.15).abs() < 0.03, "test={test}");
    assert_eq!(
        dataset
            .teachers
            .iter()
            .filter(|teacher| teacher.split == CalibrationSplit::Train)
            .count(),
        dataset.summary.train_teacher_count
    );

    let artifacts = train_cost_calibration(&source, &standard, config()).unwrap();
    assert_eq!(
        artifacts.evaluation.test.model.sample_count,
        dataset.summary.test_teacher_count
    );
    let temporary = tempfile::tempdir().unwrap();
    let output = temporary.path().join("calibration");
    write_cost_calibration_artifacts(&output, &artifacts).unwrap();
    for name in [
        "dataset.json",
        "model.json",
        "evaluation.json",
        "summary.json",
    ] {
        assert!(output.join(name).is_file(), "missing {name}");
    }
}
