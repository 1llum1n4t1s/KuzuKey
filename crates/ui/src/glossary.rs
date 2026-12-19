//! 候補ウィンドウに出す語釈。
//!
//! 辞書は exe の隣の `Gloss\gloss.bin`（`crates/gloss` の `gloss-build` が作ったもの）。
//! 最初に必要になったときに読み、無い・壊れているときは語釈を出さない（候補の表示には影響しない）。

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
                .and_then(|exe| Some(exe.parent()?.join("Gloss").join("gloss.bin")))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn glossary() -> Glossary {
        let entries = BTreeMap::from([
            (
                "辞書".to_string(),
                "じしょ\t名詞\t言葉を集めた本。".to_string(),
            ),
            (
                "生".to_string(),
                "せい\t名詞\t生命。\nなま\t名詞\t加工していないこと。".to_string(),
            ),
        ]);
        Glossary::with(Gloss::from_bytes(gloss::encode(&entries)).expect("valid"))
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn looks_up_by_candidate_text() {
        let found = glossary().lookup_all(
            &strings(&["じしょ", "辞書"]),
            &strings(&["じしょ", "じしょ"]),
        );
        assert_eq!(found, strings(&["", "名詞\t言葉を集めた本。"]));
    }

    #[test]
    fn picks_the_sense_with_the_same_reading() {
        let mut glossary = glossary();
        let found = glossary.lookup_all(
            &strings(&["生", "生", "生"]),
            &strings(&["せい", "なま", ""]),
        );
        assert_eq!(found[0], "名詞\t生命。");
        assert_eq!(found[1], "名詞\t加工していないこと。");
        // 読みが分からない候補には、どちらも出す
        assert_eq!(found[2].lines().count(), 2);
        // 読みが違う候補（辞書に無い読み）には出さない
        assert!(glossary
            .lookup_all(&strings(&["生"]), &strings(&["しょう"]))
            .is_empty());
    }

    #[test]
    fn extra_rows_come_with_their_reading_and_old_values_still_work() {
        let entries = BTreeMap::from([
            (
                "生".to_string(),
                "せい\t名詞\t生命。\nせい\t~例\t生を受ける。\nせい\t~類\t命\nなま\t名詞\t加工していないこと。\nなま\t~源\t「なまぬるい」と同じ。".to_string(),
            ),
            // 補足の行ができる前の形式
            ("辞書".to_string(), "じしょ\t名詞\t言葉を集めた本。".to_string()),
        ]);
        let mut glossary =
            Glossary::with(Gloss::from_bytes(gloss::encode(&entries)).expect("valid"));
        let found = glossary.lookup_all(
            &strings(&["生", "生", "辞書"]),
            &strings(&["せい", "なま", "じしょ"]),
        );
        assert_eq!(
            found,
            strings(&[
                "名詞\t生命。\n~例\t生を受ける。\n~類\t命",
                "名詞\t加工していないこと。\n~源\t「なまぬるい」と同じ。",
                "名詞\t言葉を集めた本。",
            ])
        );
    }

    #[test]
    fn inflected_candidates_show_the_dictionary_form() {
        let entries =
            BTreeMap::from([("言う".to_string(), "いう\t動詞\t言葉にする。".to_string())]);
        let mut glossary =
            Glossary::with(Gloss::from_bytes(gloss::encode(&entries)).expect("valid"));
        let found = glossary.lookup_all(&strings(&["言った"]), &strings(&["いった"]));
        assert_eq!(found, strings(&["@言う\n動詞\t言葉にする。"]));
    }

    #[test]
    fn empty_when_nothing_is_found() {
        assert!(glossary().lookup_all(&strings(&["じしょ"]), &[]).is_empty());
        assert!(glossary().lookup_all(&[], &[]).is_empty());
    }
}
