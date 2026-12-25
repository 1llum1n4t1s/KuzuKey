//! `Tests/SwiftUtilsTests` の移植。入力と期待値は元のまま。
//! 対応表は engine/rust/MAP.md の「テスト対応表」。

use swift_utils::StringUtils;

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
}
