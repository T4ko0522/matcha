use std::fs;

use matcha_eval::{
    AzooKeyDictionaryError, import_azookey_dictionary_directory, parse_azookey_loudstxt3,
    sha256_file,
};
use tempfile::tempdir;

fn record(lcid: u16, rcid: u16, mid: u16, value_bits: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&lcid.to_le_bytes());
    bytes.extend_from_slice(&rcid.to_le_bytes());
    bytes.extend_from_slice(&mid.to_le_bytes());
    bytes.extend_from_slice(&value_bits.to_le_bytes());
    bytes
}

fn one_slot(payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&6_u32.to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn decoder_preserves_every_entry_field_and_expands_an_empty_word_to_ruby() {
    let mut first_payload = Vec::new();
    first_payload.extend_from_slice(&2_u16.to_le_bytes());
    first_payload.extend(record(1, 2, 3, 0xc120_0000));
    first_payload.extend(record(4, 5, 6, 0x3fc0_0000));
    first_payload.extend_from_slice("かな\t仮名\t".as_bytes());

    let first_offset = 10_u32;
    let second_offset = first_offset + u32::try_from(first_payload.len()).unwrap();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&first_offset.to_le_bytes());
    bytes.extend_from_slice(&second_offset.to_le_bytes());
    bytes.extend(first_payload);
    bytes.extend_from_slice(&0_u16.to_le_bytes());

    let entries = parse_azookey_loudstxt3(&bytes, "[30AB]0.loudstxt3")
        .expect("valid loudstxt3 fixture should decode");

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].source_file, "[30AB]0.loudstxt3");
    assert_eq!(entries[0].slot_index, 0);
    assert_eq!(entries[0].row_index, 0);
    assert_eq!(entries[0].ruby, "かな");
    assert_eq!(entries[0].word, "仮名");
    assert_eq!(entries[0].lcid, 1);
    assert_eq!(entries[0].rcid, 2);
    assert_eq!(entries[0].mid, 3);
    assert_eq!(entries[0].value.to_bits(), (-10.0_f32).to_bits());
    assert_eq!(entries[0].value_bits, 0xc120_0000);
    assert_eq!(entries[1].row_index, 1);
    assert_eq!(entries[1].ruby, "かな");
    assert_eq!(entries[1].word, "かな");
    assert_eq!(entries[1].lcid, 4);
    assert_eq!(entries[1].rcid, 5);
    assert_eq!(entries[1].mid, 6);
    assert_eq!(entries[1].value.to_bits(), 1.5_f32.to_bits());
    assert_eq!(entries[1].value_bits, 0x3fc0_0000);
}

#[test]
fn decoder_rejects_offsets_that_do_not_partition_the_whole_file() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&10_u32.to_le_bytes());
    bytes.extend_from_slice(&9_u32.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);

    let error = parse_azookey_loudstxt3(&bytes, "broken.loudstxt3")
        .expect_err("decreasing offsets must be rejected");

    assert!(matches!(
        error,
        AzooKeyDictionaryError::InvalidOffset { .. }
    ));
}

#[test]
fn decoder_rejects_invalid_utf8_wrong_text_field_count_and_non_finite_values() {
    let invalid_utf8 = one_slot(&[1, 0, 1, 0, 2, 0, 3, 0, 0, 0, 32, 193, 0xff]);
    assert!(matches!(
        parse_azookey_loudstxt3(&invalid_utf8, "utf8.loudstxt3"),
        Err(AzooKeyDictionaryError::InvalidUtf8 { .. })
    ));

    let wrong_fields = one_slot(&[
        1, 0, 1, 0, 2, 0, 3, 0, 0, 0, 32, 193, b'r', b'u', b'b', b'y',
    ]);
    assert!(matches!(
        parse_azookey_loudstxt3(&wrong_fields, "fields.loudstxt3"),
        Err(AzooKeyDictionaryError::InvalidTextFields { .. })
    ));

    let non_finite = one_slot(&[1, 0, 1, 0, 2, 0, 3, 0, 0, 0, 128, 127, b'r', b'\t', b'w']);
    assert!(matches!(
        parse_azookey_loudstxt3(&non_finite, "finite.loudstxt3"),
        Err(AzooKeyDictionaryError::NonFiniteValue { .. })
    ));
}

#[test]
fn directory_import_orders_shards_hashes_them_and_publishes_atomically() {
    let directory = tempdir().expect("temporary directory should be created");
    let input = directory.path().join("input");
    let louds = input.join("louds");
    let output = directory.path().join("output");
    fs::create_dir_all(&louds).expect("louds directory should be created");

    let mut payload = Vec::new();
    payload.extend_from_slice(&1_u16.to_le_bytes());
    payload.extend(record(9, 10, 11, (-2.5_f32).to_bits()));
    payload.extend_from_slice("よみ\t表記".as_bytes());
    fs::write(louds.join("b.loudstxt3"), one_slot(&payload)).unwrap();
    fs::write(louds.join("a.loudstxt3"), one_slot(&[0, 0])).unwrap();

    let manifest = import_azookey_dictionary_directory(&input, &output)
        .expect("directory import should complete");

    assert_eq!(manifest.total_entry_count, 1);
    assert_eq!(manifest.shards.len(), 2);
    assert_eq!(manifest.shards[0].name, "a.loudstxt3");
    assert_eq!(manifest.shards[0].entry_count, 0);
    assert_eq!(
        manifest.shards[0].sha256,
        sha256_file(louds.join("a.loudstxt3")).unwrap()
    );
    assert_eq!(manifest.shards[1].name, "b.loudstxt3");
    assert_eq!(manifest.shards[1].entry_count, 1);
    assert_eq!(
        manifest.shards[1].output_sha256,
        sha256_file(output.join("b.jsonl")).unwrap()
    );
    assert!(output.join("a.jsonl").is_file());
    assert!(output.join("b.jsonl").is_file());
    assert!(output.join("manifest.json").is_file());

    let error = import_azookey_dictionary_directory(&input, &output)
        .expect_err("an existing destination must not be replaced");
    assert!(matches!(error, AzooKeyDictionaryError::OutputExists(_)));
}
