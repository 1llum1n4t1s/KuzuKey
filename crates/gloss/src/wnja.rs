//! 日本語 WordNet（wnja）の XML（WN-LMF）から、語釈を取り出す。
//!
//! 語（`LexicalEntry`）が持つ語義（`Sense`）は、概念（`Synset`）の番号で語釈（`Definition`）につながる。
//! 配布される XML は 1 行に 1 つのタグなので、行ごとに読む。

use std::collections::{BTreeMap, HashMap};

/// 1 つの語の 1 つの読みに残す語義の数。
const MAX_SENSES_PER_READING: usize = 5;
/// 用例の文字数。超えるものは使わない。
const MAX_EXAMPLE_CHARS: usize = 100;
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
    let (definitions, examples) = definitions(xml);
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
            add(
                &mut found,
                std::mem::take(&mut entry),
                &definitions,
                &examples,
            );
        }
    }
    found
        .into_iter()
        // 語釈の無い語（訳されていない概念だけの語）は、後ろの出典で補えるよう、項目にしない
        .filter(|(_, lines)| !lines.is_empty())
        .map(|(form, lines)| (form, lines.join("\n")))
        .collect()
}

fn add(
    found: &mut BTreeMap<String, Vec<String>>,
    mut entry: Entry,
    definitions: &HashMap<String, String>,
    examples: &HashMap<String, Vec<String>>,
) {
    let pos = part_of_speech(&entry);
    // 回数が同じ語義は、元の並びのまま
    entry
        .senses
        .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    // 語釈と、その概念の用例
    let mut glosses: Vec<(&String, &[String])> = Vec::new();
    for (synset, _) in &entry.senses {
        if let Some(gloss) = definitions.get(synset) {
            if !glosses.iter().any(|(seen, _)| *seen == gloss)
                && glosses.len() < MAX_SENSES_PER_READING
            {
                glosses.push((gloss, examples.get(synset).map_or(&[], Vec::as_slice)));
            }
        }
    }
    for form in &entry.forms {
        let lines = found.entry(form.clone()).or_default();
        let stem = stem(form);
        for (gloss, candidates) in &glosses {
            let line = format!("{}\t{pos}\t{gloss}", entry.reading);
            if lines.contains(&line) {
                continue;
            }
            lines.push(line);
            // 用例は概念ごとの訳例で、その語を使っているとは限らない。表記か語幹を含むものだけを使う
            if let Some(example) = candidates
                .iter()
                .find(|example| example.contains(form.as_str()) || example.contains(stem))
            {
                lines.push(format!("{}\t{}\t{example}", entry.reading, crate::EXAMPLE));
            }
        }
    }
}

/// 活用する語の語幹（末尾のかなを除いたもの）。全部がかなの語は、そのまま。
fn stem(form: &str) -> &str {
    let stem = form.trim_end_matches(|c| matches!(c, 'ぁ'..='ゖ'));
    if stem.is_empty() {
        form
    } else {
        stem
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

/// 概念の番号ごとの、日本語の語釈（1 つ目）と、その概念の用例。
fn definitions(xml: &str) -> (HashMap<String, String>, HashMap<String, Vec<String>>) {
    let mut found = HashMap::new();
    let mut examples: HashMap<String, Vec<String>> = HashMap::new();
    let mut synset = None;
    let mut defined: Option<String> = None;
    for line in xml.lines().map(str::trim) {
        if line.starts_with("<Synset ") {
            synset = attribute(line, "id");
            defined = None;
        } else if line.starts_with("<Definition") {
            let gloss = text(line).map(|gloss| crate::wikitext::shorten(&gloss));
            // 訳されていない（かなの無い）語釈は使わない
            let gloss = gloss.filter(|gloss| gloss.chars().any(|c| matches!(c, 'ぁ'..='ゖ')));
            if let (Some(gloss), Some(id)) = (gloss, synset.clone()) {
                found.insert(id.clone(), gloss);
                defined = Some(id);
            }
        } else if line.starts_with("<Example") {
            // 語釈のある概念の用例（かなの無い・長すぎるものは使わない）。どれを使うかは、語ごとに決める
            let Some(id) = defined.as_ref() else {
                continue;
            };
            let example = text(line).filter(|example| {
                example.chars().count() <= MAX_EXAMPLE_CHARS
                    && example.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
            });
            if let Some(example) = example {
                examples.entry(id.clone()).or_default().push(example);
            }
        }
    }
    (found, examples)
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
  <Example>この概念の別の言い方だが、語は含まない</Example>
  <Example>要人を護衛する</Example>
  <Example>3 つ目の用例は使わない</Example>
</Synset>
<Synset id="s3" partOfSpeech="v">
  <Definition>疑わしい語釈</Definition>
</Synset>
<Synset id="s4" partOfSpeech="v">
  <Definition>not translated</Definition>
</Synset>
"#;
        let found = extract(xml);
        let expected = "ごえい\t名詞・動詞\t危険から守る\nごえい\t~例\t要人を護衛する\nごえい\t名詞・動詞\t付き添う & 守る";
        assert_eq!(found["護衛"], expected);
        // 表記が用例に現れない別表記には、用例を付けない
        assert_eq!(
            found["護 衛"],
            "ごえい\t名詞・動詞\t危険から守る\nごえい\t名詞・動詞\t付き添う & 守る"
        );
        assert_eq!(found["静か"], "しずか\t形容動詞\t付き添う & 守る");
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn examples_are_used_only_when_they_contain_the_word_or_its_stem() {
        let xml = r#"
<LexicalEntry id="1">
  <Lemma writtenForm="走る" partOfSpeech="v" />
  <Form writtenForm="はしる" script="hira" />
  <Sense id="a" synset="s1" />
</LexicalEntry>
<LexicalEntry id="2">
  <Lemma writtenForm="泳ぐ" partOfSpeech="v" />
  <Form writtenForm="およぐ" script="hira" />
  <Sense id="b" synset="s1" />
</LexicalEntry>
<LexicalEntry id="3">
  <Lemma writtenForm="かける" partOfSpeech="v" />
  <Form writtenForm="かける" script="hira" />
  <Sense id="c" synset="s1" />
</LexicalEntry>
<Synset id="s1" partOfSpeech="v">
  <Definition>体を動かして進む</Definition>
  <Example>泳ぐことができる</Example>
  <Example>犬が公園を走っている</Example>
</Synset>
"#;
        let found = extract(xml);
        // 語幹（走）を含む用例だけを採る。語を含まない用例しか無い語は、用例なし
        assert_eq!(
            found["走る"],
            "はしる\t動詞\t体を動かして進む\nはしる\t~例\t犬が公園を走っている"
        );
        assert_eq!(
            found["泳ぐ"],
            "およぐ\t動詞\t体を動かして進む\nおよぐ\t~例\t泳ぐことができる"
        );
        // 全部がかなの語は、語全体を含むものだけ
        assert_eq!(found["かける"], "かける\t動詞\t体を動かして進む");
    }

    #[test]
    fn words_without_any_definition_are_not_entries() {
        let xml = r#"
<LexicalEntry id="1">
  <Lemma writtenForm="走る" partOfSpeech="v" />
  <Form writtenForm="はしる" script="hira" />
  <Sense id="a" synset="s9" />
</LexicalEntry>
<Synset id="s9" partOfSpeech="v">
  <Definition>not translated</Definition>
</Synset>
"#;
        assert!(extract(xml).is_empty());
    }
}
