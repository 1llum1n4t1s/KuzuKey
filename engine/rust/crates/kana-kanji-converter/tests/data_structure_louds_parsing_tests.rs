//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/LOUDSParsingTests.swift` の移植（7 件）。
//! 期待値は元のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力の変換で、失敗したらテストが失敗してよい"
)]

use kana_kanji_converter::dictionary_management::data_structure::Louds;

mod louds_parsing_tests {
    use super::*;

    fn payload(count: u16, text: &str) -> Vec<u8> {
        let mut data = vec![(count & 0xff) as u8, (count >> 8) as u8];
        for _ in 0..count {
            data.extend([1, 0, 2, 0, 3, 0, 0, 0, 128, 191]);
        }
        data.extend(text.as_bytes());
        data
    }

    fn default_payload() -> Vec<u8> {
        payload(2, "ヨミ\t表記\t")
    }

    fn shard(payloads: &[Vec<u8>]) -> Vec<u8> {
        let count = payloads.len();
        let mut data = vec![(count & 0xff) as u8, (count >> 8) as u8];
        let mut offset = u32::try_from(2 + count * 4).expect("fits");
        for payload in payloads {
            data.extend(offset.to_le_bytes());
            offset += u32::try_from(payload.len()).expect("fits");
        }
        for payload in payloads {
            data.extend(payload);
        }
        data
    }

    fn words(
        parsed: &[kana_kanji_converter::dictionary_management::entry::DicdataElement],
    ) -> Vec<&str> {
        parsed.iter().map(|d| d.word.as_str()).collect()
    }

    #[test]
    fn test_valid_fields_and_trailing_omitted_word_in_data_slice() {
        let mut data = vec![255, 255, 255];
        data.extend(default_payload());
        let parsed = Louds::parse_binary(&data[3..]);
        assert_eq!(words(&parsed), ["表記", "ヨミ"]);
        assert_eq!(
            parsed.iter().map(|d| d.ruby.as_str()).collect::<Vec<_>>(),
            ["ヨミ", "ヨミ"]
        );
        assert_eq!(parsed.iter().map(|d| d.lcid).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(parsed.iter().map(|d| d.rcid).collect::<Vec<_>>(), [2, 2]);
        assert_eq!(parsed.iter().map(|d| d.mid).collect::<Vec<_>>(), [3, 3]);
        assert_eq!(
            parsed.iter().map(|d| d.base_value).collect::<Vec<_>>(),
            [-1.0, -1.0]
        );
    }

    #[test]
    fn test_truncated_numeric_rows_are_rejected() {
        let data = default_payload();
        for length in 0..22 {
            assert!(
                Louds::parse_binary(&data[..length]).is_empty(),
                "length: {length}"
            );
        }
        assert!(Louds::parse_binary(&[255, 255]).is_empty());
        assert!(Louds::parse_binary(&[0, 0]).is_empty());
    }

    #[test]
    fn test_field_count_mismatch_rejects_whole_ruby_group() {
        for text in [
            "",
            "ヨミ",
            "ヨミ\t表記",
            "ヨミ\tA\tB\tC",
            "ヨ\tミ\tA\tB",
            "ヨミ\tA\t\t",
            "\tA\tB",
        ] {
            assert!(
                Louds::parse_binary(&payload(2, text)).is_empty(),
                "text: {text:?}"
            );
        }
    }

    #[test]
    fn test_invalid_utf8_rejects_whole_ruby_group() {
        let invalid_bytes: [&[u8]; 5] = [
            &[255],
            &[0xc0, 0xaf],
            &[0xe3, 0x81],
            &[0xed, 0xa0, 0x80],
            &[0xf4, 0x90, 0x80, 0x80],
        ];
        for bytes in invalid_bytes {
            let mut invalid_word = payload(1, "ヨミ\t");
            invalid_word.extend(bytes);
            assert!(Louds::parse_binary(&invalid_word).is_empty());
            let mut invalid_ruby = payload(1, "");
            invalid_ruby.extend(bytes);
            invalid_ruby.extend("\t表記".as_bytes());
            assert!(Louds::parse_binary(&invalid_ruby).is_empty());
        }
    }

    #[test]
    fn test_valid_utf8_bytes_are_preserved() {
        // Decomposed characters, embedded NUL and a genuine U+FFFD are valid UTF-8.
        let ruby = "カ\u{3099}\u{0000}\u{fffd}";
        let word = "か\u{3099}\u{0000}\u{fffd}";
        let parsed = Louds::parse_binary(&payload(1, &format!("{ruby}\t{word}")));
        let entry = parsed.first().expect("one entry");
        assert_eq!(entry.ruby.as_bytes(), ruby.as_bytes());
        assert_eq!(entry.word.as_bytes(), word.as_bytes());
    }

    #[test]
    fn test_malformed_entry_does_not_discard_other_entries() {
        for invalid in [vec![1, 0], payload(2, "ヨミ\tA\tB\tC")] {
            let mut data = vec![255, 255, 255];
            data.extend(shard(&[invalid, default_payload()]));
            let parsed = Louds::parse_loudstxt3_binary(&data[3..], &[-1, 0, 1, 2, i64::MAX]);
            assert_eq!(words(&parsed), ["表記", "ヨミ"]);
        }
    }

    #[test]
    fn test_invalid_headers_and_offsets_are_rejected() {
        let invalid_files: [&[u8]; 8] = [
            &[],
            &[1],
            &[1, 0],
            &[1, 0, 6, 0, 0],
            &[1, 0, 0, 0, 0, 0],
            &[1, 0, 255, 255, 255, 255],
            &[1, 0, 6, 0, 0, 0],
            &[2, 0, 12, 0, 0, 0, 11, 0, 0, 0, 0, 0, 0],
        ];
        for bytes in invalid_files {
            assert!(Louds::parse_loudstxt3_binary(bytes, &[-1, 0, 1, i64::MAX]).is_empty());
        }
    }
}
