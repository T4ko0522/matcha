use matcha_eval::{
    AzooKeyDictionaryEntry, MappingConfig, MappingDecisionReason, MappingDiagnosticDecision,
    MappingSplitConfig, MozcDictionaryEntry, MozcEntryDecision, apply_mozc_mapping,
    train_mozc_mapping,
};
use sha2::{Digest, Sha256};

fn mozc(reading: &str, surface: &str, lid: u32, rid: u32) -> MozcDictionaryEntry {
    MozcDictionaryEntry {
        source_revision: "mozc-fixture".into(),
        source_file: "dictionary00.txt".into(),
        source_line: 1,
        source_file_sha256: "source-hash".into(),
        raw_reading: reading.into(),
        raw_surface: surface.into(),
        reading_katakana: reading.into(),
        surface: surface.into(),
        source_lid: lid,
        source_rid: rid,
        source_cost: 1000,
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

fn azoo(reading: &str, surface: &str, lcid: u16, rcid: u16, mid: u16) -> AzooKeyDictionaryEntry {
    AzooKeyDictionaryEntry {
        source_file: "fixture.loudstxt3".into(),
        slot_index: 0,
        row_index: 0,
        ruby: reading.into(),
        word: surface.into(),
        lcid,
        rcid,
        mid,
        value: -10.0,
        value_bits: (-10.0_f32).to_bits(),
    }
}

fn all_train_config() -> MappingConfig {
    MappingConfig {
        schema_version: 1,
        split: MappingSplitConfig {
            schema_version: 1,
            seed: "mapping-contract-v1".into(),
            bucket_count: 100,
            train_buckets: 100,
            dev_buckets: 0,
        },
        minimum_support_candidates: vec![1],
        confidence_candidates: vec![1.0],
        dev_accuracy_floor: 0.99,
    }
}

fn split_bucket(reading: &str, surface: &str, split: &MappingSplitConfig) -> u64 {
    fn field(hasher: &mut Sha256, bytes: &[u8]) {
        hasher.update(u64::try_from(bytes.len()).unwrap().to_be_bytes());
        hasher.update(bytes);
    }
    let mut hasher = Sha256::new();
    field(&mut hasher, b"matcha-mapping-split");
    hasher.update(split.schema_version.to_be_bytes());
    field(&mut hasher, split.seed.as_bytes());
    field(&mut hasher, reading.as_bytes());
    field(&mut hasher, surface.as_bytes());
    let digest = hasher.finalize();
    u64::from_be_bytes(digest[..8].try_into().unwrap()) % u64::from(split.bucket_count)
}

fn pairs_in_range(
    prefix: &str,
    count: usize,
    split: &MappingSplitConfig,
    range: std::ops::Range<u64>,
) -> Vec<(String, String)> {
    (0..)
        .map(|index| (format!("{prefix}{index}"), format!("語{prefix}{index}")))
        .filter(|(reading, surface)| range.contains(&split_bucket(reading, surface, split)))
        .take(count)
        .collect()
}

#[test]
fn ambiguous_pairs_are_excluded_and_novel_entries_require_both_predictions() {
    let source = vec![
        mozc("アメ", "飴", 10, 11),
        mozc("ハシ", "橋", 20, 21),
        mozc("ハシ", "橋", 22, 23),
        mozc("カミ", "紙", 30, 31),
        mozc("アメダマ", "飴玉", 10, 11),
        mozc("ミチ", "未知", 999, 999),
    ];
    let standard = vec![
        azoo("アメ", "飴", 1, 2, 3),
        azoo("ハシ", "橋", 4, 5, 6),
        azoo("カミ", "紙", 7, 8, 9),
        azoo("カミ", "紙", 70, 80, 90),
    ];

    let model = train_mozc_mapping(&source, &standard, all_train_config()).unwrap();
    assert_eq!(model.metrics.teacher_pair_count, 1);
    assert_eq!(model.metrics.excluded_ambiguous_source_pair_count, 1);
    assert_eq!(model.metrics.excluded_ambiguous_target_pair_count, 1);
    assert_eq!(model.rules.len(), 1);

    let result = apply_mozc_mapping(&model, &source, &standard).unwrap();
    assert_eq!(result.metrics.overlap_teacher_count, 4);
    assert_eq!(result.metrics.accepted_novel_count, 1);
    assert_eq!(result.metrics.quarantined_novel_count, 1);

    let overlap = &result.entries[0];
    assert_eq!(overlap.decision, MozcEntryDecision::OverlapTeacher);
    assert_eq!(overlap.target_lcid, None);
    assert_eq!(overlap.target_value, None);

    let accepted = &result.entries[4];
    assert_eq!(accepted.decision, MozcEntryDecision::Accepted);
    assert_eq!(
        (
            accepted.target_lcid,
            accepted.target_rcid,
            accepted.target_mid
        ),
        (Some(1), Some(2), Some(3))
    );
    assert_eq!(accepted.target_value, None);

    let unknown = &result.entries[5];
    assert_eq!(unknown.decision, MozcEntryDecision::Quarantined);
    assert_eq!(
        result.decisions[5].reason,
        MappingDecisionReason::UnobservedSourceIds
    );
}

#[test]
fn model_and_decisions_are_reproducible_for_reordered_inputs() {
    let mut source = vec![mozc("アメ", "飴", 10, 11), mozc("アメダマ", "飴玉", 10, 11)];
    let mut standard = vec![azoo("アメ", "飴", 1, 2, 3)];

    let first = train_mozc_mapping(&source, &standard, all_train_config()).unwrap();
    source.reverse();
    standard.reverse();
    let second = train_mozc_mapping(&source, &standard, all_train_config()).unwrap();

    assert_eq!(first, second);
    assert_eq!(first.model_hash.len(), 64);
    assert_eq!(first.input_hash.len(), 64);
}

#[test]
fn dev_selects_maximum_coverage_meeting_accuracy_without_changing_train_rules() {
    let split = MappingSplitConfig {
        schema_version: 7,
        seed: "leakage-contract".into(),
        bucket_count: 100,
        train_buckets: 50,
        dev_buckets: 50,
    };
    let train_a = pairs_in_range("TA", 1, &split, 0..50);
    let train_b = pairs_in_range("TB", 3, &split, 0..50);
    let dev_a = pairs_in_range("DA", 1, &split, 50..100);
    let dev_b = pairs_in_range("DB", 1, &split, 50..100);
    let mut source = Vec::new();
    let mut standard = Vec::new();
    for (reading, surface) in &train_a {
        source.push(mozc(reading, surface, 10, 11));
        standard.push(azoo(reading, surface, 1, 2, 3));
    }
    for (index, (reading, surface)) in train_b.iter().enumerate() {
        source.push(mozc(reading, surface, 20, 21));
        let target = if index < 2 { (4, 5, 6) } else { (40, 50, 60) };
        standard.push(azoo(reading, surface, target.0, target.1, target.2));
    }
    for (reading, surface) in &dev_a {
        source.push(mozc(reading, surface, 10, 11));
        standard.push(azoo(reading, surface, 1, 2, 3));
    }
    for (reading, surface) in &dev_b {
        source.push(mozc(reading, surface, 20, 21));
        standard.push(azoo(reading, surface, 40, 50, 6));
    }

    let model = train_mozc_mapping(
        &source,
        &standard,
        MappingConfig {
            schema_version: 1,
            split,
            minimum_support_candidates: vec![1],
            confidence_candidates: vec![0.6, 1.0],
            dev_accuracy_floor: 0.99,
        },
    )
    .unwrap();

    assert!((model.selected_thresholds.minimum_confidence - 1.0).abs() < f64::EPSILON);
    assert_eq!(model.metrics.train_teacher_count, 4);
    assert_eq!(model.metrics.dev.teacher_count, 2);
    assert_eq!(model.metrics.dev.classified_count, 1);
    assert_eq!(model.metrics.dev.accuracy, Some(1.0));
    assert!((model.metrics.dev.coverage - 0.5).abs() < f64::EPSILON);
    let cid = &model.diagnostics.cid_pair;
    let mid = &model.diagnostics.mid;
    let joint = &model.diagnostics.joint;
    assert_eq!(cid.decision, MappingDiagnosticDecision::Selected);
    assert_eq!(mid.decision, MappingDiagnosticDecision::Selected);
    assert_eq!(joint.decision, MappingDiagnosticDecision::Selected);
    assert!(
        (cid.selected_thresholds.as_ref().unwrap().minimum_confidence - 1.0).abs() < f64::EPSILON
    );
    assert!(
        (mid.selected_thresholds.as_ref().unwrap().minimum_confidence - 0.6).abs() < f64::EPSILON
    );
    assert!(
        (joint
            .selected_thresholds
            .as_ref()
            .unwrap()
            .minimum_confidence
            - 1.0)
            .abs()
            < f64::EPSILON
    );
    assert!((mid.dev.as_ref().unwrap().coverage - 1.0).abs() < f64::EPSILON);
    assert!((cid.dev.as_ref().unwrap().coverage - 0.5).abs() < f64::EPSILON);
    let stable_rule = model
        .rules
        .iter()
        .find(|rule| rule.source.lid == 10)
        .unwrap();
    assert_eq!((stable_rule.cid.value.lcid, stable_rule.mid.value), (1, 3));
}

#[test]
fn unavailable_individual_diagnostic_is_serialized_as_hold_without_test_selection() {
    let split = MappingSplitConfig {
        schema_version: 1,
        seed: "diagnostic-hold".into(),
        bucket_count: 100,
        train_buckets: 50,
        dev_buckets: 50,
    };
    let train_a = pairs_in_range("HA", 3, &split, 0..50);
    let train_b = pairs_in_range("HB", 1, &split, 0..50);
    let dev_a = pairs_in_range("HC", 1, &split, 50..100);
    let dev_b = pairs_in_range("HD", 1, &split, 50..100);
    let mut source = Vec::new();
    let mut standard = Vec::new();
    for (index, (reading, surface)) in train_a.iter().enumerate() {
        source.push(mozc(reading, surface, 30, 31));
        standard.push(azoo(reading, surface, 1, 2, if index < 2 { 3 } else { 30 }));
    }
    for (reading, surface) in &train_b {
        source.push(mozc(reading, surface, 40, 41));
        standard.push(azoo(reading, surface, 4, 5, 6));
    }
    for (reading, surface) in &dev_a {
        source.push(mozc(reading, surface, 30, 31));
        standard.push(azoo(reading, surface, 10, 20, 3));
    }
    for (reading, surface) in &dev_b {
        source.push(mozc(reading, surface, 40, 41));
        standard.push(azoo(reading, surface, 4, 5, 6));
    }

    let model = train_mozc_mapping(
        &source,
        &standard,
        MappingConfig {
            schema_version: 1,
            split,
            minimum_support_candidates: vec![1, 2],
            confidence_candidates: vec![1.0],
            dev_accuracy_floor: 0.99,
        },
    )
    .unwrap();

    assert_eq!(
        model.diagnostics.cid_pair.decision,
        MappingDiagnosticDecision::Hold
    );
    assert_eq!(model.diagnostics.cid_pair.selected_thresholds, None);
    assert_eq!(model.diagnostics.cid_pair.dev, None);
    assert_eq!(model.diagnostics.cid_pair.test, None);
    assert_eq!(
        model.diagnostics.joint.decision,
        MappingDiagnosticDecision::Selected
    );
    let json = serde_json::to_value(&model).unwrap();
    assert!(json["diagnostics"]["cid_pair"]["selected_thresholds"].is_null());
}
