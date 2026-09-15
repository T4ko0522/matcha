use matcha_eval::{
    AzooKeyBuilderError, AzooKeyDictionaryEntry, build_azookey_dictionary,
    escape_azookey_identifier, parse_azookey_loudstxt3,
};

fn entry(
    ruby: &str,
    word: &str,
    row: usize,
    ids: (u16, u16, u16),
    bits: u32,
) -> AzooKeyDictionaryEntry {
    AzooKeyDictionaryEntry {
        source_file: "fixture".into(),
        slot_index: 0,
        row_index: row,
        ruby: ruby.into(),
        word: word.into(),
        lcid: ids.0,
        rcid: ids.1,
        mid: ids.2,
        value: f32::from_bits(bits),
        value_bits: bits,
    }
}

#[test]
fn builds_compatible_louds_and_roundtrips_entries_bit_for_bit() {
    let entries = vec![
        entry("ア", "阿", 0, (1, 2, 3), (-1.25_f32).to_bits()),
        entry("アイ", "愛", 1, (4, 5, 6), (-2.5_f32).to_bits()),
        entry("アイ", "藍", 2, (7, 8, 9), (-3.75_f32).to_bits()),
        entry("アウ", "アウ", 3, (10, 11, 12), (-4.0_f32).to_bits()),
    ];

    let files = build_azookey_dictionary(&entries, "\0アイウ".as_bytes()).unwrap();
    assert_eq!(files["[30A2].loudschars2"], vec![0, 0, 1, 2, 3]);
    assert_eq!(
        files["[30A2].louds"],
        vec![0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0xAC]
    );

    let decoded =
        parse_azookey_loudstxt3(&files["[30A2]0.loudstxt3"], "[30A2]0.loudstxt3").unwrap();
    let actual = decoded
        .iter()
        .map(|item| {
            (
                item.ruby.as_str(),
                item.word.as_str(),
                item.lcid,
                item.rcid,
                item.mid,
                item.value_bits,
            )
        })
        .collect::<Vec<_>>();
    let expected = entries
        .iter()
        .map(|item| {
            (
                item.ruby.as_str(),
                item.word.as_str(),
                item.lcid,
                item.rcid,
                item.mid,
                item.value_bits,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn output_is_deterministic_and_identifier_uses_utf16_code_units() {
    let entries = vec![entry("😀", "笑顔", 0, (1, 2, 3), 0xC020_0000)];
    let char_ids = "\0😀".as_bytes();
    assert_eq!(escape_azookey_identifier("😀"), "[D83D_DE00]");
    assert_eq!(
        build_azookey_dictionary(&entries, char_ids).unwrap(),
        build_azookey_dictionary(&entries, char_ids).unwrap()
    );
}

#[test]
fn rejects_unknown_characters_and_row_count_overflow() {
    let unknown = vec![entry("イ", "意", 0, (1, 2, 3), 0xBF80_0000)];
    assert!(matches!(
        build_azookey_dictionary(&unknown, "\0ア".as_bytes()),
        Err(AzooKeyBuilderError::UnknownCharacter {
            character: 'イ',
            ..
        })
    ));

    let one = entry("ア", "阿", 0, (1, 2, 3), 0xBF80_0000);
    let overflowing = vec![one; usize::from(u16::MAX) + 1];
    assert!(matches!(
        build_azookey_dictionary(&overflowing, "\0ア".as_bytes()),
        Err(AzooKeyBuilderError::RowCountOverflow { .. })
    ));
}

#[test]
fn rejects_character_id_overflow() {
    let character_ids = (0..257)
        .map(|offset| char::from_u32(0x1000 + offset).unwrap())
        .collect::<String>();
    assert!(matches!(
        build_azookey_dictionary(&[], character_ids.as_bytes()),
        Err(AzooKeyBuilderError::CharacterIdOverflow)
    ));
}
