//! `Tests/SwiftUtilsTests` の移植。入力と期待値は元のまま。
//! 対応表は engine/rust/MAP.md の「テスト対応表」。
#![expect(
    clippy::unwrap_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use swift_utils::{Character, CharacterUtils, StringUtils, with_mutable_value};

/// Swift の `"x" as Character`
fn ch(s: &str) -> Character {
    Character::new(s).unwrap()
}

mod character_utils_tests {
    use super::*;

    #[test]
    fn test_is_kogana() {
        assert!(CharacterUtils::is_kogana(&ch("ぁ")));
        assert!(CharacterUtils::is_kogana(&ch("ヵ")));
        assert!(CharacterUtils::is_kogana(&ch("ッ")));
        assert!(CharacterUtils::is_kogana(&ch("ヮ")));
        assert!(CharacterUtils::is_kogana(&ch("ゎ")));

        assert!(!CharacterUtils::is_kogana(&ch("あ")));
        assert!(!CharacterUtils::is_kogana(&ch("カ")));
        assert!(!CharacterUtils::is_kogana(&ch("a")));
        assert!(!CharacterUtils::is_kogana(&ch("!")));
    }

    #[test]
    fn test_is_dakuten() {
        assert!(CharacterUtils::is_dakuten(&ch("が")));
        assert!(CharacterUtils::is_dakuten(&ch("ば")));
        assert!(CharacterUtils::is_dakuten(&ch("ダ")));
        assert!(CharacterUtils::is_dakuten(&ch("ヴ")));
        assert!(CharacterUtils::is_dakuten(&ch("ゔ")));

        assert!(!CharacterUtils::is_dakuten(&ch("ぱ")));
        assert!(!CharacterUtils::is_dakuten(&ch("あ")));
        assert!(!CharacterUtils::is_dakuten(&ch("a")));
        assert!(!CharacterUtils::is_dakuten(&ch("!")));
        assert!(!CharacterUtils::is_dakuten(&ch("ん")));
    }

    #[test]
    fn test_is_handakuten() {
        assert!(CharacterUtils::is_handakuten(&ch("ぱ")));
        assert!(CharacterUtils::is_handakuten(&ch("パ")));
        assert!(CharacterUtils::is_handakuten(&ch("プ")));
        assert!(CharacterUtils::is_handakuten(&ch("ぽ")));
        assert!(CharacterUtils::is_handakuten(&ch("ペ")));

        assert!(!CharacterUtils::is_handakuten(&ch("ば")));
        assert!(!CharacterUtils::is_handakuten(&ch("が")));
        assert!(!CharacterUtils::is_handakuten(&ch("a")));
        assert!(!CharacterUtils::is_handakuten(&ch("!")));
        assert!(!CharacterUtils::is_handakuten(&ch("ん")));
    }

    #[test]
    fn test_kogaki() {
        assert_eq!(CharacterUtils::kogaki(&ch("あ")), ch("ぁ"));
        assert_eq!(CharacterUtils::kogaki(&ch("カ")), ch("ヵ"));
        assert_eq!(CharacterUtils::kogaki(&ch("ワ")), ch("ヮ"));

        // そのままの場合もある
        assert_eq!(CharacterUtils::kogaki(&ch("ん")), ch("ん"));
        assert_eq!(CharacterUtils::kogaki(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::kogaki(&ch("A")), ch("A"));
    }

    #[test]
    fn test_ogaki() {
        assert_eq!(CharacterUtils::ogaki(&ch("ぁ")), ch("あ"));
        assert_eq!(CharacterUtils::ogaki(&ch("ヵ")), ch("カ"));
        assert_eq!(CharacterUtils::ogaki(&ch("ヮ")), ch("ワ"));

        // そのままの場合もある
        assert_eq!(CharacterUtils::ogaki(&ch("ん")), ch("ん"));
        assert_eq!(CharacterUtils::ogaki(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::ogaki(&ch("A")), ch("A"));
    }

    #[test]
    fn test_dakuten() {
        assert_eq!(CharacterUtils::dakuten(&ch("か")), ch("が"));
        assert_eq!(CharacterUtils::dakuten(&ch("う")), ch("ゔ"));
        assert_eq!(CharacterUtils::dakuten(&ch("ホ")), ch("ボ"));
        // 「へ」はひらがな、カタカナの判別が難しいので、厳密にやる
        assert_eq!(
            CharacterUtils::dakuten(&ch("へ").to_hiragana()),
            ch("べ").to_hiragana()
        );
        assert_eq!(
            CharacterUtils::dakuten(&ch("へ").to_katakana()),
            ch("べ").to_katakana()
        );

        // そのままの場合もある
        assert_eq!(CharacterUtils::dakuten(&ch("パ")), ch("パ"));
        assert_eq!(CharacterUtils::dakuten(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::dakuten(&ch("A")), ch("A"));
    }

    #[test]
    fn test_mudakuten() {
        assert_eq!(CharacterUtils::mudakuten(&ch("が")), ch("か"));
        assert_eq!(CharacterUtils::mudakuten(&ch("ゔ")), ch("う"));
        assert_eq!(CharacterUtils::mudakuten(&ch("ボ")), ch("ホ"));
        // 「へ」はひらがな、カタカナの判別が難しいので、厳密にやる
        assert_eq!(
            CharacterUtils::mudakuten(&ch("べ").to_hiragana()),
            ch("へ").to_hiragana()
        );
        assert_eq!(
            CharacterUtils::mudakuten(&ch("べ").to_katakana()),
            ch("へ").to_katakana()
        );

        // そのままの場合もある
        assert_eq!(CharacterUtils::mudakuten(&ch("パ")), ch("パ"));
        assert_eq!(CharacterUtils::mudakuten(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::mudakuten(&ch("A")), ch("A"));
    }

    #[test]
    fn test_handakuten() {
        assert_eq!(CharacterUtils::handakuten(&ch("は")), ch("ぱ"));
        assert_eq!(CharacterUtils::handakuten(&ch("ホ")), ch("ポ"));
        // 「へ」はひらがな、カタカナの判別が難しいので、厳密にやる
        assert_eq!(
            CharacterUtils::handakuten(&ch("へ").to_hiragana()),
            ch("ぺ").to_hiragana()
        );
        assert_eq!(
            CharacterUtils::handakuten(&ch("へ").to_katakana()),
            ch("ぺ").to_katakana()
        );

        // そのままの場合もある
        assert_eq!(CharacterUtils::handakuten(&ch("バ")), ch("バ"));
        assert_eq!(CharacterUtils::handakuten(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::handakuten(&ch("A")), ch("A"));
    }

    #[test]
    fn test_muhandakuten() {
        assert_eq!(CharacterUtils::muhandakuten(&ch("ぱ")), ch("は"));
        assert_eq!(CharacterUtils::muhandakuten(&ch("ポ")), ch("ホ"));
        // 「へ」はひらがな、カタカナの判別が難しいので、厳密にやる
        assert_eq!(
            CharacterUtils::muhandakuten(&ch("ぺ").to_hiragana()),
            ch("へ").to_hiragana()
        );
        assert_eq!(
            CharacterUtils::muhandakuten(&ch("ぺ").to_katakana()),
            ch("へ").to_katakana()
        );

        // そのままの場合もある
        assert_eq!(CharacterUtils::muhandakuten(&ch("バ")), ch("バ"));
        assert_eq!(CharacterUtils::muhandakuten(&ch("漢")), ch("漢"));
        assert_eq!(CharacterUtils::muhandakuten(&ch("A")), ch("A"));
    }

    #[test]
    fn test_to_hiragana() {
        assert_eq!(ch("ハ").to_hiragana(), ch("は"));
        assert_eq!(ch("ヴ").to_hiragana(), ch("ゔ"));
        assert_eq!(ch("ン").to_hiragana(), ch("ん"));
        assert_eq!(ch("ァ").to_hiragana(), ch("ぁ"));

        // そのままの場合もある
        assert_eq!(ch("漢").to_hiragana(), ch("漢"));
        assert_eq!(ch("あ").to_hiragana(), ch("あ"));
        assert_eq!(ch("A").to_hiragana(), ch("A"));
    }

    #[test]
    fn test_to_katakana() {
        assert_eq!(ch("は").to_katakana(), ch("ハ"));
        assert_eq!(ch("ゔ").to_katakana(), ch("ヴ"));
        assert_eq!(ch("ん").to_katakana(), ch("ン"));
        assert_eq!(ch("ぁ").to_katakana(), ch("ァ"));

        // そのままの場合もある
        assert_eq!(ch("漢").to_katakana(), ch("漢"));
        assert_eq!(ch("ア").to_katakana(), ch("ア"));
        assert_eq!(ch("A").to_katakana(), ch("A"));
        assert_eq!(ch("😇").to_katakana(), ch("😇"));
    }

    #[test]
    fn test_request_change() {
        let rc = |s: &str| CharacterUtils::request_change(&ch(s));
        assert_eq!(rc("あ"), "ぁ");
        assert_eq!(rc("ぁ"), "あ");
        assert_eq!(rc("か"), "が");
        assert_eq!(rc("が"), "か");
        assert_eq!(rc("つ"), "っ");
        assert_eq!(rc("っ"), "づ");
        assert_eq!(rc("づ"), "つ");
        assert_eq!(rc("は"), "ば");
        assert_eq!(rc("ば"), "ぱ");
        assert_eq!(rc("ぱ"), "は");

        assert_eq!(rc("a"), "A");
        assert_eq!(rc("A"), "a");

        assert_eq!(rc("Π"), "π");
        assert_eq!(rc("π"), "Π");

        // そのままの場合もある
        assert_eq!(rc("バ"), "バ");
        assert_eq!(rc("漢"), "漢");
        assert_eq!(rc("。"), "。");
    }
}

mod string_extension_tests {
    use super::*;

    #[test]
    fn test_to_katakana() {
        assert_eq!(
            "かゔぁあーんじょ123+++リスク".to_katakana(),
            "カヴァアーンジョ123+++リスク"
        );
        assert_eq!("".to_katakana(), "");
        assert_eq!("コレハロン".to_katakana(), "コレハロン");
    }

    #[test]
    fn test_to_hiragana() {
        assert_eq!(
            "カヴァアーンじょ123+++リスク".to_hiragana(),
            "かゔぁあーんじょ123+++りすく"
        );
        assert_eq!("".to_hiragana(), "");
        assert_eq!("これはろん".to_hiragana(), "これはろん");
    }
}

mod string_tests {
    use super::*;

    #[test]
    fn test_english_dictionary_words_and_prefixes() {
        for word in [
            "GitHub",
            "gpt4",
            "GPT-4",
            "Wi-Fi",
            "3M",
            "A-1-B",
            "a1b2",
            "don't",
            "don’t",
            "I'm",
            "O'Reilly",
            "dogs'",
            "dogs’",
            "AT&T",
            "R&D",
            "U.S.",
            "Node.js",
            "v1.2",
            "New York",
            "new york",
            "GPT 4",
            "U.S. Army",
            "dogs' food",
            "AT&T Inc.",
            "3M Company",
            "Area 51",
            "Yahoo!",
            "Who?",
            "Hello, World",
            "Key:Value",
            "Steins;Gate",
            "key=value",
            "Hello,",
            "Note:",
            "End;",
            "Key=",
            "Ready! Go",
            "Why? Not",
            "Data; Next",
            "Key= Value",
            "-GPT",
            "GPT-",
            "GPT--4",
            "'word",
            "’word",
            "&word",
            ".word",
            "word&",
            "word..x",
            "word&&x",
            "word''x",
            "word’’x",
            "word.-x",
            "word.&x",
            "word’&x",
            " New York",
            "New York ",
            "New  York",
            "New- York",
            "New &York",
            "New .York",
            "!Word",
            "Word!!",
            "Word!?",
            "Word::Value",
            "Word==Value",
            "Word,  Next",
            ".NET",
            "=LOVE",
            "Yahoo!!",
            "!?Word",
            " Word ",
            "  Word  ",
            "& Word",
            "R & D",
        ] {
            assert!(word.is_english_dictionary_word(), "{word}");
            assert!(word.is_english_dictionary_prefix(), "{word}");
        }
        for word in [
            "",
            "123",
            "123-456",
            "3.14",
            "café",
            "ＧＰＴ",
            "GPT−4",
            "GPT_4",
            "日本",
            "GPT-4\n",
            "&",
            "'",
            "’",
            ".",
            "...",
            "New\tYork",
            "New\nYork",
            "New\u{00a0}York",
            "New　York",
            "123 456",
            " ",
            "!",
            "?",
            ",",
            ":",
            ";",
            "=",
            "123!",
            "Word！",
            "Word？",
            "Word，",
            "Word：",
            "Word；",
            "Word＝",
            "Word;\tNext",
        ] {
            assert!(!word.is_english_dictionary_word(), "{word}");
        }
        for prefix in [
            "3", "123-", "gpt-", "don'", "AT&", "new ", "=", ".", "!", " ", "  ", "!?", "Word==",
        ] {
            assert!(prefix.is_english_dictionary_prefix(), "{prefix}");
        }
        for prefix in ["", "café", "Word_", "New\tYork", "New\nYork", "New　York"] {
            assert!(!prefix.is_english_dictionary_prefix(), "{prefix}");
        }
    }

    #[test]
    fn test_is_kana() {
        assert!("あ".is_kana());
        assert!("ぁ".is_kana());
        assert!("ン".is_kana());
        assert!("ァ".is_kana());
        assert!("が".is_kana());
        assert!("ゔ".is_kana());

        assert!(!"k".is_kana());
        assert!(!"@".is_kana());
        assert!(!"ｶ".is_kana()); // 半角カタカナはカナ扱いしない
    }

    #[test]
    fn test_only_roman_alphabet_or_number() {
        assert!("and13".only_roman_alphabet_or_number());
        assert!("vmaoNFIU".only_roman_alphabet_or_number());
        assert!("1332".only_roman_alphabet_or_number());

        // 文字がない場合はfalse
        assert!(!"".only_roman_alphabet_or_number());
        assert!(!"and 13".only_roman_alphabet_or_number());
        assert!(!"can't".only_roman_alphabet_or_number());
        assert!(!"Mt.".only_roman_alphabet_or_number());
    }

    #[test]
    fn test_only_roman_alphabet() {
        assert!("vmaoNFIU".only_roman_alphabet());
        assert!("NAO".only_roman_alphabet());

        // 文字がない場合はfalse
        assert!(!"".only_roman_alphabet());
        assert!(!"and 13".only_roman_alphabet());
        assert!(!"can't".only_roman_alphabet());
        assert!(!"Mt.".only_roman_alphabet());
        assert!(!"and13".only_roman_alphabet());
        assert!(!"vmaoNFIU83942".only_roman_alphabet());
    }

    #[test]
    fn test_contains_roman_alphabet() {
        assert!("vmaoNFIU".contains_roman_alphabet());
        assert!("変数x".contains_roman_alphabet());
        assert!("and 13".contains_roman_alphabet());
        assert!("can't".contains_roman_alphabet());
        assert!("Mt.".contains_roman_alphabet());
        assert!("(^v^)".contains_roman_alphabet());

        // 文字がない場合はfalse
        assert!(!"".contains_roman_alphabet());
        assert!(!"!?!?".contains_roman_alphabet());
        assert!(!"(^_^)".contains_roman_alphabet());
        assert!(!"問題ア".contains_roman_alphabet());
    }

    #[test]
    fn test_is_english_sentence() {
        assert!("Is this an English sentence?".is_english_sentence());
        assert!(
            "English sentences can include symbols like '!?/\\=-+^`{}()[].".is_english_sentence()
        );

        // 文字がない場合はfalse
        assert!(!"".is_english_sentence());
        assert!(!"The word '変数' is not an English word.".is_english_sentence());
        assert!(!"これは完全に日本語の文章です".is_english_sentence());
    }

    #[test]
    fn test_to_katakana() {
        assert_eq!("あいうえお".to_katakana(), "アイウエオ");
        assert_eq!(
            "これは日本語の文章です".to_katakana(),
            "コレハ日本語ノ文章デス"
        );
        assert_eq!("えモじ😇".to_katakana(), "エモジ😇");
    }

    #[test]
    fn test_to_hiragana() {
        assert_eq!("アイウエオ".to_hiragana(), "あいうえお");
        assert_eq!("僕はロボットです".to_hiragana(), "僕はろぼっとです");
        assert_eq!("えモじ😇".to_hiragana(), "えもじ😇");
    }

    /// 元のテストは本体が空（何も検証しない）。
    #[test]
    fn test_performance_example() {}
}

mod with_mutable_value_tests {
    use super::*;

    #[test]
    fn test_with_mutable_value() {
        let mut array = [0, 1, 2, 3];
        with_mutable_value(&mut array[1], |value| {
            *value = *value * *value + *value / *value;
        });
        assert_eq!(array, [0, 2, 2, 3]);
    }
}
