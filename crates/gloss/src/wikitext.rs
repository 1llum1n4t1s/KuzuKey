//! Wiktionary 日本語版の wikitext から、日本語の項目の語釈を取り出す。
//!
//! 取り出すのは、日本語の節（`=={{L|ja}}==`）にある品詞の見出しの下の `#` の行（語義）と、その下の `##`（下位の語義）・
//! `#*` `#:`（用例）の行、見出し `類義語`・`語源` の節。
//! リンクとテンプレートは、読める文字に直す（直せないテンプレートは捨てる）。
//! 語義以外の行は、品詞の欄に `~` で始まる印（`crate::EXAMPLE` など）を付けて、語義の後ろに並べる。

use crate::{ETYMOLOGY, EXAMPLE, SUBSENSE, SYNONYMS};

/// 1 つの項目に残す語義の数（補足の行は数えない）。
const MAX_SENSES: usize = 20;
/// かな見出しの項目から、漢字表記の項目へ移す前に残しておく語義の数。
const MAX_KANA_SENSES: usize = 80;
/// 1 つの読みに残す語義の数（漢字 1 字の項目は、読みごとに語義が並ぶ）。
const MAX_SENSES_PER_READING: usize = 8;
/// 1 つの語義に残す文字数。超えたら「…」で切る。
const MAX_GLOSS_CHARS: usize = 300;
/// 1 つの語義に添える用例の数と、下位の語義の数。
const MAX_EXAMPLES: usize = 2;
const MAX_SUBSENSES: usize = 3;
/// 用例の文字数。超えるもの（長い引用）は使わない。
const MAX_EXAMPLE_CHARS: usize = 100;
/// 類義語の文字数（語の区切りで切る）と、語源の文字数（文の区切りで切る）。
const MAX_SYNONYM_CHARS: usize = 160;
const MAX_ETYMOLOGY_CHARS: usize = 300;

/// 見出しの下で集める節。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Collect {
    None,
    Synonyms,
    /// `{{related}}` の節。`* {{synonym}}: …` の行だけを使う。
    Related,
    Etymology,
}

fn collect_of(text: &str) -> Collect {
    let text = text.trim().trim_end_matches(|c: char| c.is_ascii_digit());
    match text {
        "{{synonym}}" | "{{syn}}" | "類義語" => Collect::Synonyms,
        "{{related}}" => Collect::Related,
        "{{etym}}" | "語源" => Collect::Etymology,
        _ => Collect::None,
    }
}

/// 値の行が、語義の本文の行（補足の行ではない）か。
fn is_sense_row(row: &(String, String, String)) -> bool {
    !crate::is_extra(&row.1)
}

/// 項目の wikitext から、`読み<TAB>品詞<TAB>語釈` の行を並べた文章を作る。日本語の語釈が無ければ `None`。
///
/// 読み（ひらがな）は、品詞の節の見出し語のテンプレート（`{{ja-noun|じしょ}}`）、見出しがかなならその見出し、
/// ページの `{{kana-DEFAULTSORT}}` の順で決める。分からなければ空。漢字の項目で語釈が `（わたし、わたくし）…` と
/// 読みから始まるときは、その読み（`,` 区切り）を語義の読みにして、語釈から外す。
///
/// かな見出しの項目の見出しが `{{verb}}：書く・描く` のとき、語釈が `（書く）…` で始まる語義の読みは `かく@書く` にする
/// （`@` の後は、その語義が表す漢字表記。`resolve_kanji_forms` が、漢字表記の項目へ移すときに使う）。
/// 見出しごとに漢字表記が違う項目（`{{verb}}：書く・描く` と `{{verb}}：搔く`）では、表記を示さない語義にも、その見出しの
/// 漢字表記を付ける。
pub fn extract(title: &str, wikitext: &str) -> Option<String> {
    let page_reading = kana_reading(title).or_else(|| sort_key(wikitext));
    let title_is_kana = kana_reading(title).is_some();
    let mut in_japanese = false;
    let mut pos: Option<String> = None;
    let mut reading = String::new();
    let mut expect_head = false;
    let mut forms: Vec<String> = Vec::new();
    let mut senses: Vec<(String, String, String)> = Vec::new();
    // 品詞の見出しごとの漢字表記と、その見出しの最初の語義の位置
    let mut sections: Vec<(usize, Vec<String>)> = Vec::new();
    let limit = if title_is_kana {
        MAX_KANA_SENSES
    } else {
        MAX_SENSES
    };
    let mut collecting = Collect::None;
    let mut collected: Vec<String> = Vec::new();
    // 語源の節の、後ろに続く語義の位置と本文
    let mut etymologies: Vec<(usize, String)> = Vec::new();
    // 直前の語義の位置（用例と下位の語義の付け先）と、それに付けた数
    let mut last_sense: Option<usize> = None;
    let (mut examples, mut subsenses) = (0, 0);
    for raw in wikitext.lines() {
        let line = raw.trim();
        if let Some((level, text)) = heading(line) {
            finish_collect(
                collecting,
                std::mem::take(&mut collected),
                &mut senses,
                &sections,
                &mut etymologies,
            );
            collecting = if in_japanese && level >= 3 {
                collect_of(text)
            } else {
                Collect::None
            };
            last_sense = None;
            if level == 2 {
                in_japanese = is_japanese(text);
                pos = None;
                forms.clear();
            } else if in_japanese {
                pos = pos_of(text);
                forms = heading_forms(text);
                // `===和語の漢字表記===` だけの項目は、読みの項目への案内（`{{wagokanji of}}` と同じ）
                if pos.is_none() && !title_is_kana && text.trim() == "和語の漢字表記" {
                    let rest = line_rest(wikitext, raw);
                    if let Some(found) = category_reading(wikitext)
                        .or_else(|| pointer_reading(rest))
                        .or_else(|| link_reading(rest))
                    {
                        senses.push((
                            found.clone(),
                            "和語".to_string(),
                            format!("「{found}」の漢字表記"),
                        ));
                    }
                }
            }
            expect_head = in_japanese && pos.is_some();
            if expect_head {
                sections.push((senses.len(), forms.clone()));
            }
            reading = page_reading.clone().unwrap_or_default();
            continue;
        }
        if collecting != Collect::None {
            if in_japanese && !line.is_empty() {
                collected.push(line.to_string());
            }
            continue;
        }
        let Some(pos) = pos.as_deref().filter(|_| in_japanese) else {
            continue;
        };
        // 品詞の見出しの次の行（間に `{{wikipedia}}` などが入ることもある）は、見出し語のテンプレート
        if expect_head && !line.is_empty() {
            if line.starts_with('#') {
                expect_head = false;
            } else if title_is_kana {
                for form in head_forms(line) {
                    if !forms.contains(&form) {
                        forms.push(form);
                    }
                }
                if let Some((_, section)) = sections.last_mut() {
                    section.clone_from(&forms);
                }
            } else if let Some(found) = head_reading(line) {
                reading = found;
                expect_head = false;
            }
        }
        let Some(body) = line.strip_prefix('#') else {
            continue;
        };
        // `##` の行は直前の語義の下位の語義、`#*`・`#:` の行はその用例
        if let Some(rest) = body.strip_prefix('#') {
            if let Some(index) = last_sense.filter(|_| subsenses < MAX_SUBSENSES) {
                let sub = clean(rest);
                if !rest.starts_with(['#', '*', ':', ';'])
                    && sub.chars().count() >= 2
                    && !is_label_only(&sub)
                    && !senses
                        .iter()
                        .any(|(_, kind, seen)| kind == SUBSENSE && *seen == sub)
                {
                    senses.push((senses[index].0.clone(), SUBSENSE.to_string(), sub));
                    subsenses += 1;
                }
            }
            continue;
        }
        if let Some(example) = example_marker(body) {
            if let (Some(index), Some(text)) =
                (last_sense.filter(|_| examples < MAX_EXAMPLES), example)
            {
                senses.push((senses[index].0.clone(), EXAMPLE.to_string(), text));
                examples += 1;
            }
            continue;
        }
        if body.starts_with(';') || senses.iter().filter(|row| is_sense_row(row)).count() >= limit {
            last_sense = None;
            continue;
        }
        let mut gloss = clean(body);
        let mut sense_reading = reading.clone();
        if !title_is_kana {
            if let Some((readings, rest)) = leading_readings(&gloss, title.chars().count()) {
                sense_reading = readings.join(",");
                gloss = rest;
            }
        } else if let Some((matched, rest)) = leading_forms(&gloss, &forms, title) {
            sense_reading = format!("{reading}@{}", matched.join(","));
            gloss = rest;
        }
        if gloss.chars().count() < 2
            || is_label_only(&gloss)
            || senses
                .iter()
                .any(|row| is_sense_row(row) && row.2 == gloss && row.0 == sense_reading)
            || senses
                .iter()
                // かな見出しの項目は、見出しごとに別の語
                .skip(if title_is_kana {
                    sections.last().map_or(0, |(start, _)| *start)
                } else {
                    0
                })
                .filter(|row| is_sense_row(row) && row.0 == sense_reading)
                .count()
                >= MAX_SENSES_PER_READING
        {
            last_sense = None;
            continue;
        }
        senses.push((sense_reading, pos.to_string(), gloss));
        last_sense = Some(senses.len() - 1);
        (examples, subsenses) = (0, 0);
    }
    finish_collect(
        collecting,
        std::mem::take(&mut collected),
        &mut senses,
        &sections,
        &mut etymologies,
    );
    if !senses.iter().any(is_sense_row) {
        return None;
    }
    if title_is_kana {
        mark_section_forms(&mut senses, &sections);
    }
    // 語源は、後ろに続く語義と同じ読みの行にする
    for (at, text) in etymologies {
        let reading = senses
            .iter()
            .skip(at)
            .find(|row| is_sense_row(row))
            .or_else(|| senses.iter().rev().find(|row| is_sense_row(row)))
            .map(|row| row.0.clone())
            .unwrap_or_default();
        senses.push((reading, ETYMOLOGY.to_string(), text));
    }
    let mut lines: Vec<String> = senses
        .into_iter()
        .map(|(reading, pos, gloss)| format!("{reading}\t{pos}\t{gloss}"))
        .collect();
    drop_orphan_extras(&mut lines);
    Some(lines.join("\n"))
}

/// 見出しの下で集めた行（`類義語`・`語源` の節）を、補足の行にする。
fn finish_collect(
    mode: Collect,
    lines: Vec<String>,
    senses: &mut Vec<(String, String, String)>,
    sections: &[(usize, Vec<String>)],
    etymologies: &mut Vec<(usize, String)>,
) {
    match mode {
        Collect::None => {}
        Collect::Synonyms | Collect::Related => {
            let Some(text) = synonyms_text(&lines, mode == Collect::Related) else {
                return;
            };
            // 直前の品詞の節の、最初の語義の読み
            let Some((start, _)) = sections.last() else {
                return;
            };
            let Some(reading) = senses
                .iter()
                .skip(*start)
                .find(|row| is_sense_row(row))
                .map(|row| row.0.clone())
            else {
                return;
            };
            let row = (reading, SYNONYMS.to_string(), text);
            if !senses.contains(&row) {
                senses.push(row);
            }
        }
        Collect::Etymology => {
            if let Some(text) = etymology_text(&lines) {
                etymologies.push((senses.len(), text));
            }
        }
    }
}

/// `類義語` の節の `* [[辞典]]、[[字引き]]` の行（`inline` のときは、`{{related}}` の節の `* {{synonym}}: …` の行）から、
/// 類義語を `、` で並べる。
fn synonyms_text(lines: &[String], inline: bool) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for line in lines {
        let Some(body) = line.strip_prefix('*') else {
            continue;
        };
        let body = body.trim_start_matches(['*', ':']).trim();
        let marker = ["{{synonym}}", "{{syn}}"]
            .iter()
            .find_map(|marker| body.find(marker).map(|at| at + marker.len()));
        let body = match (inline, marker) {
            (true, Some(end)) => body[end..].trim_start_matches([':', '：', ' ']),
            (true, None) | (false, Some(_)) => continue,
            (false, None) => body,
        };
        if body.starts_with("語義") {
            continue;
        }
        for word in plain(body).split(['、', ',', '，', ';', '；', '/', '／']) {
            // `（尊敬語）仰せになる` の分野の印は外す
            let word = leading_paren(word.trim()).map_or(word.trim(), |(_, rest)| rest);
            let count = word.chars().count();
            if (1..=20).contains(&count)
                && !word.contains(['{', '}', '[', ']', '<', '>', '|', '→'])
                && !words.iter().any(|seen| seen == word)
            {
                words.push(word.to_string());
            }
        }
    }
    let mut total = 0;
    let mut kept: Vec<&str> = Vec::new();
    for word in &words {
        total += word.chars().count() + 1;
        if total > MAX_SYNONYM_CHARS {
            break;
        }
        kept.push(word);
    }
    (!kept.is_empty()).then(|| kept.join("、"))
}

/// `語源` の節の、日本語で書かれた行（かなを含む）を 3 行まで並べる。かな以外だけ（`{{etyl|en|ja}} {{m|en|x}}`）の行は使わない。
fn etymology_text(lines: &[String]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for line in lines {
        let text = plain(line.trim_start_matches(['*', ':', '#', ' ']));
        let kana = text.chars().filter(|c| matches!(c, 'ぁ'..='ゖ')).count();
        if kana >= 3
            && text.chars().count() >= 8
            && !text.contains(['{', '}', '[', ']', '<', '>', '|'])
        {
            parts.push(text);
            if parts.len() >= 3 {
                break;
            }
        }
    }
    let joined = parts.join(" ");
    (!joined.is_empty()).then(|| cut_at_sentence(&joined, MAX_ETYMOLOGY_CHARS))
}

/// `max` 文字を超える文章を、超えない最後の「。」で切る（「。」が無ければ「…」で切る）。
pub(crate) fn cut_at_sentence(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    match head.rfind('。') {
        Some(at) => head[..at + '。'.len_utf8()].to_string(),
        None => format!("{head}…"),
    }
}

/// `#` の後ろが用例（`*`・`:`・`*:`）の行なら、その用例（使えなければ `Some(None)`）。用例の行でなければ `None`。
fn example_marker(body: &str) -> Option<Option<String>> {
    let rest = match body.strip_prefix('*') {
        Some(rest) => rest.strip_prefix(':').unwrap_or(rest),
        None => body.strip_prefix(':')?,
    };
    // `#**`・`#:*` などの入れ子は、用例の補足（訳・出典）なので使わない
    if rest.starts_with(['*', ':', '#', ';']) {
        return Some(None);
    }
    Some(clean_example(rest))
}

/// 用例の行を、本文だけにする。出典（末尾の `（… 『書名』）`）を外し、長いもの・日本語でないもの・書式が残るものは使わない。
fn clean_example(text: &str) -> Option<String> {
    let rendered = plain(text);
    let text = strip_citation(&rendered);
    // `1906年、伊藤左千夫「野菊の墓」` のような出典だけの行は用例ではない（本文は次の `#*:` の行にある）
    if is_citation_header(text) {
        return None;
    }
    let count = text.chars().count();
    let letters = text.chars().filter(char::is_ascii_alphabetic).count();
    if !(4..=MAX_EXAMPLE_CHARS).contains(&count)
        || letters * 3 > count
        || !text.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
        || text.contains(['{', '}', '[', ']', '<', '>', '|'])
        // 出所の書き方（URL・ISBN・青空文庫・底本）が残っているものは、本文ではない
        || ["http", "ISBN", "青空文庫", "底本"].iter().any(|mark| text.contains(mark))
        || is_label_only(text)
    {
        return None;
    }
    Some(text.to_string())
}

/// 末尾の出典（`〔夏目漱石『こころ』〕`・`（夏目漱石『吾輩は猫である』）`・`（夏目漱石「坊っちゃん」）`）を外す。
fn strip_citation(text: &str) -> &str {
    let mut text = text.trim_end();
    'again: loop {
        if let Some(body) = text.strip_suffix('〕') {
            if let Some(at) = body.rfind('〔') {
                text = body[..at].trim_end();
                continue 'again;
            }
        }
        for (open, close) in [('（', '）'), ('(', ')')] {
            let Some(body) = text.strip_suffix(close) else {
                continue;
            };
            let Some(at) = rfind_open(body, open, close) else {
                continue;
            };
            let inside = &body[at + open.len_utf8()..];
            if inside.contains(['『', '[', '《'])
                || inside.contains("http")
                || inside.contains("ISBN")
                || is_author_and_work(inside)
            {
                text = body[..at].trim_end();
                continue 'again;
            }
        }
        return text;
    }
}

/// 末尾が `close` の文章（その `close` を除いたもの `body`）で、対応する `open` の位置。
fn rfind_open(body: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 1usize;
    for (at, c) in body.char_indices().rev() {
        if c == close {
            depth += 1;
        } else if c == open {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// `夏目漱石「坊っちゃん」`・`アーサー・コナン・ドイル、三上於菟吉訳「土色の顔」` のように、人名や団体名・新聞名のあとに
/// 作品名の `「…」` が付いた形（作者が無く `「方丈記」` だけのものも）。
fn is_author_and_work(inside: &str) -> bool {
    let Some((author, work)) = inside.split_once('「') else {
        return false;
    };
    // 作品名の中に `「…」` があってもよい（括りが釣り合っていれば）
    work.ends_with('」')
        && work.matches('「').count() + 1 == work.matches('」').count()
        && author.chars().count() <= 40
        // 文の続きの括弧（`彼が「行く」`）ではない
        && !author.contains(['。', '！', '？', 'は', 'が', 'を', 'に'])
}

/// `1906年、伊藤左千夫「野菊の墓」` のような、出典だけの行。年（3〜4 桁）の `年、` で始まり、`。` が無く、作品名（`「…」`・`『…』`）や
/// 国会の会議録・青空文庫などの出所が書かれている。
fn is_citation_header(text: &str) -> bool {
    let Some((year, rest)) = text.split_once("年、") else {
        return false;
    };
    (3..=4).contains(&year.chars().count())
        && year
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '０'..='９'))
        && !rest.contains('。')
        && (rest.contains(['「', '『']) || rest.contains("国会") || rest.contains("青空文庫"))
}

/// どの語義にも付かない補足の行を落とす。用例・下位の語義は直前の語義（かその用例）に、類義語・語源は同じ読みの語義があるときだけ残す。
fn drop_orphan_extras(lines: &mut Vec<String>) {
    let sense_readings: Vec<String> = lines
        .iter()
        .filter(|line| !is_extra_line(line))
        .filter_map(|line| line.split('\t').next().map(str::to_string))
        .collect();
    let mut attached = false;
    lines.retain(|line| {
        let mut fields = line.split('\t');
        let reading = fields.next().unwrap_or_default();
        let pos = fields.next().unwrap_or_default();
        if !crate::is_extra(pos) {
            attached = true;
            true
        } else if pos == EXAMPLE || pos == SUBSENSE {
            attached
        } else {
            attached = false;
            sense_readings.iter().any(|seen| seen == reading)
        }
    });
}

/// 値の行が、補足の行か。
fn is_extra_line(line: &str) -> bool {
    line.split('\t').nth(1).is_some_and(crate::is_extra)
}

/// 語義の行が `max` 件を超える分を落とす。落とした語義の用例などは残さず、語全体の説明（類義語・語源）だけ残す。
fn truncate_senses(lines: &mut Vec<String>, max: usize) {
    let mut seen = 0;
    lines.retain(|line| {
        let pos = line.split('\t').nth(1).unwrap_or_default();
        if !crate::is_extra(pos) {
            seen += 1;
            return seen <= max;
        }
        seen <= max || pos == SYNONYMS || pos == ETYMOLOGY
    });
}

/// 漢字表記を並べるときの区切り。
const FORM_SEPARATORS: [char; 7] = ['・', '･', '、', '，', ',', '/', '／'];

/// 見出しごとに漢字表記が違うとき、表記を示さない語義に、その見出しの漢字表記を付ける。見出しも表記を示さないときは
/// `@` だけを付ける（ほかのどの語義にも無い表記の語にだけ移す）。
fn mark_section_forms(senses: &mut [(String, String, String)], sections: &[(usize, Vec<String>)]) {
    let mut kinds: Vec<&Vec<String>> = sections
        .iter()
        .map(|(_, forms)| forms)
        .filter(|forms| !forms.is_empty())
        .collect();
    kinds.dedup();
    if kinds.len() < 2 {
        return;
    }
    for (index, (start, forms)) in sections.iter().enumerate() {
        let end = sections
            .get(index + 1)
            .map_or(senses.len(), |(next, _)| *next);
        for (reading, _, _) in senses.get_mut(*start..end).unwrap_or_default() {
            if !reading.contains('@') {
                *reading = format!("{reading}@{}", forms.join(","));
            }
        }
    }
}

/// 品詞の見出し `{{verb}}：書く・描く`・`{{verb}}・越、超` の、品詞の後の漢字表記。
fn heading_forms(text: &str) -> Vec<String> {
    let rest = match text.split_once(['：', ':']) {
        Some((_, rest)) => rest,
        None => text
            .split_once(['・', '･'])
            .map_or("", |(_, rest)| rest)
            .trim_start(),
    };
    rest.split(FORM_SEPARATORS)
        .map(str::trim)
        .filter(|form| is_kanji_form(form) && pos_of(form).is_none())
        .map(str::to_string)
        .collect()
}

/// `焼（き）芋` は、かっこの中を省いた表記と入れた表記にする。`取る（一般的用字）` のような後ろのかっこは注なので読まない。
fn without_parens(text: &str) -> Vec<String> {
    let parts: Vec<&str> = text.split(['（', '）', '(', ')']).map(str::trim).collect();
    match parts.as_slice() {
        [before, inside, after] if !after.is_empty() => {
            vec![
                format!("{before}{after}"),
                format!("{before}{inside}{after}"),
            ]
        }
        [before, ..] => vec![before.to_string()],
        [] => Vec::new(),
    }
}

/// 漢字で始まる、漢字とかなだけの表記か。
fn is_kanji_form(text: &str) -> bool {
    text.chars().next().is_some_and(is_kanji)
        && text
            .chars()
            .all(|c| is_kanji(c) || matches!(c, '\u{3041}'..='\u{30FA}' | 'ー'))
}

fn is_kanji(c: char) -> bool {
    matches!(c, '々' | '〆' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// かな見出しの品詞の下の行（`{{ja-verb|越える|超える}}`・`{{ja-verb}}【[[書]]く・[[描]]く】`）にある漢字表記。
fn head_forms(line: &str) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut rest = line;
    if let Some((inner, after)) = line
        .strip_prefix("{{ja-")
        .and_then(|inner| split_balanced(inner, "{{", "}}"))
    {
        texts.extend(
            split_top(inner)
                .into_iter()
                .skip(1)
                .filter(|arg| !is_named(arg))
                .map(render),
        );
        rest = after;
    }
    let rendered = render(rest);
    if let Some((inner, _)) = rendered
        .find('【')
        .and_then(|at| leading_paren(&rendered[at..]))
    {
        texts.extend(inner.split(FORM_SEPARATORS).map(str::to_string));
    }
    texts
        .iter()
        .flat_map(|text| without_parens(text))
        .filter(|text| is_kanji_form(text))
        .collect()
}

/// 同音異義のページ（`こうみょう`）の `*【[[高名]]】：高い評価を…` から、表記と `読み<TAB>名詞<TAB>語釈` の行を取り出す。
pub fn homonyms(title: &str, wikitext: &str) -> Vec<(String, String)> {
    let Some(reading) = kana_reading(title) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in wikitext.lines() {
        let Some(body) = line.trim().strip_prefix('*').map(str::trim) else {
            continue;
        };
        if !body.starts_with('【') {
            continue;
        }
        let gloss = clean(body);
        let Some((words, gloss)) = leading_paren(&gloss) else {
            continue;
        };
        let gloss = gloss.trim_start_matches(['：', ':', ' ']);
        if gloss.chars().count() < 2 || is_label_only(gloss) {
            continue;
        }
        for word in words.split(FORM_SEPARATORS).map(str::trim) {
            if is_kanji_form(word) {
                found.push((word.to_string(), format!("{reading}\t名詞\t{gloss}")));
            }
        }
    }
    found
}

/// 漢字 1 字の項目の「意義」（字の意味）の行。日本語の語釈が無い字に使う。
pub fn character_meanings(title: &str, wikitext: &str) -> Option<String> {
    let mut characters = title.chars();
    if !characters.next().is_some_and(is_kanji) || characters.next().is_some() {
        return None;
    }
    let mut inside = false;
    let mut lines: Vec<String> = Vec::new();
    for line in wikitext.lines().map(str::trim) {
        if let Some((_, text)) = heading(line) {
            inside = text == "意義";
        } else if let Some(body) = line.strip_prefix('#').filter(|_| inside) {
            let gloss = clean(body);
            if !body.starts_with(['#', '*', ':', ';'])
                && gloss.chars().count() >= 2
                && !is_label_only(&gloss)
                && lines.len() < MAX_SENSES_PER_READING
            {
                lines.push(format!("\t漢字\t{gloss}"));
            }
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// 語釈の先頭の `（A、B）` を取り出す。中身と、それより後ろの文字を返す。
fn leading_paren(gloss: &str) -> Option<(&str, &str)> {
    let (close, rest) = if let Some(rest) = gloss.strip_prefix('（') {
        ('）', rest)
    } else if let Some(rest) = gloss.strip_prefix('【') {
        ('】', rest)
    } else {
        (')', gloss.strip_prefix('(')?)
    };
    let end = rest.find(close)?;
    Some((&rest[..end], rest[end + close.len_utf8()..].trim()))
}

/// 語釈が `（わたし、わたくし）一人称。` のように読みから始まるとき、読み（ひらがな）と残りの語釈。
///
/// カタカナの分野（`（コンピュータ）`）と区別するため、表記（`title_chars` 文字）に対して長すぎるかなは、読みとみなさない。
fn leading_readings(gloss: &str, title_chars: usize) -> Option<(Vec<String>, String)> {
    let (inner, rest) = leading_paren(gloss)?;
    // `（スポーツ）`・`（コンピュータ）` のようなカタカナの分野ラベルは、読みではない（長音符は音読みに出ない）
    if rest.is_empty() || inner.contains('ー') {
        return None;
    }
    let readings: Option<Vec<String>> = inner
        .split(['、', '，', ',', '・'])
        .map(|part| kana_reading(part.trim()))
        .collect();
    let readings = readings?;
    let limit = if title_chars <= 1 {
        5
    } else {
        title_chars * 2 + 1
    };
    readings
        .iter()
        .all(|reading| reading.chars().count() <= limit)
        .then(|| (readings, rest.to_string()))
}

/// 語釈が `（書く）…` のように漢字表記から始まるとき、その表記と残りの語釈。`title` は、かなの見出し。
///
/// 見出しに無い表記でも、見出しと同じ送り仮名で終わる（`かける` の `（懸ける）`）なら、表記とみなす。それは見出しの表記の
/// 別の書き方なので、見出しの表記も一緒に返す。
fn leading_forms(gloss: &str, forms: &[String], title: &str) -> Option<(Vec<String>, String)> {
    let (inner, rest) = leading_paren(gloss)?;
    if rest.is_empty() {
        return None;
    }
    let mut matched: Vec<String> = inner
        .split(FORM_SEPARATORS)
        .map(|part| part.trim().to_string())
        .collect();
    let listed = |form: &String| forms.iter().any(|listed| form.starts_with(listed.as_str()));
    if matched.iter().all(listed) {
        return Some((matched, rest.to_string()));
    }
    let same_ending = |form: &String| {
        let kana = form.trim_start_matches(is_kanji);
        !kana.is_empty() && kana.len() < form.len() && title.ends_with(kana)
    };
    if forms.is_empty() || !matched.iter().all(|form| listed(form) || same_ending(form)) {
        return None;
    }
    matched.extend(forms.iter().cloned());
    Some((matched, rest.to_string()))
}

/// 見出し語のテンプレート（`{{ja-noun|[[じしょ]]}}`）の最初の引数が、かなならその読み。
fn head_reading(line: &str) -> Option<String> {
    let rest = line.strip_prefix("{{")?;
    let (inner, after) = split_balanced(rest, "{{", "}}")?;
    let parts = split_top(inner);
    // `{{head|ja|noun|sort=しま}}（しま）` は、sort か、直後の括弧の読み
    if parts.first()?.trim() == "head" && parts.get(1)?.trim() == "ja" {
        let sorted = parts.iter().find_map(|arg| {
            let (key, value) = arg.split_once('=')?;
            (key.trim() == "sort")
                .then(|| kana_reading(value.trim()))
                .flatten()
        });
        return sorted.or_else(|| {
            let (inner, _) = leading_paren(after.trim())?;
            kana_reading(inner.split(['、', ',', '・']).next()?.trim())
        });
    }
    if !parts.first()?.trim().starts_with("ja-") {
        return None;
    }
    let first = parts[1..].iter().find(|arg| !is_named(arg))?;
    kana_reading(render(first).trim())
}

/// ページの `[[category:{{ja}}|よみ]]` の読み。
fn category_reading(wikitext: &str) -> Option<String> {
    let at = wikitext.find("[[category:{{ja}}|")? + "[[category:{{ja}}|".len();
    let rest = &wikitext[at..];
    kana_reading(rest[..rest.find("]]")?].trim())
}

/// 読みの項目への案内 `{{wagokanji of|よみ}}` の読み。
fn pointer_reading(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("{{wagokanji of|")?;
    kana_reading(rest[..rest.find(['}', '|'])?].trim())
}

/// `text` の最初の `[[かな]]` のリンクの読み。
fn link_reading(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(at) = rest.find("[[") {
        rest = &rest[at + 2..];
        let end = rest.find("]]")?;
        if let Some(found) = kana_reading(rest[..end].split('|').next()?.trim()) {
            return Some(found);
        }
    }
    None
}

/// `line`（`wikitext` の中の 1 行）より後ろの文章。
fn line_rest<'a>(wikitext: &'a str, line: &str) -> &'a str {
    let start = (line.as_ptr() as usize).saturating_sub(wikitext.as_ptr() as usize) + line.len();
    wikitext.get(start..).unwrap_or("")
}

/// ページの `{{kana-DEFAULTSORT|よみ}}` の読み。
fn sort_key(wikitext: &str) -> Option<String> {
    let rest = &wikitext[wikitext.find("{{kana-DEFAULTSORT|")? + "{{kana-DEFAULTSORT|".len()..];
    let end = rest.find(['}', '|'])?;
    kana_reading(rest[..end].trim())
}

/// かな（ひらがな・カタカナ・長音符）だけの文字列を、ひらがなにして返す。
pub(crate) fn kana_reading(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    text.chars()
        .map(|c| match c {
            '\u{3041}'..='\u{3096}' | 'ー' => Some(c),
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60),
            _ => None,
        })
        .collect()
}

/// 全体が 1 つの `（…）` だけの語釈（読みや分野だけで、意味が無い）か。
fn is_label_only(gloss: &str) -> bool {
    gloss
        .strip_prefix('（')
        .and_then(|rest| rest.strip_suffix('）'))
        .is_some_and(|inner| !inner.contains(['（', '）']))
}

/// 「読みの漢字表記」だけの項目（例: 走る → はしる）に、読みの項目の語釈を移す。移せなければ項目を消す。
pub fn resolve_kanji_forms(entries: &mut std::collections::BTreeMap<String, String>) {
    let pending: Vec<String> = entries
        .iter()
        .filter(|(_, value)| !kanji_form_of(value).is_empty())
        .map(|(key, _)| key.clone())
        .collect();
    for key in pending {
        let Some(value) = entries.get(&key) else {
            continue;
        };
        let readings = kanji_form_of(value);
        // 案内の行は消す。その行に付いていた用例・下位の語義も、一緒に消す
        let mut skipping = false;
        let lines: Vec<&str> = value
            .lines()
            .filter(|line| {
                let mut fields = line.splitn(3, '\t');
                let pos = fields.nth(1).unwrap_or_default();
                if pos == EXAMPLE || pos == SUBSENSE {
                    return !skipping;
                }
                skipping = !crate::is_extra(pos)
                    && fields
                        .next()
                        .is_some_and(|gloss| gloss.ends_with("」の漢字表記"));
                !skipping
            })
            .collect();
        let mut moved: Vec<String> = Vec::new();
        for reading in readings {
            // 読みの項目も漢字表記だけのとき（連鎖）は移さない
            if let Some(source) = entries.get(reading).filter(|v| kanji_form_of(v).is_empty()) {
                // どの語義にも無い表記には、表記を示さない見出しの語義を移す
                let listed = source.lines().any(|line| names_form(line, &key));
                for line in source.lines() {
                    let Some((reading, rest)) = line.split_once('\t') else {
                        continue;
                    };
                    let line = match reading.split_once('@') {
                        // 「「点てる」とも書き」のように、語釈の中で示していることもある
                        Some((reading, forms))
                            if !listed && (forms.is_empty() || rest.contains(key.as_str())) =>
                        {
                            format!("{reading}\t{rest}")
                        }
                        Some((reading, _)) if names_form(line, &key) => {
                            format!("{reading}\t{rest}")
                        }
                        Some(_) => continue,
                        None => line.to_string(),
                    };
                    if !moved.contains(&line) {
                        moved.push(line);
                    }
                }
            }
        }
        let mut merged_lines: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
        merged_lines.extend(moved);
        merged_lines.dedup();
        truncate_senses(&mut merged_lines, MAX_SENSES);
        drop_orphan_extras(&mut merged_lines);
        let merged = merged_lines.join("\n");
        if merged.is_empty() {
            entries.remove(&key);
        } else {
            entries.insert(key, merged);
        }
    }
    for value in entries.values_mut() {
        if value.lines().filter(|line| !is_extra_line(line)).count() > MAX_SENSES {
            let mut lines: Vec<String> = value.lines().map(str::to_string).collect();
            truncate_senses(&mut lines, MAX_SENSES);
            *value = lines.join("\n");
        }
    }
}

/// 読みの項目の語義 `line` の読み（`かく@書く`）が、漢字表記 `form` を示しているか。
fn names_form(line: &str, form: &str) -> bool {
    let reading = line.split('\t').next().unwrap_or_default();
    let forms = reading.split_once('@').map_or("", |(_, forms)| forms);
    // 見出しは、送り仮名を省いて漢字だけで示すことがある（`越` → `越える`）
    forms.split(',').any(|candidate| {
        !candidate.is_empty()
            && form.strip_prefix(candidate).is_some_and(|rest| {
                rest.is_empty() || candidate.chars().all(is_kanji) && kana_reading(rest).is_some()
            })
    })
}

/// `==見出し==` の行を、（階層, 見出し）に分ける。
fn heading(line: &str) -> Option<(usize, &str)> {
    let leading = line.bytes().take_while(|&b| b == b'=').count();
    let trailing = line.bytes().rev().take_while(|&b| b == b'=').count();
    if leading < 2 || trailing < 2 || leading + trailing >= line.len() {
        return None;
    }
    let level = leading.min(trailing);
    Some((level, line[level..line.len() - level].trim()))
}

fn is_japanese(text: &str) -> bool {
    let text = text.replace(' ', "").to_ascii_lowercase();
    text == "{{l|ja}}" || text == "{{ja}}" || text == "日本語"
}

/// 語釈が「`{{wagokanji of}}` の『読み』の漢字表記」だけのとき、その読みを返す。語釈は読みの項目にある。
pub fn kanji_form_of(value: &str) -> Vec<&str> {
    value
        .lines()
        .filter_map(|line| {
            let gloss = line.splitn(3, '\t').nth(2)?;
            gloss.strip_prefix('「')?.strip_suffix("」の漢字表記")
        })
        .collect()
}

/// 品詞の見出しなら、日本語の品詞名を返す。語源・発音などの見出しは `None`。
fn pos_of(text: &str) -> Option<String> {
    // `{{verb}}：書く・描く`・`{{verb}}:聞/聴/訊` の「：」以降は、漢字表記の案内
    let text = text.split(['：', ':']).next()?;
    let mut names = Vec::new();
    for part in text.split(['・', '･']) {
        let part = part.trim().trim_end_matches(|c: char| c.is_ascii_digit());
        let name = match part
            .strip_prefix("{{")
            .and_then(|rest| rest.strip_suffix("}}"))
        {
            Some(template) => template_pos(template.split('|').next()?.trim())?,
            None => match plain_pos(part) {
                Some(name) => name,
                // `{{verb}}・越、超` の「・」以降は、漢字表記の案内
                None if !names.is_empty() && part.chars().next().is_some_and(is_kanji) => break,
                None => return None,
            },
        };
        names.push(name);
    }
    (!names.is_empty()).then(|| names.join("・"))
}

fn template_pos(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "noun" => "名詞",
        "verb" => "動詞",
        "adjective" => "形容詞",
        "adjectivenoun" => "形容動詞",
        "adverb" | "adv" => "副詞",
        "name" => "固有名詞",
        "suffix" => "接尾辞",
        "prefix" => "接頭辞",
        "pronoun" => "代名詞",
        "idiom" => "慣用句",
        "abbr" => "略語",
        "interjection" => "感動詞",
        "conjunction" => "接続詞",
        "particle" => "助詞",
        "auxverb" => "助動詞",
        "counter" => "助数詞",
        "numeral" => "数詞",
        "adnominal" => "連体詞",
        "proverb" => "ことわざ",
        "phrase" | "colloc" => "連語",
        // 読みの項目への案内（`{{wagokanji of}}`）だけの項目。語釈は読みの項目から移す
        "wago" | "wagokanji" => "和語",
        _ => return None,
    })
}

fn plain_pos(text: &str) -> Option<&'static str> {
    const WORDS: [&str; 21] = [
        "名詞",
        "動詞",
        "形容詞",
        "形容動詞",
        "副詞",
        "感動詞",
        "接続詞",
        "助詞",
        "助動詞",
        "連体詞",
        "代名詞",
        "固有名詞",
        "接頭辞",
        "接尾辞",
        "造語成分",
        "慣用句",
        "連語",
        "ことわざ",
        "略語",
        "数詞",
        "助数詞",
    ];
    match text {
        "人称代名詞" => return Some("代名詞"),
        "依存名詞" => return Some("名詞"),
        "サ変動詞" => return Some("動詞"),
        "人名" => return Some("固有名詞"),
        "成句" => return Some("慣用句"),
        _ => {}
    }
    WORDS.iter().copied().find(|word| *word == text)
}

/// 文にあると、載せていない部分（下の表・後ろの節）を指す文だと見る言葉。Wikipedia の導入と Wiktionary の語義で使う。
pub(crate) const POINTS_ELSEWHERE: [&str; 7] = [
    "下記",
    "上記",
    "後述",
    "以下の",
    "以下に",
    "次の通り",
    "次のとおり",
];

/// 載せていない部分を指す文か。
pub(crate) fn points_elsewhere(sentence: &str) -> bool {
    POINTS_ELSEWHERE.iter().any(|word| sentence.contains(word))
}

/// Wiktionary の語義で、載せていない部分（語源・関連語・訳語の節）を指す文か。
/// `以下、` は Wikipedia では略称の断り（`（以下、NHK）`）に多いので、Wiktionary の語義でだけ見る。
fn sense_points_elsewhere(sentence: &str) -> bool {
    points_elsewhere(sentence) || sentence.contains("以下、")
}

/// 語釈の 1 行を、読める文字だけにして整え、長さをそろえる。
fn clean(text: &str) -> String {
    shorten(&drop_pointing_sentences(&plain(text)))
}

/// 2 文目以降で、載せていない部分を指す文に当たったら、そこから後ろを落とす（最初の文は残す）。
fn drop_pointing_sentences(text: &str) -> String {
    let Some(end) = text.find('。') else {
        return text.to_string();
    };
    let mut kept = end + '。'.len_utf8();
    for sentence in text[kept..].split_inclusive('。') {
        if sense_points_elsewhere(sentence) {
            return text[..kept].to_string();
        }
        kept += sentence.len();
    }
    text.to_string()
}

/// wikitext の 1 行を、読める文字だけにして整える。
pub(crate) fn plain(text: &str) -> String {
    let rendered = render(text).replace("'''", "").replace("''", "");
    let joined = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
    joined
        .replace("（）", "")
        .replace("()", "")
        .trim_end_matches(['→', ' '])
        .trim()
        .to_string()
}

/// 長すぎる語釈を「…」で切る。
pub(crate) fn shorten(text: &str) -> String {
    shorten_to(text, MAX_GLOSS_CHARS)
}

/// `max` 文字を超える文章を「…」で切る。
pub(crate) fn shorten_to(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// リンク・テンプレート・タグを読める文字に直す。
pub(crate) fn render(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("{{") {
            if let Some((inner, after)) = split_balanced(after, "{{", "}}") {
                out.push_str(&template(inner));
                rest = after;
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("[[") {
            if let Some((inner, after)) = split_balanced(after, "[[", "]]") {
                out.push_str(&link(inner));
                rest = after;
                continue;
            }
        } else if rest.starts_with("[http://") || rest.starts_with("[https://") {
            // 外部リンク `[URL 表示]` は、表示の文字だけにする（表示の無い `[URL]` は捨てる）
            if let Some(end) = rest.find(']') {
                if let Some((_, label)) = rest[1..end].split_once(' ') {
                    out.push_str(label.trim());
                }
                rest = &rest[end + 1..];
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("<!--") {
            if let Some(end) = after.find("-->") {
                rest = &after[end + 3..];
                continue;
            }
        } else if rest.starts_with("<ref") || rest.starts_with("<math") {
            // 注（`<ref>…</ref>` と `<ref name=… />`）と数式は、中身ごと捨てる
            let closing = if rest.starts_with("<ref") {
                "</ref>"
            } else {
                "</math>"
            };
            if let Some(tag_end) = rest.find('>') {
                if rest[..tag_end].ends_with('/') {
                    rest = &rest[tag_end + 1..];
                    continue;
                }
                if let Some(end) = rest.find(closing) {
                    rest = &rest[end + closing.len()..];
                    continue;
                }
                // 閉じていないときは、タグだけを捨てる
                rest = &rest[tag_end + 1..];
                continue;
            }
        } else if c == '&' {
            if let Some((text, after)) = entity(rest) {
                out.push_str(text);
                rest = after;
                continue;
            }
        } else if c == '<' {
            // そのほかのタグは、タグだけを捨てて中身を残す
            if let Some(end) = rest.find('>').filter(|&end| end < 200) {
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// 先頭の `&名前;` を文字に直す。知らない名前は捨てる（`&` で始まらない・`;` が近くに無いときは `None`）。
fn entity(rest: &str) -> Option<(&'static str, &str)> {
    let end = rest.find(';').filter(|&end| (2..=10).contains(&end))?;
    let name = &rest[1..end];
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#') {
        return None;
    }
    let text = match name {
        "nbsp" => " ",
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "rarr" => "→",
        "larr" => "←",
        "harr" => "↔",
        "minus" => "−",
        "times" => "×",
        "hellip" => "…",
        "middot" | "bull" => "・",
        "lang" => "〈",
        "rang" => "〉",
        "deg" => "°",
        "plusmn" => "±",
        "ne" => "≠",
        "le" => "≤",
        "ge" => "≥",
        "infin" => "∞",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "mu" => "μ",
        "nu" => "ν",
        "pi" => "π",
        "sigma" => "σ",
        "tau" => "τ",
        "phi" => "φ",
        "omega" => "ω",
        "uml" => "¨",
        _ => "",
    };
    Some((text, &rest[end + 1..]))
}

/// `open` の直後から始まる `s` で、対応する `close` までの中身と、その後ろを返す（入れ子を数える）。
pub(crate) fn split_balanced<'a>(
    s: &'a str,
    open: &str,
    close: &str,
) -> Option<(&'a str, &'a str)> {
    let bytes = s.as_bytes();
    let mut depth = 1usize;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(open.as_bytes()) {
            depth += 1;
            i += open.len();
        } else if bytes[i..].starts_with(close.as_bytes()) {
            depth -= 1;
            if depth == 0 {
                return Some((&s[..i], &s[i + close.len()..]));
            }
            i += close.len();
        } else {
            i += 1;
        }
    }
    None
}

/// `[[対象]]`・`[[対象|表示]]` の表示を返す。カテゴリとファイルは捨てる。
fn link(inner: &str) -> String {
    // `[[:Category:X]]`・`[[:File:X]]` は、カテゴリやファイルへの（貼り付けない）リンク
    let inner = inner.strip_prefix(':').unwrap_or(inner);
    let lower = inner.to_ascii_lowercase();
    const SKIPPED: [&str; 6] = [
        "category:",
        "カテゴリ:",
        "file:",
        "ファイル:",
        "image:",
        "画像:",
    ];
    if SKIPPED.iter().any(|prefix| lower.starts_with(prefix)) {
        return String::new();
    }
    match split_top(inner).as_slice() {
        [target] => render(target),
        [_, display, ..] => render(display),
        [] => String::new(),
    }
}

/// 入れ子の外にある `|` で分ける。
fn split_top(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let (mut depth, mut start, mut i) = (0i32, 0, 0);
    let mut parts = Vec::new();
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"{{") || rest.starts_with(b"[[") {
            depth += 1;
            i += 2;
        } else if rest.starts_with(b"}}") || rest.starts_with(b"]]") {
            depth -= 1;
            i += 2;
        } else {
            if bytes[i] == b'|' && depth == 0 {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            i += 1;
        }
    }
    parts.push(&s[start..]);
    parts
}

/// `名前=値` の形の引数か。
fn is_named(arg: &str) -> bool {
    arg.split_once('=').is_some_and(|(key, _)| {
        let key = key.trim();
        !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// テンプレートの中身（`名前|引数|…`）を読める文字に直す。分からないテンプレートは捨てる。
fn template(inner: &str) -> String {
    let parts = split_top(inner);
    let name = parts[0].trim().to_lowercase().replace('_', " ");
    let args: Vec<&str> = parts[1..]
        .iter()
        .copied()
        .filter(|arg| !is_named(arg))
        .collect();
    let arg = |index: usize| args.get(index).map(|arg| render(arg)).unwrap_or_default();
    let labelled = |skip: usize, separator: &str, label: fn(&str) -> Option<String>| {
        let labels: Vec<String> = args
            .iter()
            .skip(skip)
            .filter_map(|arg| label(render(arg).trim()))
            .collect();
        if labels.is_empty() {
            String::new()
        } else {
            format!("（{}）", labels.join(separator))
        }
    };
    match name.as_str() {
        "context" | "用語" | "cx" => labelled(0, "・", context_label),
        "label" | "lb" => labelled(1, "・", context_label),
        "タグ" | "tag" => labelled(1, "・", |text| Some(text.to_string())),
        "q" | "qualifier" | "i" => labelled(0, "、", |text| Some(text.to_string())),
        "ふりがな" | "ruby" | "rubi" | "ふ" => arg(0),
        "おくりがな" => arg(0) + &arg(1),
        "おくりがな2" => arg(0) + &arg(2),
        "w" => {
            if args.len() >= 2 {
                arg(1)
            } else {
                arg(0)
            }
        }
        "l" | "ll" | "m" | "mention" | "l-self" => arg(1),
        "wagokanji of" => format!("「{}」の漢字表記", arg(0)),
        _ => String::new(),
    }
}

/// `{{context}}` の分野の名前。英語の符号は日本語にし、知らないものは捨てる。
fn context_label(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if !text.is_ascii() {
        return Some(text.to_string());
    }
    let label = match text.to_ascii_lowercase().as_str() {
        "computing" => "コンピュータ",
        "slang" => "俗語",
        "dated" => "古風",
        "abbreviation" => "略語",
        "legal" => "法律",
        "music" => "音楽",
        "color" => "色",
        "cuisine" => "料理",
        "education" => "教育",
        "beverage" => "飲料",
        "politics" => "政治",
        "time" => "時間",
        "meteorology" => "気象",
        "religion" => "宗教",
        "buddhism" => "仏教",
        "mathematics" => "数学",
        "medicine" => "医学",
        "biology" => "生物",
        "botany" => "植物",
        "zoology" => "動物",
        "linguistics" => "言語学",
        "physics" => "物理学",
        "chemistry" => "化学",
        "sports" => "スポーツ",
        "military" => "軍事",
        "economics" => "経済",
        "finance" => "金融",
        "anatomy" => "解剖学",
        "geography" => "地理",
        "astronomy" => "天文",
        "architecture" => "建築",
        "food" => "食べ物",
        "fashion" => "服飾",
        "colloquial" => "口語",
        "literary" => "文語",
        "honorific" => "尊敬語",
        "humble" => "謙譲語",
        "polite" => "丁寧語",
        "obsolete" => "廃語",
        "archaic" => "古語",
        "derogatory" => "蔑称",
        "euphemistic" => "婉曲",
        _ => return None,
    };
    Some(label.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_japanese_senses_under_part_of_speech() {
        let text = "{{kana-DEFAULTSORT|じしょ}}\n=={{L|ja}}==\n{{ja-kanjitab|じ|しょ}}\n==={{pron}}===\n# 発音の行は拾わない\n==={{noun}}===\n{{ja-noun|[[じしょ]]}}\n#{{context|書物|lang=ja}}ある一定の[[言語]]によって、[[意味]]を[[収録]]した[[本]]。\n#{{context|computing|lang=ja}}[[コンピュータ]]で使う{{w|データベース}}{{wp|データベース}}。\n===={{trans}}====\n* [[辞典]]\n==English==\n===Noun===\n# not japanese\n";
        assert_eq!(
            extract("辞書", text).as_deref(),
            Some(
                "じしょ\t名詞\t（書物）ある一定の言語によって、意味を収録した本。\nじしょ\t名詞\t（コンピュータ）コンピュータで使うデータベース。"
            )
        );
    }

    #[test]
    fn ignores_pages_without_japanese_glosses() {
        assert_eq!(extract("word", "==English==\n===Noun===\n# word\n"), None);
        assert_eq!(extract("辞典", "#REDIRECT [[辞書]]\n"), None);
        assert_eq!(
            extract("語", "=={{L|ja}}==\n===={{etym}}====\n# 語源の行\n"),
            None
        );
    }

    #[test]
    fn external_links_keep_only_their_label() {
        assert_eq!(
            clean("茶[http://example.com/a?b=1 の例]をいう[https://example.org/]。[http://x.example 表示 つき]"),
            "茶の例をいう。表示 つき"
        );
        // 閉じていない `[http` は、そのまま
        assert_eq!(clean("[http://x.example"), "[http://x.example");
    }

    #[test]
    fn renders_templates_and_links() {
        assert_eq!(
            clean("{{おくりがな|近|い|ちかい}}[[形態]]で{{おくりがな2|行|おこな|い|おこなう}}"),
            "近い形態で行い"
        );
        assert_eq!(
            clean("{{ふりがな|隅|すみ}}。{{ふりがな|角|かど}}。"),
            "隅。角。"
        );
        assert_eq!(
            clean("{{タグ|ja|他動詞}}（[[酒]]などを）[[のむ|飲む]]。"),
            "（他動詞）（酒などを）飲む。"
        );
        assert_eq!(clean("{{wagokanji of|あさがた}}"), "「あさがた」の漢字表記");
        assert_eq!(
            clean("'''[[台頭]]'''の<ref>注</ref>表記<br/>。"),
            "台頭の表記。"
        );
        assert_eq!(
            clean("{{q|{{おくりがな2|烏|いづ|くんぞ|いずくんぞ}}[[あり|有ら]]むや}} [[皆無]]"),
            "（烏くんぞ有らむや） 皆無"
        );
    }

    #[test]
    fn drops_refs_math_and_decodes_entities() {
        assert_eq!(
            clean("反応<ref>出典{{Cite web|ja|url=x}}</ref>。"),
            "反応。"
        );
        assert_eq!(
            clean("反応<ref name=\"a\" />。<ref>閉じない"),
            "反応。閉じない"
        );
        assert_eq!(clean("式<math>\\frac{a}{b}</math>です"), "式です");
        assert_eq!(
            clean("2H+ &rarr; H2 &amp; &unknown; &quot;x&quot;"),
            "2H+ → H2 & \"x\""
        );
        assert_eq!(clean("a & b &"), "a & b &");
    }

    #[test]
    fn sentences_pointing_to_unshown_sections_are_dropped() {
        // 2 文目以降の、載せていない節を指す文から後ろを落とす
        assert_eq!(
            clean("日本の事実上の[[首都]]。以下、語源・関連語・訳語は本義のもの。"),
            "日本の事実上の首都。"
        );
        assert_eq!(clean("ある語。用法は下記を参照。最後の文。"), "ある語。");
        // 最初の文は、指す言葉を含んでも残す（語義そのものが消えないように）
        assert_eq!(clean("以下のいずれかの意味。"), "以下のいずれかの意味。");
        // 指す言葉の無い 2 文目は残す
        assert_eq!(clean("ある語。別の文。"), "ある語。別の文。");
    }

    #[test]
    fn unknown_contexts_are_dropped() {
        assert_eq!(
            clean("{{context|Roman god|lang=ja}}[[暁]]の女神。"),
            "暁の女神。"
        );
        assert_eq!(
            clean("{{context|短剣道|lang=ja}}決まり手。"),
            "（短剣道）決まり手。"
        );
    }

    #[test]
    fn long_glosses_are_cut() {
        let long = "あ".repeat(MAX_GLOSS_CHARS + 20);
        let cleaned = clean(&long);
        assert_eq!(cleaned.chars().count(), MAX_GLOSS_CHARS + 1);
        assert!(cleaned.ends_with('…'));
    }

    #[test]
    fn part_of_speech_headings() {
        assert_eq!(pos_of("{{noun}}").as_deref(), Some("名詞"));
        assert_eq!(pos_of("{{noun}}2").as_deref(), Some("名詞"));
        assert_eq!(
            pos_of("{{noun}}・{{adjectivenoun}}").as_deref(),
            Some("名詞・形容動詞")
        );
        assert_eq!(pos_of("感動詞").as_deref(), Some("感動詞"));
        assert_eq!(pos_of("{{etym}}"), None);
        assert_eq!(pos_of("脚注"), None);
    }

    #[test]
    fn accepts_the_ja_template_heading_and_drops_label_only_senses() {
        let text = "== {{ja}} ==\n=== {{noun}} ===\n#（とうきょう）\n#{{context|computing|lang=ja}}\n#日本の首都。\n";
        assert_eq!(
            extract("東京", text).as_deref(),
            Some("\t名詞\t日本の首都。")
        );
    }

    #[test]
    fn kanji_forms_take_the_senses_of_the_reading() {
        use std::collections::BTreeMap;
        let mut entries = BTreeMap::from([
            ("はしる".to_string(), "はしる\t動詞\t速く動く。".to_string()),
            (
                "走る".to_string(),
                "はしる\t和語\t「はしる」の漢字表記".to_string(),
            ),
            (
                "奔る".to_string(),
                "いない\t和語\t「いない」の漢字表記".to_string(),
            ),
            (
                "駆る".to_string(),
                "かる\t和語\t「かる」の漢字表記\nかる\t名詞\t馬を走らせる。".to_string(),
            ),
        ]);
        resolve_kanji_forms(&mut entries);
        assert_eq!(entries["走る"], "はしる\t動詞\t速く動く。");
        assert!(!entries.contains_key("奔る"));
        assert_eq!(entries["駆る"], "かる\t名詞\t馬を走らせる。");
        assert_eq!(entries["はしる"], "はしる\t動詞\t速く動く。");
    }

    #[test]
    fn kanji_pages_take_the_reading_from_the_start_of_the_gloss() {
        let text = "=={{L|ja}}==\n==={{noun}}===\n#（スポーツ）野球の用語。\n";
        assert_eq!(
            extract("野球場", text).as_deref(),
            Some("\t名詞\t（スポーツ）野球の用語。")
        );
        let text = "=={{L|ja}}==\n===人称代名詞===\n#（'''[[わたし]]'''、'''[[わたくし]]'''）一人称。\n===造語成分===\n#（シ）個人の。\n#（コンピュータ）機械の。\n";
        assert_eq!(
            extract("私", text).as_deref(),
            Some("わたし,わたくし\t代名詞\t一人称。\nし\t造語成分\t個人の。\n\t造語成分\t（コンピュータ）機械の。")
        );
        // 表記に対して長すぎるかなは、分野とみなして読みにしない
        let text = "=={{L|ja}}==\n==={{noun}}===\n#（コンピュータ）機械の。\n";
        assert_eq!(
            extract("辞書", text).as_deref(),
            Some("\t名詞\t（コンピュータ）機械の。")
        );
    }

    #[test]
    fn kanji_form_pages_point_to_the_reading() {
        let text = "=={{ja}}==\n[[category:{{ja}}|うれしい]]\n===和語の漢字表記===\n'''[[嬉]] しい'''（うれしい）\n#'''[[うれしい]]'''　参照\n";
        assert_eq!(
            extract("嬉しい", text).as_deref(),
            Some("うれしい\t和語\t「うれしい」の漢字表記")
        );
        let text = "=={{ja}}==\n===和語の漢字表記===\n'''[[可]][[愛]]い'''\n#自分よりも幼い者を'''[[かわいい]]'''と思うこと。\n";
        assert_eq!(
            extract("可愛い", text).as_deref(),
            Some("かわいい\t和語\t「かわいい」の漢字表記")
        );
    }

    #[test]
    fn head_template_and_bracketed_readings() {
        let text = "{{kana-DEFAULTSORT|とう}}\n=={{L|ja}}==\n==={{noun}}===\n{{wikipedia}}\n{{head|ja|noun|cat2=地形|sort=しま}}（しま）\n# 海にある陸地。\n==={{suffix}}===\n{{head|ja|suffix|sort=とう}}（とう）\n# しま。\n";
        assert_eq!(
            extract("島", text).as_deref(),
            Some("しま\t名詞\t海にある陸地。\nとう\t接尾辞\tしま。")
        );
        let text = "=={{L|ja}}==\n==={{noun}}===\n{{head|ja|noun}}（しま）\n#【なか、うち】 物の内側。\n#【チュウ】大きくない。\n";
        assert_eq!(
            extract("中", text).as_deref(),
            Some("なか,うち\t名詞\t物の内側。\nちゅう\t名詞\t大きくない。")
        );
    }

    #[test]
    fn headings_with_ascii_colon_and_slash_lists() {
        assert_eq!(pos_of("{{verb}}:聞/聴/訊").as_deref(), Some("動詞"));
        assert_eq!(heading_forms("{{verb}}:聞/聴/訊"), vec!["聞", "聴", "訊"]);
        let text = "=={{L|ja}}==\n==={{verb}}:聞/聴/訊===\n{{ja-verb|[[聞]]く}}\n#（聞く）話を耳に入れる。\n#（聞く・訊く）尋ねる。\n#(にっぽん)別の読み。\n";
        assert_eq!(
            extract("きく", text).as_deref(),
            Some("きく@聞く\t動詞\t話を耳に入れる。\nきく@聞く,訊く\t動詞\t尋ねる。\nきく\t動詞\t(にっぽん)別の読み。")
        );
    }

    #[test]
    fn headings_with_kanji_forms_are_part_of_speech_headings() {
        assert_eq!(pos_of("{{verb}}：書く・描く").as_deref(), Some("動詞"));
        assert_eq!(pos_of("人称代名詞").as_deref(), Some("代名詞"));
        let text = "{{kana-DEFAULTSORT|かく}}\n=={{L|ja}}==\n==={{verb}}：書く・描く===\n{{ja-verb}}\n#（書く）[[文字]]を[[表記]]する。\n#（描く）[[絵]]を[[表現]]する。\n#（書く・描く）[[線]]を引く。\n#すべてに当てはまる。\n";
        let value = extract("かく", text).expect("extracted");
        assert_eq!(
            value,
            "かく@書く\t動詞\t文字を表記する。\nかく@描く\t動詞\t絵を表現する。\nかく@書く,描く\t動詞\t線を引く。\nかく\t動詞\tすべてに当てはまる。"
        );
        // 漢字表記の項目へは、その表記の語義と、表記を限らない語義だけを移す
        use std::collections::BTreeMap;
        let mut entries = BTreeMap::from([
            ("かく".to_string(), value),
            (
                "書く".to_string(),
                "かく\t和語\t「かく」の漢字表記".to_string(),
            ),
            (
                "描く".to_string(),
                "かく\t和語\t「かく」の漢字表記".to_string(),
            ),
        ]);
        resolve_kanji_forms(&mut entries);
        assert_eq!(
            entries["書く"],
            "かく\t動詞\t文字を表記する。\nかく\t動詞\t線を引く。\nかく\t動詞\tすべてに当てはまる。"
        );
        assert_eq!(
            entries["描く"],
            "かく\t動詞\t絵を表現する。\nかく\t動詞\t線を引く。\nかく\t動詞\tすべてに当てはまる。"
        );
    }

    #[test]
    fn senses_belong_to_the_forms_of_their_heading() {
        use std::collections::BTreeMap;
        let kaku = "=={{L|ja}}==\n==={{verb}}：書く・描く===\n{{ja-verb}}【[[書]]く・[[描]]く】\n#（書く）記す。\n==={{verb}}：搔く===\n{{ja-verb}}【[[搔]]く】\n#引っ張る。\n==={{verb}}・欠===\n{{ja-verb|欠く}}\n#足りない。\n";
        let koeru = "=={{L|ja}}==\n==={{verb}}・越、超===\n{{ja-verb|越える|超える}}\n#【越】通り過ぎる。\n#【超、越】上回る。\n==={{verb}}・肥===\n{{ja-verb|肥える}}\n#太る。\n";
        let kakeru = "=={{L|ja}}==\n==={{verb}}===\n\'\'\'{{PAGENAME}}\'\'\'【[[掛]]ける（一般的用字）】\n#（懸ける）取り付ける。\n#使う。\n#渡す。「架ける」とも書く。\n==={{verb}}:賭===\n#差し出す。\n==={{conjunction}}===\n#乗じた結果。\n";
        let pointer = |reading: &str| format!("{reading}\t和語\t「{reading}」の漢字表記");
        let mut entries = BTreeMap::from([
            ("かく".to_string(), extract("かく", kaku).expect("かく")),
            (
                "こえる".to_string(),
                extract("こえる", koeru).expect("こえる"),
            ),
            (
                "かける".to_string(),
                extract("かける", kakeru).expect("かける"),
            ),
        ]);
        for form in ["書く", "描く", "欠く", "掻く"] {
            entries.insert(form.to_string(), pointer("かく"));
        }
        for form in ["越える", "超える", "肥える"] {
            entries.insert(form.to_string(), pointer("こえる"));
        }
        let yakiimo = "=={{L|ja}}==\n==={{noun}}:料理===\n{{ja-noun}}【[[焼]]（き）[[芋]]】\n#焼いた芋。\n==={{noun}}:貝===\n{{ja-noun|芋貝}}\n#貝の一種。\n";
        entries.insert(
            "やきいも".to_string(),
            extract("やきいも", yakiimo).expect("やきいも"),
        );
        for form in ["焼き芋", "焼芋"] {
            entries.insert(form.to_string(), pointer("やきいも"));
        }
        for form in ["掛ける", "懸ける", "賭ける", "翔ける", "架ける"] {
            entries.insert(form.to_string(), pointer("かける"));
        }
        resolve_kanji_forms(&mut entries);
        assert_eq!(entries["書く"], "かく\t動詞\t記す。");
        assert_eq!(entries["欠く"], "かく\t動詞\t足りない。");
        // どの見出しの表記でもない語には、別の語の語釈を出さない
        assert!(!entries.contains_key("描く"));
        assert_eq!(entries["焼き芋"], "やきいも\t名詞\t焼いた芋。");
        assert_eq!(entries["焼芋"], entries["焼き芋"]);
        assert_eq!(
            entries["架ける"],
            "かける\t動詞\t渡す。「架ける」とも書く。\nかける\t接続詞\t乗じた結果。"
        );
        assert_eq!(entries["賭ける"], "かける\t動詞\t差し出す。");
        assert_eq!(
            entries["掛ける"],
            "かける\t動詞\t取り付ける。\nかける\t動詞\t使う。\nかける\t動詞\t渡す。「架ける」とも書く。"
        );
        assert_eq!(entries["懸ける"], "かける\t動詞\t取り付ける。");
        assert_eq!(entries["翔ける"], "かける\t接続詞\t乗じた結果。");
        assert!(!entries.contains_key("掻く"));
        assert_eq!(
            entries["越える"],
            "こえる\t動詞\t通り過ぎる。\nこえる\t動詞\t上回る。"
        );
        assert_eq!(entries["超える"], "こえる\t動詞\t上回る。");
        assert_eq!(entries["肥える"], "こえる\t動詞\t太る。");
    }

    #[test]
    fn homonym_pages_describe_each_word() {
        let text = "=={{ja}}==\n==={{homonym}}===\n{{head|jpn|同音異義}}\n*【[[高名]]】：高い[[評価]]。\n*【[[巧妙]]・[[功名]]】：手柄。\n*【[[光明]]】\n* [[関連語]]\n";
        assert_eq!(
            homonyms("こうみょう", text),
            [
                ("高名", "こうみょう\t名詞\t高い評価。"),
                ("巧妙", "こうみょう\t名詞\t手柄。"),
                ("功名", "こうみょう\t名詞\t手柄。"),
            ]
            .map(|(word, line)| (word.to_string(), line.to_string()))
        );
        assert!(homonyms("高名", text).is_empty());
    }

    #[test]
    fn single_characters_fall_back_to_their_meanings() {
        let text = "==漢字==\n===字源===\n# 字源の行\n===意義===\n# [[鳥]]の鳴き声。\n## 下位の行\n=={{ja}}==\n# 別の行\n";
        assert_eq!(
            character_meanings("哳", text).as_deref(),
            Some("\t漢字\t鳥の鳴き声。")
        );
        assert_eq!(character_meanings("哳哳", text), None);
        assert_eq!(character_meanings("あ", text), None);
    }

    #[test]
    fn reading_comes_from_the_head_template_then_the_title_then_the_sort_key() {
        let page = |head: &str| {
            format!("{{{{kana-DEFAULTSORT|ふぉーる}}}}\n=={{{{L|ja}}}}==\n==={{{{noun}}}}===\n{head}\n#意味です。\n")
        };
        // 見出し語のテンプレート（カタカナはひらがなにする）
        assert_eq!(
            extract("日本", &page("{{ja-noun|[[ニホン]]}}")).as_deref(),
            Some("にほん\t名詞\t意味です。")
        );
        // 見出し語のテンプレートがかなでないときは、ページの読み
        assert_eq!(
            extract("走る", &page("{{ja-verb|[[走]]る}}")).as_deref(),
            Some("ふぉーる\t名詞\t意味です。")
        );
        // 見出しがかななら、その見出し
        assert_eq!(
            extract("ニホン", &page("{{ja-noun|[[にっぽん]]}}")).as_deref(),
            Some("にほん\t名詞\t意味です。")
        );
        // 名前付きの引数は読みに使わない
        assert_eq!(
            extract("日本", &page("{{ja-noun|h=y|[[にっぽん]]}}")).as_deref(),
            Some("にっぽん\t名詞\t意味です。")
        );
    }

    #[test]
    fn subsenses_and_examples_follow_their_sense() {
        let long = "あ".repeat(120);
        let text = format!(
            "=={{{{L|ja}}}}==\n==={{{{verb}}}}===\n{{{{ja-verb|[[走]]る}}}}\n# 人が[[あし|足]]で[[移動]]する。\n#* [[金策]]に'''走る'''。\n#* {{{{ux|de|Der Mann läuft.|その男は走る。}}}}\n#*: 夏目漱石が走った。（夏目漱石『坊っちゃん』）\n#* 三つ目の用例は多すぎる。\n## 速く移動する。\n##  ゆっくり移動する。\n## 三つ目。\n## 四つ目の下位の語義は捨てる。\n# （ラベルだけ）\n#* 捨てた語義には付かない用例です。\n# ある地域を貫く。\n#: 川が'''走る'''。\n#** 入れ子は使わない。\n#* {long}。\n"
        );
        assert_eq!(
            extract("走る", &text).as_deref(),
            Some(
                "\t動詞\t人が足で移動する。\n\t~例\t金策に走る。\n\t~例\t夏目漱石が走った。\n\t~下\t速く移動する。\n\t~下\tゆっくり移動する。\n\t~下\t三つ目。\n\t動詞\tある地域を貫く。\n\t~例\t川が走る。"
            )
        );
    }

    #[test]
    fn citations_are_not_kept_in_examples() {
        // 末尾の `〔…〕`・`（人名「作品名」）`・`（人名『書名』）` を外す
        assert_eq!(
            clean_example("猫が鳴く。〔夏目漱石『こころ』〕").as_deref(),
            Some("猫が鳴く。")
        );
        assert_eq!(
            clean_example("猫が鳴く。（夏目漱石「坊っちゃん」）").as_deref(),
            Some("猫が鳴く。")
        );
        assert_eq!(
            clean_example("猫が鳴く。（夏目漱石『坊っちゃん』）").as_deref(),
            Some("猫が鳴く。")
        );
        assert_eq!(
            clean_example("猫が鳴く。（夏目漱石「坊っちゃん」）〔岩波文庫〕").as_deref(),
            Some("猫が鳴く。")
        );
        // 入れ子の括弧・翻訳者つき・作者の無い作品名の出典も外す
        assert_eq!(
            clean_example("猫が鳴く（『御所桜』（浄瑠璃）〔1737年〕）").as_deref(),
            Some("猫が鳴く")
        );
        assert_eq!(
            clean_example("猫が鳴く。（ドイル、三上訳、大久保ゆう改訳「土色の顔」）").as_deref(),
            Some("猫が鳴く。")
        );
        assert_eq!(
            clean_example("猫が鳴く。（「方丈記」）").as_deref(),
            Some("猫が鳴く。")
        );
        // 出所の書き方が残るもの・年と出所だけの行は使わない（年で始まる本文は使う）
        assert_eq!(clean_example("猫が鳴く。https://example.com/a"), None);
        assert_eq!(clean_example("猫が鳴く。ISBN 9784532193867"), None);
        assert_eq!(clean_example("1959年、伊藤よし子、第33回国会衆議院"), None);
        assert_eq!(
            clean_example("2001年、犬は、人を噛んだ。").as_deref(),
            Some("2001年、犬は、人を噛んだ。")
        );
        // 括りの入れ子のある作品名と、「も」などを含む作者名
        assert_eq!(
            clean_example("猫が鳴く。（羽仁もと子「最も楽しい「事業」」）").as_deref(),
            Some("猫が鳴く。")
        );
        // 出典ではない括弧は残す
        assert_eq!(
            clean_example("彼は言った（「行く」と）。").as_deref(),
            Some("彼は言った（「行く」と）。")
        );
        // 出典だけの行は用例にしない。本文は次の `#*:` の行にある
        assert_eq!(clean_example("1906年、伊藤左千夫「野菊の墓」"), None);
        assert_eq!(clean_example("1906年、夏目漱石『坊っちゃん』"), None);
        let text = "=={{L|ja}}==\n==={{noun}}===\n# 猫が[[鳴く]]。\n#* 1906年、[[伊藤左千夫]]「[[野菊の墓]]」<ref>青空文庫</ref>\n#*: 猫が鳴く声がする。\n#* 猫が鳴いた。〔伊藤左千夫『野菊の墓』〕\n";
        assert_eq!(
            extract("猫", text).as_deref(),
            Some("\t名詞\t猫が鳴く。\n\t~例\t猫が鳴く声がする。\n\t~例\t猫が鳴いた。")
        );
    }

    #[test]
    fn synonyms_and_etymology_describe_the_whole_word() {
        let text = "{{kana-DEFAULTSORT|じしょ}}\n=={{L|ja}}==\n==={{etym}}===\n{{etyl|en|ja}} {{m|en|dictionary}}\n江戸時代に[[字引]]から変わった語。\n==={{noun}}===\n{{ja-noun|[[じしょ]]}}\n# 言葉を集めた[[本]]。\n====類義語====\n語義1: 〈本〉\n* [[辞典]]、[[字引き]]、{{qualifier|尊敬語}} [[字典]]\n* [[辞典]]\n===={{related}}====\n* [[あるく]]\n* {{synonym}}: [[かける]]、[[走行]]する\n==English==\n===Noun===\n# not japanese\n====類義語====\n* [[dictionary]]\n";
        assert_eq!(
            extract("辞書", text).as_deref(),
            Some(
                "じしょ\t名詞\t言葉を集めた本。\nじしょ\t~類\t辞典、字引き、字典\nじしょ\t~類\tかける、走行する\nじしょ\t~源\t江戸時代に字引から変わった語。"
            )
        );
        // かな以外だけの語源・語義の無い項目の類義語は使わない
        let text = "=={{L|ja}}==\n==={{etym}}===\n{{borrowed|ja|en|fencing}}\n==={{noun}}===\n#意味です。\n";
        assert_eq!(extract("語", text).as_deref(), Some("\t名詞\t意味です。"));
        let text = "=={{L|ja}}==\n====類義語====\n* [[辞典]]\n";
        assert_eq!(extract("語", text), None);
    }

    #[test]
    fn long_etymology_is_cut_at_a_sentence() {
        let line = format!("{}。", "あ".repeat(99));
        let text = format!(
            "=={{{{L|ja}}}}==\n==={{{{etym}}}}===\n{line}{line}{line}{line}\n==={{{{noun}}}}===\n#意味です。\n"
        );
        let value = extract("語", &text).expect("extracted");
        let etymology = value.lines().last().expect("row");
        assert!(etymology.starts_with("\t~源\t"));
        // 400 文字の 4 文は、300 文字以内の最後の文（3 文目）で切る
        assert_eq!(etymology.chars().count(), "\t~源\t".chars().count() + 300);
        assert!(etymology.ends_with('。'));
    }

    #[test]
    fn truncation_keeps_the_extras_of_kept_senses_and_the_word_notes() {
        let mut lines: Vec<String> = Vec::new();
        for number in 0..25 {
            lines.push(format!("\t名詞\t語義{number}。"));
            lines.push(format!("\t~例\t用例{number}。"));
        }
        lines.push("\t~類\t類義語".to_string());
        lines.push("\t~源\t語源。".to_string());
        truncate_senses(&mut lines, MAX_SENSES);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("\t名詞\t"))
                .count(),
            MAX_SENSES
        );
        assert!(lines.contains(&format!("\t~例\t用例{}。", MAX_SENSES - 1)));
        assert!(!lines.contains(&format!("\t~例\t用例{MAX_SENSES}。")));
        assert!(lines.ends_with(&["\t~類\t類義語".to_string(), "\t~源\t語源。".to_string()]));
    }

    #[test]
    fn extras_move_with_their_senses_to_the_kanji_form() {
        use std::collections::BTreeMap;
        let mut entries = BTreeMap::from([
            (
                "はしる".to_string(),
                "はしる\t動詞\t速く動く。\nはしる\t~例\t犬が走る。\nはしる\t~類\tかける"
                    .to_string(),
            ),
            (
                "走る".to_string(),
                "はしる\t和語\t「はしる」の漢字表記".to_string(),
            ),
        ]);
        resolve_kanji_forms(&mut entries);
        assert_eq!(entries["走る"], entries["はしる"]);
    }

    #[test]
    fn guide_rows_take_their_extras_with_them() {
        use std::collections::BTreeMap;
        // 案内の行（と、それに付いた用例・類義語）だけの項目は、消える
        let mut entries = BTreeMap::from([(
            "下手".to_string(),
            "したて\t和語\t「したて」の漢字表記\nしたて\t~例\t下手に出る。\nしたて\t~下\t下位。\nしたて\t~類\t下方".to_string(),
        )]);
        resolve_kanji_forms(&mut entries);
        assert!(!entries.contains_key("下手"));
        // 案内の行の前の語義の用例は残り、案内の行の後ろの用例は付け替わらない
        let mut entries = BTreeMap::from([
            (
                "ひとつき".to_string(),
                "ひとつき\t名詞\t1 か月。\nひとつき\t~例\t一月かかる。".to_string(),
            ),
            (
                "一月".to_string(),
                "ひとつき\t名詞\t語義。\nひとつき\t~例\t前の用例。\nひとつき\t和語\t「ひとつき」の漢字表記\nひとつき\t~例\t案内の用例。".to_string(),
            ),
        ]);
        resolve_kanji_forms(&mut entries);
        let value = &entries["一月"];
        assert!(value.contains("前の用例。"));
        assert!(!value.contains("案内の用例。"));
        assert!(!value.contains("漢字表記"));
    }

    #[test]
    fn extras_without_a_sense_are_dropped() {
        let mut lines: Vec<String> = [
            "\t~下\t語義の前の下位。",
            "\t~例\t語義の前の用例。",
            "\t名詞\t語義。",
            "\t~例\t用例。",
            "\t~類\t類義語",
            "\t~例\t類義語の後の用例は付く先が無い。",
            "べつ\t~類\t読みの違う類義語",
            "\t~源\t語源。",
        ]
        .iter()
        .map(|line| (*line).to_string())
        .collect();
        drop_orphan_extras(&mut lines);
        assert_eq!(
            lines,
            [
                "\t名詞\t語義。",
                "\t~例\t用例。",
                "\t~類\t類義語",
                "\t~源\t語源。"
            ]
        );
    }

    #[test]
    fn broken_markup_does_not_panic() {
        for text in [
            "{{",
            "[[",
            "{{a|[[b}}",
            "<ref",
            "<",
            "{{a}}}}",
            "]]}}",
            "==",
        ] {
            let _ = clean(text);
            let _ = extract(
                "x",
                &format!("=={{{{L|ja}}}}==\n==={{{{noun}}}}===\n#{text}\n"),
            );
        }
    }
}
