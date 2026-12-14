//! 記事の冒頭から題名の読みを取り出す。

use unicode_normalization::UnicodeNormalization;

/// 題名の末尾の曖昧さ回避 ` (…)` を除き、NFC にする。
pub fn base_title(title: &str) -> String {
    let base = match title.strip_suffix(')').and_then(|t| t.rfind(" (")) {
        Some(start) if start > 0 => &title[..start],
        _ => title,
    };
    base.nfc().collect()
}

fn is_kana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ゝ' | 'ゞ' | 'ァ'..='ヺ' | 'ー' | 'ヽ' | 'ヾ' | 'ｦ'..='ﾟ')
}

/// 漢字・英数字などを一つも含まない（かなと記号だけ）。
pub fn is_kana_only(surface: &str) -> bool {
    surface.chars().all(|c| is_kana(c) || !c.is_alphanumeric())
}

/// 表記の比較用の鍵（NFKC、小文字、空白なし）。
fn key(text: &str) -> String {
    text.nfkc()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 読みの候補をカタカナにする。かな以外が混じるものは読みではない。
fn katakana_reading(raw: &str) -> Option<String> {
    let mut out = String::new();
    for c in raw.nfc() {
        match c {
            c if c.is_whitespace() => {}
            '・' | '=' | '＝' | '゠' | '\'' => {}
            'ぁ'..='ゖ' => out.push(char::from_u32(c as u32 + 0x60)?),
            'ァ'..='ヺ' | 'ー' => out.push(c),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// XML の実体参照を戻し、コメントと脚注を除く。
pub fn clean(xml_text: &str) -> String {
    let text = xml_text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ");
    let text = remove_between(&text, "<!--", "-->");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("<ref") {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(close) = rest.find('>') else { break };
        if rest[..close].ends_with('/') {
            rest = &rest[close + 1..];
        } else if let Some(end) = rest.find("</ref>") {
            rest = &rest[end + "</ref>".len()..];
        } else {
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn remove_between(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        match rest[start..].find(close) {
            Some(end) => rest = &rest[start + end + close.len()..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// `{{` の直後から始まるテンプレートを、最上位の `|` で分ける。
fn template_parts(body: &str) -> Vec<&str> {
    let bytes = body.as_bytes();
    let mut parts = Vec::new();
    let (mut depth, mut start, mut i) = (0_i32, 0, 0);
    while i < bytes.len() {
        match (bytes[i], bytes.get(i + 1)) {
            (b'{', Some(b'{')) | (b'[', Some(b'[')) => {
                depth += 1;
                i += 2;
                continue;
            }
            (b'}', Some(b'}')) | (b']', Some(b']')) => {
                if depth == 0 {
                    parts.push(&body[start..i]);
                    return parts;
                }
                depth -= 1;
                i += 2;
                continue;
            }
            (b'|', _) if depth == 0 => {
                parts.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    Vec::new()
}

/// リンクと強調の記号を外す。
fn plain(markup: &str) -> String {
    let mut out = String::new();
    let mut rest = markup;
    while let Some(start) = rest.find("[[") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find("]]") else {
            break;
        };
        let inner = &rest[start + 2..start + end];
        out.push_str(inner.rsplit('|').next().unwrap_or(inner));
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out.replace("'''", "").replace("''", "")
}

/// `{{読み仮名|表記|よみ}}` 系。表記が題名と同じものだけ使う。
fn from_template(wanted: &str, lead: &str) -> Option<String> {
    for (start, _) in lead.match_indices("{{") {
        let body = &lead[start + 2..];
        if !(body.trim_start().starts_with("読み仮名")
            || body.trim_start().starts_with("ruby不使用"))
        {
            continue;
        }
        let parts = template_parts(body);
        if parts.len() >= 3 && key(&plain(parts[1])) == wanted {
            let reading = plain(parts[2]);
            if let Some(reading) = katakana_reading(reading.split(['、', ',']).next().unwrap_or(""))
            {
                return Some(reading);
            }
        }
    }
    None
}

/// `'''題名'''（よみ、…）`
fn from_bold(wanted: &str, lead: &str) -> Option<String> {
    let marks: Vec<usize> = lead.match_indices("'''").map(|(i, _)| i).collect();
    for pair in marks.windows(2) {
        let inner = &lead[pair[0] + 3..pair[1]];
        if inner.contains('\n') || key(&plain(inner)) != wanted {
            continue;
        }
        let after = lead[pair[1] + 3..].trim_start_matches(['』', '」', ']', ' ', '　']);
        let Some(mut inside) = after.strip_prefix('（').or_else(|| after.strip_prefix('(')) else {
            continue;
        };
        for label in ["読み：", "よみ：", "読み:", "よみ:"] {
            inside = inside.strip_prefix(label).unwrap_or(inside);
        }
        let end = inside
            .find([
                '、', ',', '，', ';', '；', '）', ')', '。', '|', '[', '<', '{', '\n', '/', '：',
                ':',
            ])
            .unwrap_or(inside.len());
        if let Some(reading) = katakana_reading(&inside[..end]) {
            return Some(reading);
        }
    }
    None
}

/// 冒頭の wikitext（[`clean`] 済み）から、題名（[`base_title`] 済み）の読みを取る。
pub fn extract(base: &str, lead: &str) -> Option<String> {
    let wanted = key(base);
    from_template(&wanted, lead).or_else(|| from_bold(&wanted, lead))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_template_whose_notation_is_the_title() {
        let lead = "{{読み仮名|'''筋交い'''|すじかい}}は建築の部材。";
        assert_eq!(extract("筋交い", lead).as_deref(), Some("スジカイ"));
        let lead = "{{読み仮名_ruby不使用|'''[[東京駅|丸の内]]'''|まるの うち}}";
        assert_eq!(extract("丸の内", lead).as_deref(), Some("マルノウチ"));
        assert_eq!(
            extract("別の語", "{{読み仮名|'''筋交い'''|すじかい}}"),
            None
        );
    }

    #[test]
    fn reads_parenthesis_after_bold_title() {
        let lead = clean(
            "{{Infobox|name=x}}\n'''山田 太郎'''（やまだ たろう、[[1900年]] - ）&lt;ref&gt;a&lt;/ref&gt;は建築家。",
        );
        assert_eq!(extract("山田太郎", &lead).as_deref(), Some("ヤマダタロウ"));
        assert_eq!(
            extract("数寄屋", "'''数寄屋'''（すきや）は").as_deref(),
            Some("スキヤ")
        );
    }

    #[test]
    fn ignores_parenthesis_without_kana() {
        assert_eq!(
            extract("東京駅", "'''東京駅'''（{{lang-en|Tokyo Station}}）は"),
            None
        );
        assert_eq!(extract("東京駅", "'''東京駅'''（英: Tokyo）は"), None);
    }

    #[test]
    fn strips_disambiguator_and_detects_kana_only() {
        assert_eq!(base_title("梁 (建築)"), "梁");
        assert!(is_kana_only("ドット・イート！"));
        assert!(!is_kana_only("鋼トラス"));
        assert!(!is_kana_only("RPG"));
    }
}
