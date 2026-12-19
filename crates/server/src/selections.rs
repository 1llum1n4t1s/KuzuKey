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
    /// 読めない間に忘れた (読み, 語)。読めたときに、ファイルの回数を戻さない
    forgotten: Vec<(String, String)>,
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

    /// ファイルは最初に数えるときに読む。壊れているときは、空から数え直す。
    /// 読めないときは未読込のままにして、次に数えるときに読み直す（その間は保存しない）。
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        if let Some(path) = &self.path {
            match std::fs::read(path) {
                Ok(bytes) => match serde_json::from_slice::<Vec<(String, String, u32)>>(&bytes) {
                    Ok(mut entries) => {
                        // 読めなかった間に忘れた語の回数は、戻さない
                        let before = entries.len();
                        entries.retain(|(r, w, _)| {
                            !self
                                .forgotten
                                .iter()
                                .any(|(reading, word)| r == reading && w == word)
                        });
                        self.unsaved |= entries.len() != before;
                        self.entries = entries;
                    }
                    Err(error) => {
                        shared::log_error!("Failed to parse the selection counts: {error}")
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    shared::log_error!("Failed to read the selection counts: {error}");
                    return;
                }
            }
        }
        self.loaded = true;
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
        let written = serde_json::to_vec(&self.entries)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, path));
        if let Err(error) = written {
            shared::log_error!("Failed to save the selection counts: {error}");
            // 入力した語を含むので、書きかけを残さない
            let _ = std::fs::remove_file(&temporary);
            // 次の予約で書き直す
            self.unsaved = true;
        }
    }

    /// 語の回数を消す（記憶を消したので、また覚える回数から数え直す）。
    pub fn forget(&mut self, reading: &str, word: &str) {
        self.load();
        if !self.loaded {
            self.forgotten.push((reading.to_string(), word.to_string()));
        }
        let before = self.entries.len();
        self.entries.retain(|(r, w, _)| r != reading || w != word);
        self.unsaved |= self.entries.len() != before;
    }

    /// 数えた回数を消す。ファイルを消せなければ、最初の失敗を返す（残りも消す）。
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.entries.clear();
        self.loaded = true;
        self.unsaved = false;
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
        selections.clear().unwrap();
        assert!(!Selections::new(Some(&directory)).reaches("カミ", "髪", 2));

        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn test_directory(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "kuzukey-selections-{name}-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn a_failed_save_is_tried_again() {
        let directory = test_directory("retry");
        // 書きかけの名前にフォルダーを置いて、書けなくする
        let blocker = directory.join("selections.tmp");
        std::fs::create_dir(&blocker).unwrap();

        let mut selections = Selections::new(Some(&directory));
        assert!(!selections.reaches("カミ", "髪", 2));
        selections.save();
        assert!(selections.unsaved());

        std::fs::remove_dir(&blocker).unwrap();
        selections.save();
        assert!(!selections.unsaved());
        assert!(Selections::new(Some(&directory)).reaches("カミ", "髪", 2));

        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn an_unreadable_file_is_not_overwritten() {
        use std::os::windows::fs::OpenOptionsExt;

        let directory = test_directory("unreadable");
        let path = directory.join(FILENAME);
        std::fs::write(&path, r#"[["カミ","紙",2]]"#).unwrap();
        // 共有を許さずに開くと、ほかからは読めない
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let mut selections = Selections::new(Some(&directory));
        assert!(!selections.reaches("カミ", "髪", 2));
        drop(held);
        selections.save();
        assert!(Selections::new(Some(&directory)).reaches("カミ", "紙", 3));

        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_word_forgotten_while_unreadable_stays_forgotten() {
        use std::os::windows::fs::OpenOptionsExt;

        let directory = test_directory("forgotten");
        let path = directory.join(FILENAME);
        std::fs::write(&path, r#"[["カミ","紙",2],["カミ","髪",2]]"#).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let mut selections = Selections::new(Some(&directory));
        selections.forget("カミ", "紙");
        drop(held);
        // 読めたら、忘れた語の回数は 0 から数え直し、ほかの語の回数は残る
        assert!(!selections.reaches("カミ", "紙", 2));
        assert!(selections.reaches("カミ", "髪", 2));
        selections.save();
        assert!(!Selections::new(Some(&directory)).reaches("カミ", "紙", 3));

        std::fs::remove_dir_all(&directory).unwrap();
    }
}
