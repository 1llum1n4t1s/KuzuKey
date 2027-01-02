use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const FILENAME: &str = "user_dictionary.json";

pub const PARTS_OF_SPEECH: [&str; 8] = [
    "noun",
    "proper-noun",
    "person",
    "surname",
    "given-name",
    "place",
    "organization",
    "short-reading",
];

pub const MAX_ENTRIES: usize = 100_000;
const MAX_READING: usize = 60;
const MAX_WORD: usize = 100;
const MAX_COMMENT: usize = 100;

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct UserWord {
    pub reading: String,
    pub word: String,
    pub pos: String,
    pub comment: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct UserDictionary {
    pub entries: Vec<UserWord>,
}

fn to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn is_reading_char(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30FB}' | '\u{30FC}')
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

impl UserWord {
    pub fn sanitized(&self) -> Result<UserWord, &'static str> {
        let reading = to_hiragana(self.reading.trim());
        let word = self.word.trim().to_string();
        let comment = self.comment.trim().to_string();
        if reading.is_empty() {
            return Err("読みを入力してください");
        }
        if word.is_empty() {
            return Err("語句を入力してください");
        }
        if !reading.chars().all(is_reading_char) {
            return Err("読みに使えるのは、ひらがな、長音（ー）、中黒（・）だけです");
        }
        if reading.chars().count() > MAX_READING {
            return Err("読みが長すぎます");
        }
        if word.chars().count() > MAX_WORD || has_control(&word) {
            return Err("語句が長すぎるか、使えない文字を含みます");
        }
        if comment.chars().count() > MAX_COMMENT || has_control(&comment) {
            return Err("コメントが長すぎるか、使えない文字を含みます");
        }
        let pos = if PARTS_OF_SPEECH.contains(&self.pos.as_str()) {
            self.pos.clone()
        } else {
            "noun".to_string()
        };
        Ok(UserWord {
            reading,
            word,
            pos,
            comment,
        })
    }
}

impl UserDictionary {
    pub fn sanitized(self) -> Self {
        let mut entries: Vec<UserWord> = Vec::new();
        let mut seen = HashSet::new();
        for word in self.entries {
            let Ok(word) = word.sanitized() else { continue };
            if !seen.insert((word.reading.clone(), word.word.clone(), word.pos.clone())) {
                continue;
            }
            entries.push(word);
            if entries.len() >= MAX_ENTRIES {
                break;
            }
        }
        UserDictionary { entries }
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<UserDictionary>(crate::strip_bom(bytes))
            .ok()
            .map(UserDictionary::sanitized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(reading: &str, word: &str, pos: &str) -> UserWord {
        UserWord {
            reading: reading.into(),
            word: word.into(),
            pos: pos.into(),
            comment: String::new(),
        }
    }

    #[test]
    fn katakana_readings_become_hiragana_and_other_scripts_are_rejected() {
        let ok = word("リオン", "リオン", "person").sanitized().unwrap();
        assert_eq!(ok.reading, "りおん");
        let dotted = word("エフ・えふ", "x", "noun").sanitized().unwrap();
        assert_eq!(dotted.reading, "えふ・えふ");
        assert!(word("えふ/えふ", "x", "noun").sanitized().is_err());
        assert!(word("rion", "x", "noun").sanitized().is_err());
        assert!(word("りお ん", "x", "noun").sanitized().is_err());
        assert!(word("", "x", "noun").sanitized().is_err());
        assert!(word("あ", " ", "noun").sanitized().is_err());
        assert!(word("あ", "a\nb", "noun").sanitized().is_err());
    }

    #[test]
    fn unknown_part_of_speech_becomes_noun() {
        assert_eq!(word("あ", "亜", "verb").sanitized().unwrap().pos, "noun");
        assert_eq!(
            word("ー", "x", "short-reading").sanitized().unwrap().pos,
            "short-reading"
        );
    }

    #[test]
    fn dictionary_drops_bad_and_duplicate_entries() {
        let dictionary = UserDictionary {
            entries: vec![
                word("らいと", "雷斗", "noun"),
                word("らいと", "雷斗", "noun"),
                word("らいと", "雷斗", "person"),
                word("bad", "x", "noun"),
            ],
        }
        .sanitized();
        assert_eq!(
            dictionary.entries,
            [
                word("らいと", "雷斗", "noun"),
                word("らいと", "雷斗", "person")
            ]
        );
    }
}
