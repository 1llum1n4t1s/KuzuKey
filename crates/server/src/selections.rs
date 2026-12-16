//! 同じ読みで同じ語を確定した回数。設定の回数（`learning.threshold`）に届くまでは、エンジンに覚えさせない。
//! 回数は学習データのフォルダーの `selections.json`（`[[読み, 語, 回数], …]`。新しいものほど後ろ）に残す。

use std::path::{Path, PathBuf};

/// 覚えておく組の数。超えたら、長く確定していないものから捨てる
const CAPACITY: usize = 5000;

pub(crate) const FILENAME: &str = "selections.json";

#[derive(Default)]
pub(crate) struct Selections {
    path: Option<PathBuf>,
    entries: Vec<(String, String, u32)>,
    loaded: bool,
    unsaved: bool,
}

impl Selections {
    pub fn new(directory: Option<&Path>) -> Self {
        Self {
            path: directory.map(|directory| directory.join(FILENAME)),
            ..Self::default()
        }
    }

    /// 確定を 1 回数えて、`threshold` 回に届いたかを返す。1 回で覚える設定では、数えない。
    pub fn reaches(&mut self, reading: &str, word: &str, threshold: u32) -> bool {
        if threshold <= 1 {
            return true;
        }
        self.load();
        let found = self
            .entries
            .iter()
            .rposition(|(r, w, _)| r == reading && w == word);
        let count = found.map_or(0, |index| self.entries.remove(index).2);
        let count = count.saturating_add(1).min(threshold);
        self.entries
            .push((reading.to_string(), word.to_string(), count));
        if self.entries.len() > CAPACITY {
            let excess = self.entries.len() - CAPACITY;
            self.entries.drain(..excess);
        }
        self.unsaved = true;
        count >= threshold
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    /// ファイルは最初に数えるときに読む。読めない・壊れているときは、空から数え直す。
    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(bytes) = self.path.as_ref().and_then(|path| std::fs::read(path).ok()) else {
            return;
        };
        match serde_json::from_slice(&bytes) {
            Ok(entries) => self.entries = entries,
            Err(error) => shared::log_error!("Failed to parse the selection counts: {error}"),
        }
    }

    pub fn save(&mut self) {
        if !std::mem::take(&mut self.unsaved) {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        // 書いている途中で終わっても、前の内容を失わない
        let temporary = path.with_extension("tmp");
        let written = serde_json::to_vec(&self.entries)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, path));
        if let Err(error) = written {
            shared::log_error!("Failed to save the selection counts: {error}");
            // 入力した語を含むので、書きかけを残さない
            let _ = std::fs::remove_file(&temporary);
        }
    }

    /// 語の回数を消す（記憶を消したので、また覚える回数から数え直す）。
    pub fn forget(&mut self, reading: &str, word: &str) {
        self.load();
        let before = self.entries.len();
        self.entries.retain(|(r, w, _)| r != reading || w != word);
        self.unsaved |= self.entries.len() != before;
    }

    /// 数えた回数を消す。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.loaded = true;
        self.unsaved = false;
        if let Some(path) = &self.path {
            for path in [path.clone(), path.with_extension("tmp")] {
                if let Err(error) = std::fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        shared::log_error!("Failed to remove the selection counts: {error}");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_up_to_the_threshold_and_survives_a_restart() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-selections-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();

        let mut selections = Selections::new(Some(&directory));
        assert!(selections.reaches("カミ", "紙", 1));
        assert!(!selections.unsaved());
        assert!(!selections.reaches("カミ", "髪", 3));
        assert!(!selections.reaches("カミ", "紙", 3));
        assert!(!selections.reaches("カミ", "髪", 3));
        selections.save();

        let mut selections = Selections::new(Some(&directory));
        assert!(selections.reaches("カミ", "髪", 3));
        assert!(selections.reaches("カミ", "髪", 3));
        selections.clear();
        assert!(!Selections::new(Some(&directory)).reaches("カミ", "髪", 2));

        std::fs::remove_dir_all(&directory).unwrap();
    }
}
