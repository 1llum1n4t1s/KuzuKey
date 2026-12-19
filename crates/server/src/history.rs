//! 入力の履歴。1 回の入力で確定した (読み, 表記) を `history.json`（`[[読み, 表記, 回数], …]`。
//! 新しいものほど後ろ）に残し、入力中の予測に出す。

use std::path::PathBuf;

use kana_kanji_converter::input_management::{InputStyleManager, InputTableID};
use swift_utils::string_utils::StringUtils;

/// 覚えておく件数。超えたら古いものから捨てる
const CAPACITY: usize = 1000;

/// 覚える読みの字数の下限と上限
const SHORTEST: usize = 2;
const LONGEST: usize = 64;

/// 並べ替えで、回数の対数を 1 だけ下げる新しい件数
const RECENCY: f64 = 50.0;

/// 確定の途中にある、1 回の入力。部分確定を足していき、全体の確定で 1 件にする。
#[derive(Default)]
pub(crate) struct Pending {
    reading: String,
    text: String,
    /// 候補に無い文字列を含むので、覚えない
    invalid: bool,
}

impl Pending {
    pub fn push(&mut self, reading: &str, text: &str) {
        // 打ちかけの「n」は「ん」として確定する
        match reading.strip_suffix('n') {
            Some(head) => {
                self.reading.push_str(head);
                self.reading.push('ん');
            }
            None => self.reading.push_str(reading),
        }
        self.text.push_str(text);
    }

    pub fn invalidate(&mut self) {
        self.invalid = true;
    }

    /// 覚える (読み, 表記) を返して、空にする。覚えない入力なら None。
    pub fn take(&mut self) -> Option<(String, String)> {
        let unit = std::mem::take(self);
        let length = unit.reading.chars().count();
        let skipped = unit.invalid
            || unit.text.is_empty()
            || !(SHORTEST..=LONGEST).contains(&length)
            || unit
                .reading
                .chars()
                .any(|c| c.is_ascii_alphabetic() || matches!(c, 'Ａ'..='Ｚ' | 'ａ'..='ｚ'));
        (!skipped).then_some((unit.reading, unit.text))
    }
}

#[derive(Default)]
pub(crate) struct History {
    path: Option<PathBuf>,
    entries: Vec<(String, String, u32)>,
    loaded: bool,
    unsaved: bool,
    /// 読めない状態が続いている（ログは続きにつき 1 回）
    unreadable: bool,
    /// 読めない間に忘れた (読み, 表記)。読みが None なら、その表記の全部。読めたときに戻さない
    forgotten: Vec<(Option<String>, String)>,
}

impl History {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    /// 確定した入力を覚える。同じものは回数を足して、いちばん新しくする。
    pub fn record(&mut self, reading: String, text: String) {
        self.load();
        let found = self
            .entries
            .iter()
            .position(|(r, t, _)| *r == reading && *t == text);
        let count = found.map_or(0, |index| self.entries.remove(index).2);
        self.entries.push((reading, text, count.saturating_add(1)));
        if self.entries.len() > CAPACITY {
            let excess = self.entries.len() - CAPACITY;
            self.entries.drain(..excess);
        }
        self.unsaved = true;
    }

    /// 打った読み `typed` で始まり、`threshold` 回以上確定した (読み, 表記) を `limit` 件まで返す。
    /// 末尾の打ちかけのローマ字は、続きうるかなに広げて照合する。
    pub fn matches(&mut self, typed: &str, threshold: u32, limit: usize) -> Vec<(String, String)> {
        let kana = typed.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        if kana.is_empty() {
            return Vec::new();
        }
        let roman = typed.strip_prefix(kana).unwrap_or_default();
        let nexts: Vec<String> = if roman.is_empty() {
            vec![String::new()]
        } else {
            InputStyleManager::shared()
                .table(&InputTableID::DefaultRomanToKana)
                .possible_nexts(roman)
                .unwrap_or_default()
                .iter()
                .map(|next| next.to_hiragana())
                .collect()
        };
        self.load();
        let mut found: Vec<(f64, &str, &str)> = self
            .entries
            .iter()
            .rev()
            .enumerate()
            .filter(|(_, (reading, _, count))| {
                *count >= threshold
                    && reading
                        .strip_prefix(kana)
                        .is_some_and(|rest| nexts.iter().any(|next| rest.starts_with(next)))
            })
            .map(|(newer, (reading, text, count))| {
                let score = f64::from(*count).ln_1p() - newer as f64 / RECENCY;
                (score, reading.as_str(), text.as_str())
            })
            .collect();
        // 安定な並べ替えなので、同じ点は新しい順のまま
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found
            .into_iter()
            .take(limit)
            .map(|(_, reading, text)| (reading.to_string(), text.to_string()))
            .collect()
    }

    /// 1 件を消す。無ければ false。
    pub fn remove(&mut self, reading: &str, text: &str) -> bool {
        self.forget(Some(reading), text)
    }

    /// 表記が `text` の件を、読みによらず消す。無ければ false。
    pub fn remove_text(&mut self, text: &str) -> bool {
        self.forget(None, text)
    }

    fn forget(&mut self, reading: Option<&str>, text: &str) -> bool {
        self.load();
        if !self.loaded {
            self.forgotten
                .push((reading.map(str::to_string), text.to_string()));
        }
        let before = self.entries.len();
        self.entries
            .retain(|(r, t, _)| reading.is_some_and(|reading| r != reading) || t != text);
        let removed = self.entries.len() != before;
        self.unsaved |= removed;
        removed
    }

    /// ファイルは最初に使うときに読む。壊れているときは、空から覚え直す。
    /// 読めないときは未読込のままにして、次に使うときに読み直す（その間は保存しない）。
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        if let Some(path) = &self.path {
            match std::fs::read(path) {
                Ok(bytes) => match serde_json::from_slice::<Vec<(String, String, u32)>>(&bytes) {
                    Ok(mut entries) => {
                        // 読めなかった間に忘れたものは戻さない
                        let before = entries.len();
                        entries.retain(|(r, t, _)| {
                            !self.forgotten.iter().any(|(reading, text)| {
                                t == text && reading.as_ref().is_none_or(|reading| r == reading)
                            })
                        });
                        self.unsaved |= entries.len() != before;
                        // 読めなかった間に覚えたものは、後ろに残す。ファイルにもある件は、回数を足す
                        for (reading, text, count) in &mut self.entries {
                            let earlier = entries
                                .iter()
                                .find(|(r, t, _)| r == reading && t == text)
                                .map_or(0, |(_, _, count)| *count);
                            *count = count.saturating_add(earlier);
                        }
                        entries.retain(|(r, t, _)| {
                            !self.entries.iter().any(|(r2, t2, _)| r == r2 && t == t2)
                        });
                        entries.append(&mut self.entries);
                        self.entries = entries;
                    }
                    // 本文は入力した文字を含むので、ログには出さない
                    Err(_) => shared::log_error!("Failed to parse the input history"),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    if !std::mem::replace(&mut self.unreadable, true) {
                        shared::log_error!("Failed to read the input history: {error}");
                    }
                    return;
                }
            }
        }
        self.loaded = true;
        self.unreadable = false;
        self.forgotten.clear();
    }

    pub fn save(&mut self) {
        // 読めていないファイルを、少ない件数で上書きしない
        if !self.loaded || !std::mem::take(&mut self.unsaved) {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        // 書いている途中で終わっても、前の内容を失わない
        let temporary = path.with_extension("tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| serde_json::to_vec(&self.entries).map_err(std::io::Error::from))
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, path));
        if let Err(error) = written {
            shared::log_error!("Failed to save the input history: {error}");
            // 入力した文を含むので、書きかけを残さない
            let _ = std::fs::remove_file(&temporary);
            // 次の予約で書き直す
            self.unsaved = true;
        }
    }

    /// 全部消す。ファイルを消せなければ、最初の失敗を返す（残りも消す）。
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.entries.clear();
        self.loaded = true;
        self.unsaved = false;
        self.unreadable = false;
        self.forgotten.clear();
        let mut cleared = Ok(());
        if let Some(path) = &self.path {
            for path in [path.clone(), path.with_extension("tmp")] {
                if let Err(error) = std::fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        cleared = cleared.and(Err(error));
                    }
                }
            }
        }
        cleared
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use super::*;

    fn file(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "kuzukey-history-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        directory.join("history.json")
    }

    fn remove(path: &std::path::Path) {
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn texts(history: &mut History, typed: &str, threshold: u32) -> Vec<String> {
        history
            .matches(typed, threshold, 3)
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    #[test]
    fn keeps_only_inputs_worth_predicting() {
        let take = |pieces: &[(&str, &str)], invalid: bool| {
            let mut unit = Pending::default();
            for (reading, text) in pieces {
                unit.push(reading, text);
            }
            if invalid {
                unit.invalidate();
            }
            unit.take()
        };
        assert_eq!(
            take(&[("げん", "原"), ("いn", "因")], false),
            Some(("げんいん".to_string(), "原因".to_string()))
        );
        assert_eq!(take(&[("げんいん", "原因")], true), None);
        assert_eq!(take(&[("め", "目")], false), None);
        assert_eq!(take(&[("うぃんどうz", "窓")], false), None);
        assert!(take(&[(&"あ".repeat(64), "あ")], false).is_some());
        assert_eq!(take(&[(&"あ".repeat(65), "あ")], false), None);
    }

    #[test]
    fn matches_the_typed_reading_and_ranks_by_count_and_recency() {
        let mut history = History::default();
        for _ in 0..3 {
            history.record("げんいん".to_string(), "原因".to_string());
        }
        history.record("げんざい".to_string(), "現在".to_string());
        history.record("げーむ".to_string(), "ゲーム".to_string());

        assert_eq!(texts(&mut history, "げ", 1), ["原因", "ゲーム", "現在"]);
        assert_eq!(texts(&mut history, "げんz", 1), ["現在"]);
        assert_eq!(texts(&mut history, "げ", 2), ["原因"]);
        assert!(texts(&mut history, "んい", 1).is_empty());
        assert!(texts(&mut history, "g", 1).is_empty());
        assert!(history.remove("げんいん", "原因"));
        assert!(!history.remove("げんいん", "原因"));
        assert_eq!(texts(&mut history, "げ", 1), ["ゲーム", "現在"]);
    }

    #[test]
    fn survives_a_restart_and_drops_the_oldest_over_the_capacity() {
        let path = file("restart");
        let mut history = History::new(Some(path.clone()));
        for number in 0..=CAPACITY {
            history.record(format!("よみ{number}"), format!("語{number}"));
        }
        history.save();

        let mut history = History::new(Some(path.clone()));
        assert!(texts(&mut history, "よみ0", 1).is_empty());
        assert_eq!(texts(&mut history, "よみ1000", 1), ["語1000"]);
        assert_eq!(history.entries.len(), CAPACITY);
        history.clear().unwrap();
        history.clear().unwrap();
        assert!(!path.exists());
        remove(&path);
    }

    #[test]
    fn does_not_overwrite_a_file_it_cannot_read() {
        let path = file("unreadable");
        let mut history = History::new(Some(path.clone()));
        history.record("げんいん".to_string(), "原因".to_string());
        history.save();

        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut history = History::new(Some(path.clone()));
        history.record("げんざい".to_string(), "現在".to_string());
        history.save();
        drop(locked);
        history.save();

        let mut reread = History::new(Some(path.clone()));
        assert_eq!(texts(&mut reread, "げ", 1), ["原因"]);
        // 読めるようになったら、両方を残して保存する
        history.matches("げ", 1, 3);
        history.save();
        let mut reread = History::new(Some(path.clone()));
        assert_eq!(texts(&mut reread, "げ", 1), ["現在", "原因"]);
        remove(&path);
    }

    #[test]
    fn adds_the_counts_of_an_item_recorded_while_the_file_was_unreadable() {
        let path = file("counts");
        let mut history = History::new(Some(path.clone()));
        for _ in 0..2 {
            history.record("げんいん".to_string(), "原因".to_string());
        }
        history.record("げんざい".to_string(), "現在".to_string());
        history.save();

        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut history = History::new(Some(path.clone()));
        history.record("げんいん".to_string(), "原因".to_string());
        drop(locked);

        // 回数は 2 + 1 回で、いちばん新しい位置に置く
        assert_eq!(texts(&mut history, "げ", 3), ["原因"]);
        assert_eq!(
            history.entries.last(),
            Some(&("げんいん".to_string(), "原因".to_string(), 3))
        );
        assert_eq!(history.entries.len(), 2);
        history.save();
        let mut reread = History::new(Some(path.clone()));
        assert_eq!(texts(&mut reread, "げ", 3), ["原因"]);
        remove(&path);
    }

    #[test]
    fn keeps_forgotten_items_out_of_a_file_read_later() {
        let path = file("forgotten");
        let mut history = History::new(Some(path.clone()));
        history.record("げんいん".to_string(), "原因".to_string());
        history.record("げんざい".to_string(), "現在".to_string());
        history.record("げーむ".to_string(), "ゲーム".to_string());
        history.save();

        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut history = History::new(Some(path.clone()));
        history.record("げんいん".to_string(), "原因".to_string());
        assert!(history.remove("げんいん", "原因"));
        assert!(!history.remove_text("現在"));
        drop(locked);

        assert_eq!(texts(&mut history, "げ", 1), ["ゲーム"]);
        history.save();
        let mut reread = History::new(Some(path.clone()));
        assert_eq!(texts(&mut reread, "げ", 1), ["ゲーム"]);
        remove(&path);
    }

    #[test]
    fn starts_over_from_a_broken_file() {
        let path = file("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "[[").unwrap();

        let mut history = History::new(Some(path.clone()));
        assert!(texts(&mut history, "げ", 1).is_empty());
        history.record("げんいん".to_string(), "原因".to_string());
        history.save();
        assert_eq!(
            texts(&mut History::new(Some(path.clone())), "げ", 1),
            ["原因"]
        );
        remove(&path);
    }
}
