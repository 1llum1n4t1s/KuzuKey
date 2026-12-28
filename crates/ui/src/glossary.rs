//! 候補ウィンドウに出す語釈。
//!
//! 辞書は exe の隣の `Gloss\gloss.bin`（`crates/gloss` の `gloss-build` が作ったもの）。
//! 最初に必要になったときに読み、無い・壊れているときは語釈を出さない（候補の表示には影響しない）。

use std::path::{Path, PathBuf};

use gloss::Gloss;

pub struct Glossary {
    loaded: bool,
    gloss: Option<Gloss>,
}

impl Glossary {
    pub fn new() -> Self {
        Self {
            loaded: false,
            gloss: None,
        }
    }

    /// 候補ごとの語釈（`品詞<TAB>語釈` の行を並べた文章。載っていなければ空）。辞書が無ければ空の一覧。
    /// 活用した形・助詞つきの形（`言った`）を見出しの形（`言う`）に戻して引いたときは、先頭に `@言う` の行を付ける。
    ///
    /// `readings` は候補と同じ順の読み（ひらがな。足りない・空なら不明）。同じ表記の別の語を取り違えないために使う。
    pub fn lookup_all(&mut self, candidates: &[String], readings: &[String]) -> Vec<String> {
        if !self.loaded {
            self.loaded = true;
            self.gloss = std::env::current_exe()
                .ok()
                .and_then(|exe| Some(gloss_path(exe.parent()?)))
                .and_then(|path| Gloss::open(&path));
        }
        let Some(gloss) = &self.gloss else {
            return Vec::new();
        };
        let found: Vec<String> = candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let reading = readings.get(index).map_or("", String::as_str);
                match gloss.find(candidate, reading) {
                    Some(gloss::Found {
                        lemma: Some(lemma),
                        senses,
                    }) => format!("@{lemma}\n{senses}"),
                    Some(found) => found.senses,
                    None => String::new(),
                }
            })
            .collect();
        // どれも載っていないなら、一覧ごと空にする（送る内容を小さくし、ページに語釈の欄を出させない）
        if found.iter().all(String::is_empty) {
            Vec::new()
        } else {
            found
        }
    }

    #[cfg(test)]
    fn with(gloss: Gloss) -> Self {
        Self {
            loaded: true,
            gloss: Some(gloss),
        }
    }
}

/// exe のあるフォルダー `base` の語釈の辞書。
fn gloss_path(base: &Path) -> PathBuf {
    shared::bundled_dir(base, "Gloss").join("gloss.bin")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_installed_gloss_of_this_version_is_read() {
        let base = std::env::temp_dir().join(format!("kuzukey-gloss-{}", std::process::id()));
        // ui の版は shared と同じ（installer/Installer.iss が照合する版）
        let own = base.join(format!("Gloss-{}", env!("CARGO_PKG_VERSION")));
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(gloss_path(&base), own.join("gloss.bin"));
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn picks_the_sense_with_the_same_reading() {
        let entries = BTreeMap::from([
            (
                "生".to_string(),
                "せい\t名詞\t生命。\nせい\t~例\t生を受ける。\nせい\t~類\t命\nなま\t名詞\t加工していないこと。\nなま\t~源\t「なまぬるい」と同じ。".to_string(),
            ),
            // 補足の行ができる前の形式
            ("辞書".to_string(), "じしょ\t名詞\t言葉を集めた本。".to_string()),
            ("言う".to_string(), "いう\t動詞\t言葉にする。".to_string()),
        ]);
        let mut glossary =
            Glossary::with(Gloss::from_bytes(gloss::encode(&entries)).expect("valid"));
        let found = glossary.lookup_all(
            &strings(&["生", "生", "じしょ", "辞書", "言った"]),
            &strings(&["せい", "なま", "じしょ", "じしょ", "いった"]),
        );
        assert_eq!(
            found,
            strings(&[
                "名詞\t生命。\n~例\t生を受ける。\n~類\t命",
                "名詞\t加工していないこと。\n~源\t「なまぬるい」と同じ。",
                // 載っていない候補の位置は空のまま保つ
                "",
                "名詞\t言葉を集めた本。",
                // 見出しの形へ戻して引いたときは、先頭に見出しの行を付ける
                "@言う\n動詞\t言葉にする。",
            ])
        );
        // 読みが分からない候補には、どの読みの語義も出す
        let unknown = glossary.lookup_all(&strings(&["生"]), &[]);
        assert!(unknown[0].contains("生命。") && unknown[0].contains("加工していないこと。"));
        // 読みが違う候補（辞書に無い読み）しか無ければ、一覧ごと空にする
        assert!(glossary
            .lookup_all(&strings(&["生"]), &strings(&["しょう"]))
            .is_empty());
    }
}
