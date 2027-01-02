use std::path::Path;

use crate::counts::Counts;

const CAPACITY: usize = 5000;

const FILENAME: &str = "choices.json";

const REPEATED: u32 = 2;

fn needed(word: &str, threshold: u32) -> u32 {
    if word.chars().all(|c| matches!(c, 'ァ'..='ヶ' | 'ー')) {
        threshold.max(REPEATED)
    } else {
        threshold
    }
}

pub(crate) struct Choices {
    table: Counts,
}

impl Default for Choices {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Choices {
    pub fn new(directory: Option<&Path>) -> Self {
        Self {
            table: Counts::new(
                directory.map(|directory| directory.join(FILENAME)),
                "the corrected choices",
                CAPACITY,
            ),
        }
    }

    pub fn choose(&mut self, reading: &str, word: &str, threshold: u32) {
        let table = &mut self.table;
        table.load();
        let found = table
            .entries
            .iter()
            .rposition(|(r, w, _)| r == reading && w == word);
        let count = found.map_or(0, |index| table.entries.remove(index).2);
        let count = count.saturating_add(1);
        if count >= needed(word, threshold) {
            table.entries.retain(|(r, _, _)| r != reading);
        } else if threshold <= 1 {
            table
                .entries
                .retain(|(r, _, count)| r != reading || *count >= REPEATED);
        }
        table
            .entries
            .push((reading.to_string(), word.to_string(), count));
        table.truncate();
        table.unsaved = true;
    }

    pub fn confirm(&mut self, reading: &str, word: &str) {
        self.table.load();
        let found = self
            .table
            .entries
            .iter_mut()
            .find(|(r, w, count)| r == reading && w == word && *count < REPEATED);
        if let Some((_, _, count)) = found {
            *count += 1;
            self.table.unsaved = true;
        }
    }

    pub fn get(&mut self, reading: &str, threshold: u32) -> Option<String> {
        self.table.load();
        self.table
            .entries
            .iter()
            .rfind(|(r, word, count)| r == reading && *count >= needed(word, threshold))
            .map(|(_, word, _)| word.clone())
    }

    pub fn forget_reading(&mut self, reading: &str) {
        self.table.forget_reading(reading);
    }

    pub fn forget(&mut self, reading: &str, word: &str) -> bool {
        self.table.forget(Some(reading), word)
    }

    pub fn forget_word(&mut self, word: &str) -> bool {
        self.table.forget(None, word)
    }

    pub fn unsaved(&self) -> bool {
        self.table.unsaved
    }

    pub fn save(&mut self) {
        self.table.save();
    }

    pub fn clear(&mut self) -> std::io::Result<()> {
        self.table.clear()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_word_to_reach_the_threshold_is_used() {
        let mut choices = Choices::default();
        choices.choose("はし", "箸", 1);
        assert_eq!(choices.get("はし", 1).as_deref(), Some("箸"));
        choices.choose("はし", "端", 2);
        assert_eq!(choices.get("はし", 2), None);
        choices.choose("はし", "端", 2);
        assert_eq!(choices.get("はし", 2).as_deref(), Some("端"));
        assert_eq!(choices.get("はし", 1).as_deref(), Some("端"));
        choices.forget_reading("はし");
        assert_eq!(choices.get("はし", 1), None);
    }

    #[test]
    fn a_reading_forgotten_while_unreadable_stays_forgotten() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-choices-{}", std::process::id()));
        let path = directory.join(FILENAME);
        std::fs::create_dir_all(&path).unwrap();
        let mut choices = Choices::new(Some(&directory));
        assert_eq!(choices.get("はし", 1), None);
        choices.forget_reading("はし");
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, r#"[["はし","箸",1],["かみ","紙",1]]"#).unwrap();
        assert_eq!(choices.get("はし", 1), None);
        assert_eq!(choices.get("かみ", 1).as_deref(), Some("紙"));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_single_katakana_choice_does_not_lead() {
        let mut choices = Choices::default();
        choices.choose("りんご", "林檎", 1);
        choices.confirm("りんご", "林檎");
        choices.choose("りんご", "リンゴ", 1);
        assert_eq!(choices.get("りんご", 1).as_deref(), Some("林檎"));
        choices.choose("りんご", "リンゴ", 1);
        assert_eq!(choices.get("りんご", 1).as_deref(), Some("リンゴ"));
        choices.choose("りんご", "林檎", 1);
        choices.choose("りんご", "リンゴ", 1);
        assert_eq!(choices.get("りんご", 1), None);
    }
}
