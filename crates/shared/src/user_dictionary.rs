//! ユーザー辞書（`%APPDATA%\KuzuKey\user_dictionary.json`）。
//!
//! 設定アプリが書き、server が読む。server は読むだけで、壊れていたら今の辞書を保つ。

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const FILENAME: &str = "user_dictionary.json";

/// 品詞。`short-reading` は、読みを入力したときに語句へ置き換える短縮よみ。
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

pub const MAX_ENTRIES: usize = 5000;
const MAX_READING: usize = 60;
const MAX_WORD: usize = 100;
const MAX_COMMENT: usize = 100;

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct UserWord {
    /// 読み。ひらがな（と長音・中黒）。
    pub reading: String,
    /// 語句。
    pub word: String,
    /// `PARTS_OF_SPEECH` のどれか。
    pub pos: String,
    pub comment: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct UserDictionary {
    pub entries: Vec<UserWord>,
}

/// カタカナをひらがなにする。
fn to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn is_reading_char(c: char) -> bool {
    // 中黒は、ローマ字入力の「/」で打つ
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30FB}' | '\u{30FC}')
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

impl UserWord {
    /// 整えて返す。使えない語（読みがひらがな・長音・中黒以外、空、長すぎる、制御文字）は `Err` に理由を返す。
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
    /// 使えない語を除き、同じ（読み, 語句, 品詞）の重複を 1 つにして、上限までにする。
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

    /// ファイルの中身から読む。壊れていれば `None`。
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        serde_json::from_slice::<UserDictionary>(bytes)
            .ok()
            .map(UserDictionary::sanitized)
    }
}

pub fn path() -> Option<PathBuf> {
    crate::data_dir().map(|directory| directory.join(FILENAME))
}

/// 設定アプリ用。ファイルが無ければ空の辞書。壊れていれば `Err`。
pub fn read() -> Result<UserDictionary, String> {
    let path = path().ok_or("APPDATA が見つかりません")?;
    match std::fs::read(&path) {
        Ok(bytes) => UserDictionary::parse(&bytes)
            .ok_or_else(|| "ユーザー辞書のファイルを読めませんでした".to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(UserDictionary::default()),
        Err(error) => Err(format!("ユーザー辞書を読めませんでした: {error}")),
    }
}

/// 設定アプリ用。一時ファイルに書いてから置き換え、server が途中の内容を読まないようにする。
pub fn write(dictionary: &UserDictionary) -> Result<(), String> {
    let path = path().ok_or("APPDATA が見つかりません")?;
    let directory = path.parent().ok_or("保存先が見つかりません")?;
    std::fs::create_dir_all(directory).map_err(|e| format!("保存先を作れませんでした: {e}"))?;
    let json = serde_json::to_string_pretty(dictionary).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, json).map_err(|e| format!("保存できませんでした: {e}"))?;
    std::fs::rename(&temporary, &path).map_err(|e| format!("保存できませんでした: {e}"))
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
        assert_eq!(dictionary.entries.len(), 2);
    }
}
