//! 同じ読みで同じ語を確定した回数。設定の回数（`learning.threshold`）に届くまでは、エンジンに覚えさせない。
//! 回数は学習データのフォルダーの `selections.json`（`[[読み, 語, 回数], …]`。新しいものほど後ろ）に残す。

use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

use crate::counts::Counts;

/// 覚えておく組の数。超えたら、長く確定していないものから捨てる
const CAPACITY: usize = 5000;

pub(crate) const FILENAME: &str = "selections.json";

pub(crate) struct Selections {
    table: Counts,
}

impl Default for Selections {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Selections {
    pub fn new(directory: Option<&Path>) -> Self {
        Self {
            table: Counts::new(
                directory.map(|directory| directory.join(FILENAME)),
                "the selection counts",
                CAPACITY,
            ),
        }
    }

    /// 確定を 1 回数えて、`threshold` 回に届いたかを返す。1 回で覚える設定では、数えない。
    pub fn reaches(&mut self, reading: &str, word: &str, threshold: u32) -> bool {
        if threshold <= 1 {
            return true;
        }
        let table = &mut self.table;
        table.load();
        let found = table
            .entries
            .iter()
            .rposition(|(r, w, _)| r == reading && w == word);
        let count = found.map_or(0, |index| table.entries.remove(index).2);
        let count = count.saturating_add(1).min(threshold);
        table
            .entries
            .push((reading.to_string(), word.to_string(), count));
        table.truncate();
        table.unsaved = true;
        count >= threshold
    }

    pub fn unsaved(&self) -> bool {
        self.table.unsaved
    }

    pub fn save(&mut self) {
        self.table.save();
    }

    /// 語の回数を消す（記憶を消したので、また覚える回数から数え直す）。
    pub fn forget(&mut self, reading: &str, word: &str) {
        self.table.forget(Some(reading), word);
    }

    /// 数えた回数を消す。ファイルを消せなければ、最初の失敗を返す（残りも消す）。
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.table.clear()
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
    fn counts_made_while_unreadable_are_added_to_the_saved_ones() {
        use std::os::windows::fs::OpenOptionsExt;

        let directory = test_directory("added");
        let path = directory.join(FILENAME);
        std::fs::write(&path, r#"[["カミ","紙",1]]"#).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let mut selections = Selections::new(Some(&directory));
        assert!(!selections.reaches("カミ", "紙", 3));
        drop(held);
        assert!(selections.reaches("カミ", "紙", 3));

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
