use crate::wikitext::{kana_reading, plain, points_elsewhere, render, shorten_to, split_balanced};

const MAX_LEAD_CHARS: usize = 900;

pub fn extract(title: &str, wikitext: &str) -> Option<String> {
    extract_with_length(title, wikitext).map(|(value, _)| value)
}

pub fn extract_with_length(title: &str, wikitext: &str) -> Option<(String, usize)> {
    let lower = wikitext.to_lowercase();
    if ["曖昧さ回避}}", "曖昧さ回避|", "{{aimai", "{{disambig"]
        .iter()
        .any(|mark| lower.contains(mark))
    {
        return None;
    }
    let text = lead_text(lead(wikitext)?);
    let sentence = first_sentence(&text);
    let (reading, gloss) = split_subject(sentence);
    let gloss = gloss.trim();
    if gloss.chars().count() < 4
        || !gloss.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
        || !is_whole_sentence(gloss)
    {
        return None;
    }
    if points_elsewhere(gloss) {
        return None;
    }
    let reading = kana_reading(title).or(reading).unwrap_or_default();
    let mut body = shorten_to(gloss, MAX_LEAD_CHARS);
    let mut total = gloss.chars().count();
    let mut rest = &text[sentence.len()..];
    let mut full = true;
    while !rest.is_empty() {
        let next = first_sentence(rest);
        rest = &rest[next.len()..];
        let next = next.trim();
        if !is_whole_sentence(next) || next.chars().count() < 4 || points_elsewhere(next) {
            break;
        }
        total += next.chars().count();
        if full && total <= MAX_LEAD_CHARS {
            body.push_str(next);
        } else {
            full = false;
        }
    }
    Some((format!("{reading}\t名詞\t{body}"), total))
}

fn lead_text(body: &str) -> String {
    let end = body
        .match_indices('\n')
        .find(|(at, _)| body[at + 1..].starts_with('='))
        .map_or(body.len(), |(at, _)| at);
    let rendered = render(&readings_in_parens(&body[..end]));
    rendered
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with(['|', '!', '{', '}', '*', '#', ':', ';', '<', '=']))
        .map(|line| strip_urls(&plain(line)))
        .collect()
}

fn strip_urls(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        out.push_str(&rest[..at]);
        let url = &rest[at..];
        let end = url
            .find(|c: char| {
                !c.is_ascii() || c.is_ascii_whitespace() || matches!(c, ')' | ']' | '>')
            })
            .unwrap_or(url.len());
        rest = &url[end..];
        if out.ends_with(' ') {
            rest = rest.trim_start_matches(' ');
        }
    }
    out + rest
}

fn is_whole_sentence(gloss: &str) -> bool {
    let count = |mark: char| gloss.matches(mark).count();
    gloss.ends_with('。')
        && !gloss.starts_with(['は', 'の', '、', '。', '）', '・'])
        && !gloss.contains(['{', '}', '[', ']', '<', '>', '|'])
        && count('（') == count('）')
        && count('「') == count('」')
}

fn lead(wikitext: &str) -> Option<&str> {
    let mut rest = wikitext.trim_start();
    loop {
        let after = if let Some(inner) = rest.strip_prefix("{{") {
            if is_reading_template(inner) {
                break;
            }
            split_balanced(inner, "{{", "}}")?.1
        } else if let Some(inner) = rest.strip_prefix("{|") {
            split_balanced(inner, "{|", "|}")?.1
        } else if let Some(inner) = rest.strip_prefix("[[").filter(|inner| is_file(inner)) {
            split_balanced(inner, "[[", "]]")?.1
        } else if let Some(inner) = rest.strip_prefix("<!--") {
            inner.split_once("-->")?.1
        } else if rest.starts_with("__") || rest.starts_with(':') {
            rest.split_once('\n')?.1
        } else {
            break;
        };
        rest = after.trim_start();
    }
    let line = rest.lines().next()?;
    (!line.starts_with(['=', '#', '*', '|', '<'])).then_some(rest)
}

fn is_file(inner: &str) -> bool {
    let lower = inner.to_lowercase();
    ["file:", "image:", "ファイル:", "画像:"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn is_reading_template(inner: &str) -> bool {
    inner.starts_with("読み仮名") || inner.starts_with("読み")
}

fn readings_in_parens(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("{{読み") {
        out.push_str(before);
        let Some((inner, after)) = split_balanced(after, "{{", "}}") else {
            return out;
        };
        let mut fields = inner.split('|').skip(1);
        out.push_str(fields.next().unwrap_or_default());
        if let Some(reading) = fields.next() {
            out.push_str(&format!("（{reading}）"));
        }
        rest = after;
    }
    out + rest
}

fn first_sentence(line: &str) -> &str {
    let mut depth = 0usize;
    for (at, c) in line.char_indices() {
        match c {
            '（' | '(' | '「' | '『' => depth += 1,
            '）' | ')' | '」' | '』' => depth = depth.saturating_sub(1),
            '。' if depth == 0 => return &line[..at + c.len_utf8()],
            _ => {}
        }
    }
    line
}

fn split_subject(sentence: &str) -> (Option<String>, &str) {
    let mut depth = 0usize;
    let mut reading = None;
    let mut inside = None;
    for (at, c) in sentence.char_indices() {
        let next = at + c.len_utf8();
        match c {
            '（' | '(' | '「' | '『' => {
                depth += 1;
                if depth == 1 && matches!(c, '（' | '(') {
                    inside = Some(next);
                }
            }
            '）' | ')' | '」' | '』' => {
                depth = depth.saturating_sub(1);
                if let Some(start) = inside.take_if(|_| depth == 0) {
                    reading = reading.or_else(|| reading_of(&sentence[start..at]));
                }
            }
            'は' if depth == 0 && at > 0 => {
                let rest = &sentence[next..];
                let after_paren = sentence[..at]
                    .trim_end()
                    .ends_with(['）', ')', '」', '』', 'と']);
                if let Some(gloss) = rest.strip_prefix(['、', '，', ',']) {
                    return (reading, gloss);
                }
                if after_paren {
                    return (reading, rest);
                }
            }
            _ => {}
        }
    }
    (reading, sentence)
}

fn reading_of(inner: &str) -> Option<String> {
    let first = inner
        .split(['、', '，', ',', '；', ';', '/', '／'])
        .next()?;
    let joined: String = first
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '・')
        .collect();
    kana_reading(&joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_first_sentence_after_the_subject() {
        let page = "{{Otheruses|企業|駅}}\n{{基礎情報 会社\n|社名 = {{lang|en|X}}\n}}\n[[ファイル:a.jpg|thumb|[[本社]]]]\n'''東芝'''（とうしば、{{Lang-en-short|TOSHIBA}}）は、[[日本]]の[[電機メーカー|電機（重電）メーカー]]である。2文目。\n";
        assert_eq!(
            extract("東芝", page).as_deref(),
            Some("とうしば\t名詞\t日本の電機（重電）メーカーである。2文目。")
        );
        let page = "{{読み仮名|'''池坊'''|いけのぼう}}は[[華道]]の[[家元]]。";
        assert_eq!(
            extract("池坊", page).as_deref(),
            Some("いけのぼう\t名詞\t華道の家元。")
        );
        let page = "'''はちみつ'''とは、ミツバチが集めた蜜のこと。";
        assert_eq!(
            extract("はちみつ", page).as_deref(),
            Some("はちみつ\t名詞\tミツバチが集めた蜜のこと。")
        );
    }

    #[test]
    fn skips_pages_without_a_description() {
        assert_eq!(
            extract("種村", "'''種村'''は、日本の姓。\n{{人名の曖昧さ回避}}"),
            None
        );
        assert_eq!(extract("一覧", "== 見出し ==\n* 項目\n"), None);
        assert_eq!(extract("壊", "{{壊れた"), None);
        assert_eq!(extract("空", ""), None);
        assert_eq!(
            extract(
                "鎹",
                "'''鎹'''は、金属製の釘をいう{{Cite web|和書\n|title=釘}}。"
            )
            .as_deref(),
            Some("\t名詞\t金属製の釘をいう。")
        );
        assert_eq!(
            extract("鎹", "'''鎹'''は、金属製の釘をいう{{Cite web|和書\n"),
            None
        );
    }

    #[test]
    fn takes_the_whole_lead_paragraph_up_to_the_first_heading() {
        let page = "{{基礎情報 会社\n|社名 = X\n}}\n'''東芝'''は、日本の[[電機メーカー]]である。<ref>注</ref>1875年に創業した。\n\n{|\n|表の行\n|}\n* 箇条書き\n本社は東京にある。\n\n== 沿革 ==\n沿革の文は含めない。\n";
        assert_eq!(
            extract("東芝", page).as_deref(),
            Some("\t名詞\t日本の電機メーカーである。1875年に創業した。本社は東京にある。")
        );
        let page = "'''東芝'''は、日本の企業である。次の文（括弧が閉じない。最後の文。\n";
        assert_eq!(
            extract("東芝", page).as_deref(),
            Some("\t名詞\t日本の企業である。")
        );
    }

    #[test]
    fn lead_noise_is_dropped() {
        let page = "'''映画'''は、[[:Category:中国映画]]を含む古い分野である。詳しくは http://example.com/a?b=1 を見よ。\n";
        assert_eq!(
            extract("映画", page).as_deref(),
            Some("\t名詞\tを含む古い分野である。詳しくは を見よ。")
        );
        let page = "'''語'''は、日本の町である。人口は下記の表のとおり。最後の文。\n";
        assert_eq!(
            extract("語", page).as_deref(),
            Some("\t名詞\t日本の町である。")
        );
        assert_eq!(extract("語", "'''語'''は、以下のいずれかを指す。\n"), None);
        let page = "'''語'''は、日本の町である。人口は後述する。最後の文。\n";
        assert_eq!(
            extract("語", page).as_deref(),
            Some("\t名詞\t日本の町である。")
        );
    }

    #[test]
    fn long_leads_are_cut_at_a_sentence_boundary() {
        let sentence = format!("{}。", "あ".repeat(99));
        let page = format!("'''語'''は、{}{}\n", sentence.repeat(20), "最後の文。");
        let (value, length) = extract_with_length("語", &page).expect("extracted");
        let gloss = value.splitn(3, '\t').nth(2).expect("gloss");
        assert_eq!(gloss.chars().count(), 900);
        assert!(gloss.ends_with('。') && !gloss.contains('…'));
        assert_eq!(length, 100 * 20 + 5);
        let page = format!("'''語'''は、{}。続き。\n", "あ".repeat(1000));
        let value = extract("語", &page).expect("extracted");
        let gloss = value.splitn(3, '\t').nth(2).expect("gloss");
        assert_eq!(gloss.chars().count(), 901);
        assert!(gloss.ends_with('…'));
    }
}
