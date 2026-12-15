//! Wiktionary 日本語版の wikitext から、日本語の項目の語釈を取り出す。
//!
//! 取り出すのは、日本語の節（`=={{L|ja}}==`）にある品詞の見出しの下の `#` の行だけ。
//! リンクとテンプレートは、読める文字に直す（直せないテンプレートは捨てる）。

/// 1 つの項目に残す語義の数。
const MAX_SENSES: usize = 16;
/// 1 つの読みに残す語義の数（漢字 1 字の項目は、読みごとに語義が並ぶ）。
const MAX_SENSES_PER_READING: usize = 5;
/// 1 つの語義に残す文字数。超えたら「…」で切る。
const MAX_GLOSS_CHARS: usize = 100;

/// 項目の wikitext から、`読み<TAB>品詞<TAB>語釈` の行を並べた文章を作る。日本語の語釈が無ければ `None`。
///
/// 読み（ひらがな）は、品詞の節の見出し語のテンプレート（`{{ja-noun|じしょ}}`）、見出しがかなならその見出し、
/// ページの `{{kana-DEFAULTSORT}}` の順で決める。分からなければ空。漢字の項目で語釈が `（わたし、わたくし）…` と
/// 読みから始まるときは、その読み（`,` 区切り）を語義の読みにして、語釈から外す。
///
/// かな見出しの項目の見出しが `{{verb}}：書く・描く` のとき、語釈が `（書く）…` で始まる語義の読みは `かく@書く` にする
/// （`@` の後は、その語義が表す漢字表記。`resolve_kanji_forms` が、漢字表記の項目へ移すときに使う）。
pub fn extract(title: &str, wikitext: &str) -> Option<String> {
    let page_reading = kana_reading(title).or_else(|| sort_key(wikitext));
    let title_is_kana = kana_reading(title).is_some();
    let mut in_japanese = false;
    let mut pos: Option<String> = None;
    let mut reading = String::new();
    let mut expect_head = false;
    let mut forms: Vec<String> = Vec::new();
    let mut senses: Vec<(String, String, String)> = Vec::new();
    for raw in wikitext.lines() {
        let line = raw.trim();
        if let Some((level, text)) = heading(line) {
            if level == 2 {
                in_japanese = is_japanese(text);
                pos = None;
                forms.clear();
            } else if in_japanese {
                pos = pos_of(text);
                forms = heading_forms(text);
                // `===和語の漢字表記===` だけの項目は、読みの項目への案内（`{{wagokanji of}}` と同じ）
                if pos.is_none() && !title_is_kana && text.trim() == "和語の漢字表記" {
                    if let Some(found) = category_reading(wikitext)
                        .or_else(|| link_reading(line_rest(wikitext, raw)))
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
            reading = page_reading.clone().unwrap_or_default();
            continue;
        }
        let Some(pos) = pos.as_deref().filter(|_| in_japanese) else {
            continue;
        };
        // 品詞の見出しの次の行（間に `{{wikipedia}}` などが入ることもある）は、見出し語のテンプレート
        if expect_head && !line.is_empty() {
            if line.starts_with('#') {
                expect_head = false;
            } else if let Some(found) = head_reading(line).filter(|_| !title_is_kana) {
                reading = found;
                expect_head = false;
            }
        }
        let Some(body) = line.strip_prefix('#') else {
            continue;
        };
        if body.starts_with(['#', '*', ':', ';']) || senses.len() >= MAX_SENSES {
            continue;
        }
        let mut gloss = clean(body);
        let mut sense_reading = reading.clone();
        if !title_is_kana {
            if let Some((readings, rest)) = leading_readings(&gloss, title.chars().count()) {
                sense_reading = readings.join(",");
                gloss = rest;
            }
        } else if let Some((matched, rest)) = leading_forms(&gloss, &forms) {
            sense_reading = format!("{reading}@{}", matched.join(","));
            gloss = rest;
        }
        if gloss.chars().count() < 2
            || is_label_only(&gloss)
            || senses
                .iter()
                .any(|(seen_reading, _, seen)| *seen == gloss && *seen_reading == sense_reading)
            || senses
                .iter()
                .filter(|(seen_reading, _, _)| *seen_reading == sense_reading)
                .count()
                >= MAX_SENSES_PER_READING
        {
            continue;
        }
        senses.push((sense_reading, pos.to_string(), gloss));
    }
    if senses.is_empty() {
        return None;
    }
    let lines: Vec<String> = senses
        .into_iter()
        .map(|(reading, pos, gloss)| format!("{reading}\t{pos}\t{gloss}"))
        .collect();
    Some(lines.join("\n"))
}

/// 品詞の見出し `{{verb}}：書く・描く` の、「：」の後の漢字表記。
fn heading_forms(text: &str) -> Vec<String> {
    text.split_once(['：', ':'])
        .map(|(_, rest)| {
            rest.split(['・', '/', '／'])
                .map(|form| form.trim().to_string())
                .filter(|form| !form.is_empty())
                .collect()
        })
        .unwrap_or_default()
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

/// 語釈が `（書く）…` のように、見出しの漢字表記から始まるとき、その表記と残りの語釈。
fn leading_forms(gloss: &str, forms: &[String]) -> Option<(Vec<String>, String)> {
    let (inner, rest) = leading_paren(gloss)?;
    if rest.is_empty() {
        return None;
    }
    let matched: Vec<String> = inner
        .split(['、', '，', ',', '・'])
        .map(|part| part.trim().to_string())
        .collect();
    matched
        .iter()
        .all(|form| forms.iter().any(|listed| form.starts_with(listed.as_str())))
        .then(|| (matched, rest.to_string()))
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
fn kana_reading(text: &str) -> Option<String> {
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
        let lines: Vec<&str> = value
            .lines()
            .filter(|line| {
                !line
                    .splitn(3, '\t')
                    .nth(2)
                    .is_some_and(|gloss| gloss.ends_with("」の漢字表記"))
            })
            .collect();
        let mut moved: Vec<String> = Vec::new();
        for reading in readings {
            // 読みの項目も漢字表記だけのとき（連鎖）は移さない
            if let Some(source) = entries.get(reading).filter(|v| kanji_form_of(v).is_empty()) {
                for line in source.lines() {
                    if let Some(line) = for_form(line, &key) {
                        if !moved.contains(&line) {
                            moved.push(line);
                        }
                    }
                }
            }
        }
        let mut merged_lines: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
        merged_lines.extend(moved);
        merged_lines.dedup();
        merged_lines.truncate(MAX_SENSES);
        let merged = merged_lines.join("\n");
        if merged.is_empty() {
            entries.remove(&key);
        } else {
            entries.insert(key, merged);
        }
    }
}

/// 読みの項目の語義 `line` を、漢字表記 `form` の項目へ移す。別の表記だけの語義（読みが `かく@描く`）は `None`。
/// 移すときは `@` 以降を外す。
fn for_form(line: &str, form: &str) -> Option<String> {
    let mut fields = line.splitn(3, '\t');
    let reading = fields.next()?;
    let Some((reading, forms)) = reading.split_once('@') else {
        return Some(line.to_string());
    };
    if !forms.split(',').any(|candidate| candidate == form) {
        return None;
    }
    Some(match line.split_once('\t') {
        Some((_, rest)) => format!("{reading}\t{rest}"),
        None => line.to_string(),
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
    for part in text.split('・') {
        let part = part.trim().trim_end_matches(|c: char| c.is_ascii_digit());
        let name = match part
            .strip_prefix("{{")
            .and_then(|rest| rest.strip_suffix("}}"))
        {
            Some(template) => template_pos(template.split('|').next()?.trim())?,
            None => plain_pos(part)?,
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
        "人名" => return Some("固有名詞"),
        "成句" => return Some("慣用句"),
        _ => {}
    }
    WORDS.iter().copied().find(|word| *word == text)
}

/// 語釈の 1 行を、読める文字だけにして整える。
fn clean(text: &str) -> String {
    let rendered = render(text).replace("'''", "").replace("''", "");
    let joined = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
    let joined = joined
        .replace("（）", "")
        .replace("()", "")
        .trim()
        .to_string();
    let mut chars = joined.chars();
    let head: String = chars.by_ref().take(MAX_GLOSS_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// リンク・テンプレート・タグを読める文字に直す。
fn render(input: &str) -> String {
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
fn split_balanced<'a>(s: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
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
        let text = "{{kana-DEFAULTSORT|じしょ}}\n=={{L|ja}}==\n{{ja-kanjitab|じ|しょ}}\n==={{pron}}===\n# 発音の行は拾わない\n==={{noun}}===\n{{ja-noun|[[じしょ]]}}\n#{{context|書物|lang=ja}}ある一定の[[言語]]によって、[[意味]]を[[収録]]した[[本]]。\n#{{context|computing|lang=ja}}[[コンピュータ]]で使う{{w|データベース}}{{wp|データベース}}。\n##下位の行は拾わない\n#*用例の行も拾わない\n===={{synonym}}====\n* [[辞典]]\n==English==\n===Noun===\n# not japanese\n";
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
