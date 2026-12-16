//! 日本語 WordNet（wnja）の XML（WN-LMF）から、語釈を取り出す。
//!
//! 語（`LexicalEntry`）が持つ語義（`Sense`）は、概念（`Synset`）の番号で語釈（`Definition`）につながる。
//! 配布される XML は 1 行に 1 つのタグなので、行ごとに読む。

use std::collections::{BTreeMap, HashMap};

/// 1 つの語の 1 つの読みに残す語義の数。
const MAX_SENSES_PER_READING: usize = 5;
/// これより確かさの低い語義（機械の照合で疑わしいとされたもの）は使わない。
const MIN_CONFIDENCE: f32 = 0.6;

#[derive(Default)]
struct Entry {
    /// 表記（見出しと、かなでない別表記）。
    forms: Vec<String>,
    reading: String,
    pos: String,
    adjective: String,
    sahen: bool,
    /// 概念の番号と、文章での使用回数。
    senses: Vec<(String, u32)>,
}

/// 表記ごとの `読み<TAB>品詞<TAB>語釈` の行。語義は、文章でよく使われる順に並べる。
pub fn extract(xml: &str) -> BTreeMap<String, String> {
    let definitions = definitions(xml);
    let mut found = BTreeMap::<String, Vec<String>>::new();
    let mut entry = Entry::default();
    for line in xml.lines().map(str::trim) {
        if line.starts_with("<LexicalEntry ") {
            entry = Entry {
                sahen: attribute(line, "note").as_deref() == Some("sahen"),
                ..Entry::default()
            };
        } else if line.starts_with("<Lemma ") {
            entry.forms.extend(attribute(line, "writtenForm"));
            entry.pos = attribute(line, "partOfSpeech").unwrap_or_default();
        } else if line.starts_with("<Tag category=\"adjective-class\">") {
            entry.adjective = text(line).unwrap_or_default();
        } else if line.starts_with("<Form ") {
            let form = attribute(line, "writtenForm");
            match attribute(line, "script").as_deref() {
                Some("hira") => entry.reading = form.unwrap_or_default(),
                Some(_) => {}
                None => entry.forms.extend(form),
            }
        } else if line.starts_with("<Sense ") {
            let confidence = attribute(line, "confidenceScore").and_then(|v| v.parse::<f32>().ok());
            if confidence.is_none_or(|value| value >= MIN_CONFIDENCE) {
                entry
                    .senses
                    .extend(attribute(line, "synset").map(|synset| (synset, 0)));
            }
        } else if line.starts_with("<Count ") {
            if let Some((_, count)) = entry.senses.last_mut() {
                *count += text(line).and_then(|v| v.parse().ok()).unwrap_or(0);
            }
        } else if line == "</LexicalEntry>" {
            add(&mut found, std::mem::take(&mut entry), &definitions);
        }
    }
    found
        .into_iter()
        .map(|(form, lines)| (form, lines.join("\n")))
        .collect()
}

fn add(
    found: &mut BTreeMap<String, Vec<String>>,
    mut entry: Entry,
    definitions: &HashMap<String, String>,
) {
    let pos = part_of_speech(&entry);
    // 回数が同じ語義は、元の並びのまま
    entry
        .senses
        .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let mut glosses: Vec<&String> = Vec::new();
    for (synset, _) in &entry.senses {
        if let Some(gloss) = definitions.get(synset) {
            if !glosses.contains(&gloss) && glosses.len() < MAX_SENSES_PER_READING {
                glosses.push(gloss);
            }
        }
    }
    for form in &entry.forms {
        for gloss in &glosses {
            let line = format!("{}\t{pos}\t{gloss}", entry.reading);
            let lines = found.entry(form.clone()).or_default();
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
}

fn part_of_speech(entry: &Entry) -> &'static str {
    match (entry.pos.as_str(), entry.adjective.as_str()) {
        ("v", _) if entry.sahen => "名詞・動詞",
        ("v", _) => "動詞",
        ("a" | "s", "na" | "na-no" | "no-na") => "形容動詞",
        ("a" | "s", "no") => "名詞",
        ("a" | "s", _) => "形容詞",
        ("r", _) => "副詞",
        _ => "名詞",
    }
}

/// 概念の番号ごとの、日本語の語釈（1 つ目）。
fn definitions(xml: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut synset = None;
    for line in xml.lines().map(str::trim) {
        if line.starts_with("<Synset ") {
            synset = attribute(line, "id");
        } else if line.starts_with("<Definition") {
            let gloss = text(line).map(|gloss| crate::wikitext::shorten(&gloss));
            // 訳されていない（かなの無い）語釈は使わない
            let gloss = gloss.filter(|gloss| gloss.chars().any(|c| matches!(c, 'ぁ'..='ゖ')));
            if let (Some(gloss), Some(id)) = (gloss, synset.take()) {
                found.insert(id, gloss);
            }
        }
    }
    found
}

fn attribute(line: &str, name: &str) -> Option<String> {
    let (_, rest) = line.split_once(&format!(" {name}=\""))?;
    Some(crate::unescape(rest.split_once('"')?.0))
}

/// `<タグ>文字</タグ>` の文字。
fn text(line: &str) -> Option<String> {
    let (_, rest) = line.split_once('>')?;
    Some(crate::unescape(rest.rsplit_once("</")?.0.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_take_the_definitions_of_their_synsets() {
        let xml = r#"
<LexicalEntry id="1" note="sahen">
  <Lemma writtenForm="護衛" partOfSpeech="v" />
  <Form writtenForm="ゴエイ" script="kana" />
  <Form writtenForm="護 衛" />
  <Form writtenForm="ごえい" script="hira" />
  <Sense id="a" synset="s1" />
  <Sense id="b" synset="s2">
    <Count dc:source="JSemCor">3</Count>
  </Sense>
  <Sense id="c" synset="s3" confidenceScore="0.5" />
  <Sense id="d" synset="s4" />
</LexicalEntry>
<LexicalEntry id="2">
  <Lemma writtenForm="静か" partOfSpeech="a">
    <Tag category="adjective-class">na</Tag>
  </Lemma>
  <Form writtenForm="しずか" script="hira" />
  <Sense id="e" synset="s1" />
</LexicalEntry>
<Synset id="s1" partOfSpeech="v">
  <Definition>付き添う &amp; 守る</Definition>
</Synset>
<Synset id="s2" partOfSpeech="v">
  <Definition>危険から守る</Definition>
</Synset>
<Synset id="s3" partOfSpeech="v">
  <Definition>疑わしい語釈</Definition>
</Synset>
<Synset id="s4" partOfSpeech="v">
  <Definition>not translated</Definition>
</Synset>
"#;
        let found = extract(xml);
        let expected = "ごえい\t名詞・動詞\t危険から守る\nごえい\t名詞・動詞\t付き添う & 守る";
        assert_eq!(found["護衛"], expected);
        assert_eq!(found["護 衛"], expected);
        assert_eq!(found["静か"], "しずか\t形容動詞\t付き添う & 守る");
        assert_eq!(found.len(), 3);
    }
}
