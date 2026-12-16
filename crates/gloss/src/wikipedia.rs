//! Wikipedia 日本語版の記事の書き出し（`'''東芝'''（とうしば）は、日本の…である。`）から、語釈を取り出す。

use crate::wikitext::{kana_reading, plain, shorten, split_balanced};

/// 記事の最初の文から作る `読み<TAB>名詞<TAB>語釈` の行。書き出しが無い・曖昧さ回避のページは `None`。
pub fn extract(title: &str, wikitext: &str) -> Option<String> {
    let lower = wikitext.to_lowercase();
    if ["曖昧さ回避}}", "曖昧さ回避|", "{{aimai", "{{disambig"]
        .iter()
        .any(|mark| lower.contains(mark))
    {
        return None;
    }
    let line = plain(&readings_in_parens(lead(wikitext)?));
    let sentence = first_sentence(&line);
    let (reading, gloss) = split_subject(sentence);
    let gloss = gloss.trim();
    if gloss.chars().count() < 4
        || !gloss.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
        || !is_whole_sentence(gloss)
    {
        return None;
    }
    let reading = kana_reading(title).or(reading).unwrap_or_default();
    Some(format!("{reading}\t名詞\t{}", shorten(gloss)))
}

/// 途中で切れたり、書式の記号が残ったりしていない 1 文か（複数行にまたがる脚注の手前までなどは使わない）。
fn is_whole_sentence(gloss: &str) -> bool {
    let count = |mark: char| gloss.matches(mark).count();
    gloss.ends_with('。')
        && !gloss.starts_with(['は', 'の', '、', '。', '）', '・'])
        && !gloss.contains(['{', '}', '[', ']', '<', '>', '|'])
        && count('（') == count('）')
        && count('「') == count('」')
}

/// 記事の先頭の表・画像・テンプレートを飛ばした、本文の最初の行。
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
    (!line.starts_with(['=', '#', '*', '|', '<'])).then_some(line)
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

/// `{{読み仮名|'''東京'''|とうきょう}}` を `'''東京'''（とうきょう）` に直す。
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

/// 括弧の外の最初の「。」まで。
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

/// `東芝（とうしば、英: …）は、日本の…` を、読みと「は」の後ろに分ける。主語が見つからないときは文のまま。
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
                // 「は」が題の一部（はと・はちみつ）のときは、読点か括弧の直後の「は」まで進む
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

/// 括弧の中（`とうしば、英: Toshiba`）の最初の部分が、かなならその読み。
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
            Some("とうしば\t名詞\t日本の電機（重電）メーカーである。")
        );
        let page = "{{読み仮名|'''池坊'''|いけのぼう}}は[[華道]]の[[家元]]。";
        assert_eq!(
            extract("池坊", page).as_deref(),
            Some("いけのぼう\t名詞\t華道の家元。")
        );
        // 題の中の「は」で切らない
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
            ),
            None
        );
    }
}
