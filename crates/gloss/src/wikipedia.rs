//! Wikipedia 日本語版の記事の書き出し（`'''東芝'''（とうしば）は、日本の…である。`）から、語釈を取り出す。
//!
//! 取り出すのは、最初の見出しより前の本文（導入の段落）。完結した文の単位で、`MAX_LEAD_CHARS` 文字を超えない範囲まで。

use crate::wikitext::{kana_reading, plain, render, shorten_to, split_balanced};

/// 導入の文章に残す文字数。超える分は、文の区切りで落とす（最初の文は、これより長くても残して「…」で切る）。
const MAX_LEAD_CHARS: usize = 900;

/// 文にあると、載せていない部分（下の表・後ろの節）を指す文だと見る言葉。2 文目以降ならそこで止め、最初の文なら語釈にしない。
const POINTS_ELSEWHERE: [&str; 7] = [
    "下記",
    "上記",
    "後述",
    "以下の",
    "以下に",
    "次の通り",
    "次のとおり",
];

/// 記事の導入の段落から作る `読み<TAB>名詞<TAB>語釈` の行。書き出しが無い・曖昧さ回避のページは `None`。
pub fn extract(title: &str, wikitext: &str) -> Option<String> {
    extract_with_length(title, wikitext).map(|(value, _)| value)
}

/// `extract` と、文字数で切る前の導入の長さ（上限を決めるための統計に使う）。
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
    // 最初の文が、載せていない一覧・表を指すだけ（`以下のいずれかを指す。`）なら、語釈にならない
    if POINTS_ELSEWHERE.iter().any(|word| gloss.contains(word)) {
        return None;
    }
    let reading = kana_reading(title).or(reading).unwrap_or_default();
    // 最初の文に続く、完結した文を足せるだけ足す。壊れた文に当たったら、そこで止める
    let mut body = shorten_to(gloss, MAX_LEAD_CHARS);
    let mut total = gloss.chars().count();
    let mut rest = &text[sentence.len()..];
    let mut full = true;
    while !rest.is_empty() {
        let next = first_sentence(rest);
        rest = &rest[next.len()..];
        let next = next.trim();
        // 載せていない部分（表・節）を指す文で止める
        if !is_whole_sentence(next)
            || next.chars().count() < 4
            || POINTS_ELSEWHERE.iter().any(|word| next.contains(word))
        {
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

/// 導入の本文（最初の見出しまで）を、リンクやテンプレートを文字に直した 1 本の文章にする。表・箇条書きの行は使わない。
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

/// 文中の URL（`http://…`・`https://…`。ASCII の文字が続く間）を落とす。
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
        // 前が空白なら、後ろの空白も落として、空白を重ねない
        if out.ends_with(' ') {
            rest = rest.trim_start_matches(' ');
        }
    }
    out + rest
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

/// 記事の先頭の表・画像・テンプレートを飛ばした、本文の最初の行から後ろ。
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
            Some("とうしば\t名詞\t日本の電機（重電）メーカーである。2文目。")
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
        // 複数行にまたがる脚注のテンプレートは、まるごと捨てる
        assert_eq!(
            extract(
                "鎹",
                "'''鎹'''は、金属製の釘をいう{{Cite web|和書\n|title=釘}}。"
            )
            .as_deref(),
            Some("\t名詞\t金属製の釘をいう。")
        );
        // 閉じていないテンプレートは、書き出しにしない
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
        // 導入の途中の、壊れた文（閉じていない括弧）から後ろは使わない
        let page = "'''東芝'''は、日本の企業である。次の文（括弧が閉じない。最後の文。\n";
        assert_eq!(
            extract("東芝", page).as_deref(),
            Some("\t名詞\t日本の企業である。")
        );
    }

    #[test]
    fn lead_noise_is_dropped() {
        // カテゴリへのリンクと裸の URL は残さない
        let page = "'''映画'''は、[[:Category:中国映画]]を含む古い分野である。詳しくは http://example.com/a?b=1 を見よ。\n";
        assert_eq!(
            extract("映画", page).as_deref(),
            Some("\t名詞\tを含む古い分野である。詳しくは を見よ。")
        );
        // 載せていない部分を指す 2 文目以降で止める
        let page = "'''語'''は、日本の町である。人口は下記の表のとおり。最後の文。\n";
        assert_eq!(
            extract("語", page).as_deref(),
            Some("\t名詞\t日本の町である。")
        );
        // 最初の文が一覧を指すだけなら、語釈にしない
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
        // 900 文字を超えない最後の文まで（100 文字の文を 9 つ）。切る前の長さは全部の文の合計
        assert_eq!(gloss.chars().count(), 900);
        assert!(gloss.ends_with('。') && !gloss.contains('…'));
        assert_eq!(length, 100 * 20 + 5);
        // 最初の文が上限より長いときは、「…」で切って 1 文だけ
        let page = format!("'''語'''は、{}。続き。\n", "あ".repeat(1000));
        let value = extract("語", &page).expect("extracted");
        let gloss = value.splitn(3, '\t').nth(2).expect("gloss");
        assert_eq!(gloss.chars().count(), 901);
        assert!(gloss.ends_with('…'));
    }
}
