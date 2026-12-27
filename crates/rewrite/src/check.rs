//! 入力と案の検査。否定の反転のような意味の違いは、ここでは見つけられない（自動では置き換えないことで補う）。

use std::collections::BTreeMap;

use shared::rewrite_text::{has_japanese, has_kana, is_japanese, is_rewritable};

use crate::prompt::Style;

fn excluded(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FFFC}' | '\u{FFFD}')
}

/// 言い換えられる入力なら、(前の空白, 本文, 後ろの空白)。
pub fn input(text: &str) -> Option<(&str, &str, &str)> {
    is_rewritable(text).then(|| trimmed(text))
}

/// (前の空白, 本文, 後ろの空白)。
pub(crate) fn trimmed(text: &str) -> (&str, &str, &str) {
    let body = text.trim();
    let start = text.len() - text.trim_start().len();
    let end = start + body.len();
    (&text[..start], body, &text[end..])
}

/// 全体が 1 組の「」で囲まれていれば、その中身。
fn quoted(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('「')?.strip_suffix('」')?;
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '「' => depth += 1,
            '」' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    Some(inner)
}

fn digit(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32),
        _ => None,
    }
}

/// 数字の並びと、その個数（全角は半角にそろえる）。
fn numbers(text: &str) -> BTreeMap<String, usize> {
    let ascii: String = text.chars().map(|c| digit(c).unwrap_or(' ')).collect();
    let mut found = BTreeMap::new();
    for number in ascii.split_whitespace() {
        *found.entry(number.to_string()).or_insert(0) += 1;
    }
    found
}

/// 英字の無い語のうち、IP アドレス・電話番号・版番号のような長い並び（数字だけの組が「.」か「-」で 3 つ以上）。
/// 時刻（10:30）・日付（12/26、2026/12/26、2026-12-26）・範囲（5-6）は「10時30分」のように言い換えられるので
/// 含めない（数字そのものは `numbers` が守る）。
fn numeric_address(token: &str) -> bool {
    let groups: Vec<&str> = token.trim_start_matches('+').split(['.', '-']).collect();
    let digits = |group: &&str| !group.is_empty() && group.bytes().all(|b| b.is_ascii_digit());
    let date = matches!(groups[..], [year, month, day]
        if year.len() == 4 && month.len() <= 2 && day.len() <= 2);
    groups.len() >= 3 && groups.iter().all(digits) && !date
}

/// URL・メール・パスのような英数字列。言い換えで欠けてはいけない。
fn addresses(text: &str) -> impl Iterator<Item = &str> {
    const MARKS: &str = "./@:_-\\";
    text.split(|c: char| !(c.is_ascii_alphanumeric() || MARKS.contains(c) || "?=&%#~+".contains(c)))
        .map(|token| token.trim_end_matches(['.', ':', '-', '?']))
        .filter(|token| {
            token.contains(|c| MARKS.contains(c))
                && (token.contains(|c: char| c.is_ascii_alphabetic()) || numeric_address(token))
        })
}

/// 訳しても、そのまま残るはずの語。「a.m.」「e-mail」「and/or」「3:30pm」のような普通の語は含めない。
pub(crate) fn untranslatable(text: &str) -> impl Iterator<Item = &str> {
    addresses(text)
        .flat_map(|token| {
            // 「Tel:03-1234-5678」「URL:https://…」は、空白を挟んで訳されてもよい
            let url = token.find("://").map(|mark| {
                let scheme = token[..mark]
                    .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '+')
                    .len();
                &token[scheme..]
            });
            let words = token.split(':').filter(move |_| url.is_none());
            url.into_iter().chain(words)
        })
        .filter(|token| {
            let file_or_domain = {
                let parts: Vec<&str> = token.split('.').collect();
                parts.windows(2).any(|pair| match pair {
                    [name, kind] => {
                        name.len() >= 2
                            && kind.len() >= 2
                            && kind.starts_with(|c: char| c.is_ascii_alphabetic())
                            // 「Mr.Smith」「done.Please」は、空白の抜けた文
                            && !(kind.starts_with(|c: char| c.is_ascii_uppercase())
                                && kind.contains(|c: char| c.is_ascii_lowercase()))
                    }
                    _ => false,
                })
            };
            token.contains("://")
                || token.contains(['@', '_', '\\'])
                || token.starts_with("www.")
                || (token.starts_with('/') && token.matches('/').count() >= 2)
                || file_or_domain
                || (numeric_address(token) && !ends_with_year(token))
        })
}

/// 「12-26-2026」「26.12.2026」のような、年が最後の日付か。
fn ends_with_year(token: &str) -> bool {
    let groups: Vec<&str> = token.split(['.', '-']).collect();
    matches!(groups[..], [first, second, year]
        if first.len() <= 2 && second.len() <= 2 && year.len() == 4)
}

/// 改行で分かれた行を 1 行につなぐ（入力は 1 行ずつ渡すので、長い文章に足された改行は要らない）。
fn joined(text: &str) -> String {
    // 英単語やハングルどうしは、空白を挟まないとつながってしまう
    let spaced = |c: char| c.is_ascii_graphic() || (c.is_alphabetic() && !is_japanese(c));
    let mut line = String::new();
    for part in text.lines().map(str::trim).filter(|part| !part.is_empty()) {
        if line.ends_with(spaced) && part.starts_with(spaced) {
            line.push(' ');
        }
        line.push_str(part);
    }
    line
}

/// 桁の字（万・천 など）が、数の一部として使われているか（「하지만」「만나요」「万一」は違う）。
fn has_scale(text: &str, units: &[char]) -> bool {
    const NUMERALS: &str = "一二三四五六七八九十百千两兩数几何일이삼사오육칠팔구십백천수몇";
    text.char_indices().any(|(index, unit)| {
        let before = &text[..index];
        let after = text[index + unit.len_utf8()..].trim_start();
        let counted = before.ends_with(|c: char| NUMERALS.contains(c))
            || before.trim_end().ends_with(|c: char| c.is_ascii_digit());
        // 「약 천 명」のような、数の無い桁
        let alone = (before.is_empty() || before.ends_with(char::is_whitespace))
            && after.starts_with(['명', '엔', '원', '개']);
        units.contains(&unit) && (counted || alone)
    })
}

/// 訳しても残るはずの長い数字（3 桁以上）が欠けているか。「3000万円」「1,500」「$500K」のように、言語で
/// 書き方の変わる数は確かめない。
fn lost_numbers(original: &str, translated: &str) -> bool {
    let digits = |text: &str| -> String {
        let text: String = text.chars().map(|c| digit(c).unwrap_or(c)).collect();
        text.to_lowercase()
    };
    let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let is_separator = |c: Option<char>| matches!(c, Some(',' | '.'));
    let translated = digits(translated).replace(',', "");
    let kept = numbers(&translated);
    let contains = |units: &[&str]| units.iter().any(|unit| translated.contains(unit));
    // 「1万5500円」のように、下の桁が 0 でなくても分かれる
    let split = has_scale(&translated, &['万', '億', '亿', '만', '억']);
    let has_unit = contains(&["千", "thousand", "million", "billion"])
        || has_scale(&translated, &['천', '만']);
    let original = digits(original);
    let mut position = 0;
    while let Some(found) = original[position..].find(|c: char| c.is_ascii_digit()) {
        let start = position + found;
        let end = original[start..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(original.len(), |length| start + length);
        position = end;
        let number = &original[start..end];
        let after = &original[end..];
        let mut next = after.chars();
        let mut previous = original[..start].chars().rev();
        let grouped = (is_separator(next.next()) && is_digit(next.next()))
            || (is_separator(previous.next()) && is_digit(previous.next()));
        // 「500K」は桁の単位で、「300kg」「500MB」は違う
        let letters = after.split(|c: char| !c.is_ascii_alphabetic()).next();
        // 「1万5000円」は「15,000 yen」に、つながって訳される
        let scaled = original[..start].ends_with(['万', '億', '千'])
            || matches!(letters, Some("k" | "m" | "b"))
            || ["万", "億", "兆", "千", "thousand", "million", "billion"]
                .iter()
                .any(|unit| after.trim_start().starts_with(unit))
            || (split && number.len() >= 5)
            || (has_unit && number.ends_with("000"));
        if number.len() >= 3 && !grouped && !scaled && !kept.contains_key(number) {
            return true;
        }
    }
    false
}

const HOURS: [&str; 12] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];

/// `hour` 時（0〜24）を、中国語か韓国語の言葉で書いているか。
fn spelled_hour(translated: &str, hour: usize) -> bool {
    const CHINESE: [&str; 13] = [
        "零", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二",
    ];
    const KOREAN: [&str; 12] = [
        "열두", "한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "열한",
    ];
    let text: String = translated.chars().filter(|c| !c.is_whitespace()).collect();
    // 「十一点」の「一点」、「열한시」の「한시」は、別の時刻
    let whole = |word: String| {
        text.match_indices(&word)
            .any(|(index, _)| !text[..index].ends_with(['十', '열']))
    };
    let half = hour % 12;
    let mut chinese = vec![if half == 0 { "十二" } else { CHINESE[half] }.to_string()];
    match hour {
        2 | 14 => chinese.push("两".to_string()),
        0 | 24 => chinese.push("零".to_string()),
        _ => {}
    }
    match hour {
        13..=19 => chinese.push(format!("十{}", CHINESE[hour - 10])),
        20 => chinese.push("二十".to_string()),
        21..=24 => chinese.push(format!("二十{}", ["", "一", "二", "三", "四"][hour - 20])),
        _ => {}
    }
    let named: &[&str] = match hour {
        12 => &["正午", "中午", "정오"],
        0 | 24 => &["午夜", "자정"],
        _ => &[],
    };
    chinese.into_iter().any(|word| whole(format!("{word}点")))
        || whole(format!("{}시", KOREAN[half]))
        || named.iter().any(|word| text.contains(word))
}

/// 「10時」のような時刻が、英訳から欠けているか。24 時間の表記は 12 時間でもよい。英語以外の訳に数字が
/// 1 つも無ければ、言葉で書いたとみなす。
fn lost_hours(style: Style, original: &str, english: &str) -> bool {
    let found = numbers(english);
    if style != Style::English && found.is_empty() {
        return false;
    }
    let english = english.to_ascii_lowercase();
    let digits: String = original.chars().map(|c| digit(c).unwrap_or(c)).collect();
    let mut before = digits.split('時').peekable();
    while let Some(part) = before.next() {
        let Some(next) = before.peek() else {
            break;
        };
        let start = part.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let Ok(hour) = part[start..].parse::<u32>() else {
            continue;
        };
        if next.starts_with('間') {
            continue;
        }
        let word = HOURS.get((hour as usize + 11) % 12);
        let spelled = english
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|part| word == Some(&part));
        let named = match hour {
            12 => english.contains("noon") || english.contains("midnight"),
            0 | 24 => english.contains("midnight"),
            _ => false,
        };
        let twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
        let shown = [hour.to_string(), format!("{hour:02}"), twelve.to_string()]
            .iter()
            .any(|hour| found.contains_key(hour));
        let written =
            style != Style::English && hour <= 24 && spelled_hour(&english, hour as usize);
        if !named && !spelled && !shown && !written {
            return true;
        }
    }
    false
}

/// 中国語の訳に残りやすい、日本語だけの字体と、その簡体字。
const SIMPLIFIED: [(char, char); 18] = [
    ('広', '广'),
    ('気', '气'),
    ('発', '发'),
    ('対', '对'),
    ('応', '应'),
    ('経', '经'),
    ('帰', '归'),
    ('働', '动'),
    ('図', '图'),
    ('売', '卖'),
    ('読', '读'),
    ('変', '变'),
    ('実', '实'),
    ('検', '检'),
    ('択', '择'),
    ('価', '价'),
    ('総', '总'),
    ('続', '续'),
];

/// 円の金額が「1500元」「1500원」に訳されたら、「1500日元」「1500엔」に直す（「日元」「엔」で渡しても、
/// 落ちることがある）。
fn named_yen(style: Style, original: &str, translated: &str) -> String {
    let others = ["元", "$", "＄", "ドル", "ウォン", "원"];
    let (wrong, yen) = match style {
        Style::Chinese => ('元', "日元"),
        Style::Korean => ('원', "엔"),
        _ => return translated.to_string(),
    };
    if !priced_in_yen(original) || others.iter().any(|other| original.contains(other)) {
        return translated.to_string();
    }
    let mut text = String::new();
    let mut rest = translated.chars();
    while let Some(c) = rest.next() {
        if c == wrong && is_price(style, &text, rest.as_str()) {
            text.push_str(yen);
        } else {
            text.push(c);
        }
    }
    text
}

/// 訳の「元」「원」が、金額の単位か（「하지만 원래」「1500 원하시면」は違う）。
fn is_price(style: Style, before: &str, after: &str) -> bool {
    let before = before.trim_end();
    if style == Style::Chinese {
        return before.ends_with(is_amount);
    }
    let number = before.trim_end_matches(['백', '천', '만', '억']);
    let hangul = |c: char| ('\u{AC00}'..='\u{D7A3}').contains(&c);
    number.ends_with(|c: char| c.is_ascii_digit())
        && after
            .chars()
            .next()
            .is_none_or(|c| !hangul(c) || "이을은의에으입과도만부까".contains(c))
}

/// 「10時」が「下午10点」「오후 10시」になった訳を、午前に直す。
fn in_the_morning(original: &str, translated: &str) -> String {
    if !invented_afternoon(original, translated) {
        return translated.to_string();
    }
    let mut text = translated.to_string();
    for (afternoon, morning) in [("下午", "上午"), ("오후 ", "오전 ")] {
        for hour in ["10", "11", "十点", "十一点", "열 시", "열한 시"] {
            text = text.replace(&format!("{afternoon}{hour}"), &format!("{morning}{hour}"));
        }
    }
    text
}

pub(crate) fn simplified(text: &str) -> String {
    let change = |c| {
        SIMPLIFIED
            .iter()
            .find(|(from, _)| *from == c)
            .map_or(c, |(_, to)| *to)
    };
    text.chars().map(change).collect()
}

/// 金額の数に使う字か。
pub(crate) fn is_amount(c: char) -> bool {
    digit(c).is_some() || "百千万億亿백천만억".contains(c)
}

/// `before` と `after` の間の「円」が、金額の単位か（「図3 円グラフ」は違う）。
pub(crate) fn is_yen(before: &str, after: &str) -> bool {
    before.ends_with(is_amount)
        || (before.trim_end().ends_with(is_amount)
            && !after.starts_with(|c| "グ形周筒卓滑柱盤陣熟満".contains(c)))
}

/// 0 円でない円の金額があるか（「0円」は「無料」と訳されてもよい）。
fn priced_in_yen(text: &str) -> bool {
    let amount = |c: &char| is_amount(*c) || matches!(c, ',' | '，' | '.');
    let priced = |c: char| is_amount(c) && digit(c) != Some('0');
    text.char_indices().any(|(index, c)| match c {
        '円' if is_yen(&text[..index], &text[index + c.len_utf8()..]) => text[..index]
            .trim_end()
            .chars()
            .rev()
            .take_while(amount)
            .any(priced),
        '¥' | '￥' => {
            let after = &text[index + c.len_utf8()..];
            after.trim_start().chars().take_while(amount).any(priced)
        }
        _ => false,
    })
}

/// 「1500円」が、訳で「1500元」のような別の通貨になったか。
fn changed_currency(style: Style, original: &str, translated: &str) -> bool {
    let translated = translated.to_lowercase();
    let contains = |words: &[&str]| words.iter().any(|word| translated.contains(word));
    let named = match style {
        // 「¥」は、中国語では人民元と読まれる
        Style::Chinese => contains(&["日元", "日圆", "jpy"]),
        // 「이번엔」の「엔」は助詞
        Style::Korean => {
            contains(&["¥", "￥", "jpy"])
                || translated
                    .match_indices('엔')
                    .any(|(index, _)| translated[..index].trim_end().ends_with(is_amount))
        }
        _ => contains(&["yen", "jpy", "¥", "￥", "円"]),
    };
    priced_in_yen(original) && !named
}

/// 「10時」「11時」が、訳で午後になったか（1〜9 時は、午後のこともある）。
fn invented_afternoon(original: &str, translated: &str) -> bool {
    let original: String = original.chars().map(|c| digit(c).unwrap_or(c)).collect();
    // ほかの時刻や時間帯があれば、どれの訳か分からない
    let late = [
        "午後", "昼", "夕", "夜", "晩", "PM", "pm", "22:", "23:", "10時間", "11時間",
    ];
    if original.matches('時').count() != 1
        || !["10時", "11時"].iter().any(|hour| original.contains(hour))
        || late.iter().any(|word| original.contains(word))
    {
        return false;
    }
    let translated: String = translated
        .to_lowercase()
        .replace("p.m", "pm")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let named = ["下午", "晚上", "夜里", "夜晚", "오후", "저녁", "밤"]
        .iter()
        .flat_map(|word| translated.match_indices(word))
        .any(|(index, word)| {
            let after = &translated[index + word.len()..];
            [
                "10点",
                "10:",
                "10시",
                "11点",
                "11:",
                "11시",
                "十点",
                "十一点",
                "열시",
                "열한시",
            ]
            .iter()
            .any(|hour| after.starts_with(hour))
        });
    let marked = translated.match_indices("pm").any(|(index, _)| {
        let before = &translated[..index];
        let start = before
            .trim_end_matches(|c: char| c.is_ascii_digit() || c == ':')
            .len();
        matches!(before[start..].split(':').next(), Some("10" | "11"))
    });
    named || marked
}

/// 案の数字と言語が `style` に合わないか。
fn mismatched(style: Style, original: &str, text: &str) -> bool {
    match style {
        Style::English => {
            has_kana(text)
                || !text.contains(|c: char| c.is_ascii_alphabetic())
                || lost_numbers(original, text)
                || lost_hours(style, original, text)
        }
        Style::Chinese => {
            has_kana(text)
                || !has_japanese(text)
                || text.contains(['駅', '込'])
                || lost_numbers(original, text)
                || lost_hours(style, original, text)
        }
        Style::Korean => {
            has_japanese(text)
                || !text.contains(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
                || lost_numbers(original, text)
                || lost_hours(style, original, text)
        }
        Style::Japanese => !has_japanese(text) || lost_numbers(original, text),
        _ => {
            numbers(text) != numbers(original)
                || lost_deadline(original, text)
                || renamed_company(original, text)
                || changed_intent(style, original, text)
        }
    }
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

/// 文末の記号と「か」「ね」「よ」を除いて、`words` のどれかで終わる文があるか。
fn sentence_ends(text: &str, words: &[&str]) -> bool {
    text.split(['。', '！', '？', '!', '?', '…'])
        .any(|sentence| {
            let sentence = sentence
                .trim_end_matches(|c: char| !c.is_alphanumeric())
                .trim_end_matches(['か', 'ね', 'よ']);
            words.iter().any(|word| sentence.ends_with(word))
        })
}

/// 頼みごとが自分の行動になる（「まとめてください」が「まとめます」）、校正で口調が改まる、立場が入れ替わる
/// （「注文した」が「ご注文いただいた」）、くだけた挨拶が消える、のどれかか。確かでないものは通す。
fn changed_intent(style: Style, original: &str, text: &str) -> bool {
    let last = |text: &str, words: &[&str]| {
        let text = text.trim_end_matches(|c: char| !c.is_alphanumeric());
        words.iter().any(|word| text.ends_with(word))
    };
    let still_asks = [
        "願",
        "いただけ",
        "頂け",
        "いただきた",
        "頂きた",
        "お待ち",
        "存じ",
        "助か",
        "幸い",
        "もらえ",
        "くれ",
    ];
    let declares = last(original, &["ください", "下さい"])
        && last(text, &["ます", "ました", "する", "める"])
        && !has(text, &still_asks);
    match style {
        Style::Polish => {
            let polite = [
                "です",
                "ます",
                "ました",
                "ません",
                "ください",
                "下さい",
                "でしょう",
            ];
            // 「お願いしまず」のような、敬語の誤字も敬語とみなす
            let meant = [
                "です",
                "でs",
                "まs",
                "でｓ",
                "まｓ",
                "でし",
                "ます",
                "まし",
                "ませ",
                "しま",
                "くださ",
                "下さ",
                "ござい",
                "願い",
                "いたし",
                "すいま",
                "すみま",
            ];
            // 敬語でないのに「ます」で終わる言葉
            let plain = [
                "覚ます",
                "冷ます",
                "済ます",
                "澄ます",
                "悩ます",
                "励ます",
                "ごます",
                "だます",
            ];
            let text = plain
                .iter()
                .fold(text.to_string(), |text, word| text.replace(word, ""));
            declares || (sentence_ends(&text, &polite) && !has(original, &meant))
        }
        Style::Polite => {
            // 「お休みをいただく」「させていただく」は、自分の行動
            let others = [
                "お休みをいただ",
                "させていただ",
                "いただいた方",
                "いただいた皆",
            ]
            .iter()
            .fold(text.to_string(), |text, word| text.replace(word, ""));
            let received = [
                "いただ",
                "頂",
                "れた",
                "れて",
                "借り",
                "教わ",
                "くれ",
                "もら",
                "くださ",
                "下さ",
                "ありがと",
                "から",
                "より",
                "連絡",
                "返事",
                "来た",
                "あった",
                "届いた",
            ];
            let honorific = original.match_indices('ご').any(|(index, go)| {
                original[index + go.len()..].starts_with(|c: char| {
                    c.is_alphabetic() && !('\u{3041}'..='\u{309F}').contains(&c)
                })
            });
            declares
                || (has(&others, &["いただいた", "いただきました"])
                    && !honorific
                    && !has(original, &received))
        }
        Style::Casual => {
            let greets =
                original.contains("よろしく") && !has(original, &["よろしくな", "よろしくあ"]);
            declares || (greets && !has(text, &["よろ", "願", "頼"]))
        }
        _ => declares,
    }
}

/// 「3時までに」が「3時に」になったか（「以内」「締め切り」への言い換えは認める）。「10時から11時まで」は、
/// 「10時〜11時」でも同じなので除く。
fn lost_deadline(original: &str, text: &str) -> bool {
    let units = |c: char| "年月日時分秒週曜火水木金土末（）()".contains(c);
    let after_number = |text: &str| {
        let before = text.trim_end_matches(units);
        let number = before.trim_end_matches(|c| digit(c).is_some());
        number.len() < before.len()
            && (before.len() < text.len() || number.ends_with([':', '：', '/', '／']))
    };
    let deadline = original.match_indices("まで").any(|(index, _)| {
        let before = &original[..index];
        let sentence = before
            .rsplit(['。', '！', '？', '!', '?'])
            .next()
            .unwrap_or(before);
        after_number(before)
            && !["から", "より", "〜", "～", "-", "－"].iter().any(|mark| {
                sentence.match_indices(mark).any(|(from, _)| {
                    sentence[..from]
                        .trim_end_matches(units)
                        .ends_with(|c| digit(c).is_some())
                })
            })
    });
    deadline && !has(text, &["まで", "迄", "以内", "締", "〆", "期限"])
}

/// 「株式会社ABC」が「ABC株式会社」になったか（「ABC」への省略は認める）。
fn renamed_company(original: &str, text: &str) -> bool {
    let packed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let follows_name = |kind: &str| {
        packed.match_indices(kind).any(|(index, _)| {
            packed[..index]
                .ends_with(|c: char| c.is_alphanumeric() && !('\u{3041}'..='\u{309F}').contains(&c))
        })
    };
    ["株式会社", "有限会社", "合同会社"].iter().any(|kind| {
        packed.contains(kind)
            && original.match_indices(kind).any(|(index, _)| {
                let next = original[index + kind.len()..].trim_start().chars().next();
                // 前に付くのは、名前か、文の切れ目
                let leading = original[..index]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric() || "はがのをにとも".contains(c));
                next.filter(|c| {
                    leading && c.is_alphanumeric() && !('\u{3041}'..='\u{309F}').contains(c)
                })
                .is_some_and(|next| {
                    !packed.contains(&format!("{kind}{next}")) && follows_name(kind)
                })
            })
    })
}

/// 「첨부했습니다ので, 확인」のように、日本語の接続助詞だけが残った訳を、2 つの文に分ける。
fn without_particle(text: &str) -> String {
    let mut parts = text.split("니다ので");
    let mut result = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let rest = part.trim_start_matches([',', '、', '，', '.', '。', ' ']);
        result.push_str(if rest.is_empty() {
            "니다."
        } else {
            "니다. "
        });
        result.push_str(rest);
    }
    result
}

/// モデルが思考や道具の呼び出しに使う印。
const MARKS: [&str; 6] = [
    "<think", "</think", "<answer", "</answer", "<tool_", "</tool_",
];

/// `original`（1 行）の案として出してよければ、整えた案。言い換えでは、原文と同じこともある。
pub fn output(style: Style, original: &str, output: &str) -> Option<String> {
    let mut output = joined(output);
    if style == Style::Chinese {
        output = simplified(&output);
    }
    if matches!(style, Style::Chinese | Style::Korean) {
        output = in_the_morning(original, &named_yen(style, original, &output));
    }
    if style == Style::Korean {
        output = without_particle(&output);
    }
    let mut text = output.as_str();
    if quoted(original).is_none() {
        text = quoted(text).unwrap_or(text).trim();
    }
    // 「田中太郎」のような漢字だけの言葉は、中国語でも同じことがある
    let same_in_chinese = style == Style::Chinese && !has_kana(original);
    let rejected = text.is_empty()
        // 訳が原文と同じなら、訳せていない
        || (text == original && style.translates() && !same_in_chinese)
        || text.contains(excluded)
        || text.contains("<|")
        || text.contains("<｜")
        || MARKS.iter().any(|mark| text.contains(mark) && !original.contains(mark))
        || text.chars().count()
            > original.chars().count() * if style == Style::English { 8 } else { 3 } + 20
        || mismatched(style, original, text)
        || (style.translates() && style != Style::Japanese && (changed_currency(style, original, text) || invented_afternoon(original, text)))
        || if style.translates() {
            untranslatable(original).any(|word| !text.contains(word))
        } else {
            addresses(original).any(|address| !text.contains(address))
        };
    (!rejected).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_and_company_names_are_kept() {
        for (original, text, accepted) in [
            ("3時までに銀行に行く", "3時に銀行へ向かう", false),
            ("3時までに銀行に行く", "3時までに銀行へ伺います", true),
            ("２０日（火）までに連絡", "２０日（火）に連絡", false),
            ("3日以内に、家まで来て", "3日以内に家へ来て", true),
            ("株式会社ABCの山田です。", "ABC株式会社の山田だよ。", false),
            ("株式会社ABCの山田です。", "株式会社ABCの山田だよ。", true),
            ("ABC株式会社の山田です。", "ABC株式会社の山田だよ。", true),
            (
                "会議は10時から11時までです。",
                "会議は10時〜11時です。",
                true,
            ),
            ("17:00までに来て", "17:00に来て", false),
            ("株式会社 ABCの山田です。", "ABC株式会社の山田だよ。", false),
            ("株式会社ABCの山田です。", "ABCの山田だよ。", true),
            ("会議は10時〜11時までです。", "会議は10時〜11時です。", true),
            (
                "株式会社ＡＢＣの山田です。",
                "株式会社ABCの山田です。",
                true,
            ),
            ("株式会社設立の手続き", "株式会社を設立する手続き", true),
            ("弊社は株式会社です。", "うちは株式会社だよ。", true),
        ] {
            let found = output(Style::Casual, original, text);
            assert_eq!(found.is_some(), accepted, "{original} -> {text}");
        }
    }

    #[test]
    fn requests_tone_and_roles_are_kept() {
        for (style, original, text, accepted) in [
            (
                Style::Polish,
                "短くまとめてください。",
                "短くまとめます。",
                false,
            ),
            (
                Style::Polite,
                "資料を見てください。",
                "資料をご覧いただけますでしょうか。",
                true,
            ),
            (
                Style::Polite,
                "資料を見てください。",
                "ご確認をお願いいたします。",
                true,
            ),
            (Style::Polish, "銀行に行く", "銀行へ行きます。", false),
            (Style::Polish, "行けますん。", "行けません。", true),
            (
                Style::Polite,
                "注文した商品が来ない",
                "ご注文いただいた商品が届きません",
                false,
            ),
            (Style::Polite, "もらった資料", "いただいた資料", true),
            (Style::Casual, "よろしく！", "よし！", false),
            (
                Style::Polite,
                "頼まれた資料を送る",
                "ご依頼いただいた資料をお送りします",
                true,
            ),
            (
                Style::Polite,
                "参加した人に送る",
                "ご参加いただいた方にお送りします",
                true,
            ),
            (Style::Polish, "明日行きまs", "明日行きます", true),
            (
                Style::Casual,
                "それはよろしくないと思います",
                "それは良くないと思う",
                true,
            ),
            (Style::Casual, "よろしくお願いします", "お願いね", true),
            (
                Style::Polite,
                "昨日は休んだ。",
                "昨日はお休みをいただきました。",
                true,
            ),
            (
                Style::Polite,
                "資料を確認した",
                "資料を確認させていただきました",
                true,
            ),
            (
                Style::Polite,
                "すごく前に注文した商品",
                "以前ご注文いただいた商品",
                false,
            ),
            (
                Style::Polite,
                "連絡してください。",
                "ご連絡をお待ちしております。",
                true,
            ),
            (Style::Polite, "ご確認ください。", "確認いたします。", false),
            (
                Style::Concise,
                "短くまとめてください。",
                "短くまとめる。",
                false,
            ),
            (
                Style::Polish,
                "よろしくお願いしまず。",
                "よろしくお願いします。",
                true,
            ),
            (Style::Polish, "そうでs", "そうです", true),
            (Style::Polish, "目を覚す", "目を覚ます", true),
            (Style::Polish, "<think>の説明", "<think>の説明です", false),
            (Style::Polish, "思考の説明", "<think>思考の説明", false),
        ] {
            let found = output(style, original, text);
            assert_eq!(found.is_some(), accepted, "{original} -> {text}");
        }
    }

    #[test]
    fn a_leftover_japanese_particle_is_removed_from_korean() {
        let korean = output(
            Style::Korean,
            "添付しましたので、ご確認ください。",
            "첨부했습니다ので, 확인해 주세요.",
        );
        assert_eq!(korean.as_deref(), Some("첨부했습니다. 확인해 주세요."));
        assert_eq!(without_particle("했습니다ので、확인"), "했습니다. 확인");
        assert_eq!(without_particle("했습니다ので"), "했습니다.");
    }

    #[test]
    fn the_currency_and_the_morning_are_repaired() {
        let korean = output(Style::Korean, "10時に会う", "오후 10시에 만나요");
        assert_eq!(korean.as_deref(), Some("오전 10시에 만나요"));
        for (text, expected) in [
            ("하지만 원래는 2000원입니다", "하지만 원래는 2000엔입니다"),
            ("2000 원하시면 2천 원", "2000 원하시면 2천 엔"),
        ] {
            let korean = output(Style::Korean, "でも本来は2000円です", text);
            assert_eq!(korean.as_deref(), Some(expected));
        }
        let evening = output(Style::Chinese, "夕方5時から10時まで", "下午5点到下午10点");
        assert_eq!(evening.as_deref(), Some("下午5点到下午10点"));
        let translated = |original, text| output(Style::Chinese, original, text);
        assert_eq!(translated("1500円", "1500元").as_deref(), Some("1500日元"));
        assert_eq!(
            translated("1500円", "1500日元").as_deref(),
            Some("1500日元")
        );
        assert_eq!(translated("1500円は75元", "1500元是75元"), None);
        assert_eq!(translated("¥1500", "¥1500元").as_deref(), Some("¥1500日元"));
    }

    #[test]
    fn translations_keep_times_codes_and_the_language() {
        for (style, original, text, accepted) in [
            (
                Style::English,
                "10時から11時に変更",
                "Moved from 10:00 to 11:00.",
                true,
            ),
            (
                Style::English,
                "10時から11時に変更",
                "Moved to 10:00 AM.",
                false,
            ),
            (Style::English, "１５時に集合", "Meet at 3 PM.", true),
            (Style::English, "12時に集合", "Meet at noon.", true),
            (Style::English, "3時間かかる", "It takes three hours.", true),
            (
                Style::English,
                "3000万円です",
                "It is 30 million yen.",
                true,
            ),
            (
                Style::English,
                "番号は48213です",
                "The number is 48231.",
                false,
            ),
            (Style::English, "はい", "はい", false),
            (Style::English, "合計1500円", "1500 yen in total", true),
            (Style::English, "合計1500円", "$1500 in total", false),
            (Style::English, "1万5000円です", "It is 15,000 yen.", true),
            (Style::Chinese, "合計1500円", "总计1500日元", true),
            (Style::Chinese, "合計1500円", "总计1500美元", false),
            (Style::Chinese, "10時に集合", "晚上10点集合", false),
            (Style::Chinese, "夜10時に集合", "晚上10点集合", true),
            (Style::Chinese, "15時に集合", "下午3点集合", true),
            (Style::Chinese, "15時に集合", "下午5点集合", false),
            (Style::Chinese, "15時に集合", "下午三点集合", true),
            (Style::Chinese, "田中太郎", "田中太郎", true),
            (Style::Chinese, "行きます", "行きます", false),
            (Style::Chinese, "駅で会う", "在駅前见面", false),
            (Style::Korean, "15時に集合", "오후 3시에 모여요", true),
            (Style::Korean, "今回は1500円", "이번엔 1500달러", false),
            (
                Style::Chinese,
                "12月22日の10時に集合",
                "12月22日晚上10点集合",
                false,
            ),
            (
                Style::English,
                "5時から10時まで",
                "From 5 p.m. to 10 p.m.",
                true,
            ),
            (Style::English, "図3 円グラフ", "Figure 3 pie chart", true),
            (Style::Korean, "今回は1500 円", "이번엔 1500 엔", true),
            (
                Style::Korean,
                "番号48213で会う",
                "번호 48231로 만나요",
                false,
            ),
            (Style::Korean, "15000円", "만 오천 엔", true),
            (Style::Korean, "10000人です", "약 만 명", true),
            (Style::Korean, "10時に201で", "열 시에 201호에서", true),
            (Style::Korean, "11時に201で", "열 시에 201호에서", false),
            (Style::Korean, "10時に集合", "밤 10시에 모여요", false),
            (Style::Chinese, "10時に201で", "上午十点在201", true),
            (Style::Chinese, "13時に201で", "十三点在201", true),
            (Style::Chinese, "1時に201で", "十一点在201", false),
            (Style::Chinese, "価格は¥1500", "价格是¥1500", false),
            (Style::Chinese, "送料は0円", "免运费", true),
            (
                Style::Chinese,
                "10時に出て夕方戻る",
                "10点出门，晚上回来",
                true,
            ),
            (Style::English, "11時に集合", "Meet at 11pm.", false),
            (
                Style::English,
                "10時発、15:30着",
                "Leave at 10, arrive 3:30 p.m.",
                true,
            ),
            (Style::Korean, "駅で会う", "역 広場에서 만나요", false),
            (Style::Korean, "駅で会う", "Meet at the station", false),
            (Style::English, "はい、そうです", "はい、 yes.", false),
            (
                Style::Japanese,
                "Order 48213, please.",
                "注文48213をお願いします。",
                true,
            ),
            (
                Style::Japanese,
                "See https://a.example/b now.",
                "今すぐ見てください。",
                false,
            ),
            (Style::Japanese, "Thank you.", "Thanks.", false),
            (
                Style::Japanese,
                "Meet at 10 a.m. in the U.S. office.",
                "午前10時に米国のオフィスで。",
                true,
            ),
            (
                Style::Japanese,
                "Send an e-mail and/or call by 3:30pm.",
                "午後3時30分までにメールか電話を。",
                true,
            ),
            (
                Style::Japanese,
                "Open report.pdf now.",
                "今すぐ報告書を開いてください。",
                false,
            ),
            (
                Style::Japanese,
                "Write to a@b.example.",
                "メールしてください。",
                false,
            ),
            (Style::Japanese, "It costs 10000 yen.", "1万円です。", true),
            (
                Style::Japanese,
                "We raised $500K.",
                "50万ドルを調達しました。",
                true,
            ),
            (
                Style::Japanese,
                "We raised $500 Million.",
                "5億ドルを調達しました。",
                true,
            ),
            (
                Style::Japanese,
                "The number is 48213.",
                "番号は48231です。",
                false,
            ),
            (
                Style::Japanese,
                "It costs 15500 yen.",
                "1万5500円です。",
                true,
            ),
            (
                Style::Japanese,
                "About 1000 people came.",
                "約千人が来ました。",
                true,
            ),
            (
                Style::Japanese,
                "Due 12-26-2026.",
                "期限は2026年12月26日です。",
                true,
            ),
            (
                Style::Japanese,
                "Look in /usr/bin first.",
                "最初に見てください。",
                false,
            ),
            (
                Style::English,
                "500円/kgです",
                "It is 500 yen per kg.",
                true,
            ),
            (
                Style::English,
                "URL:https://a.example/b です",
                "URL: https://a.example/b",
                true,
            ),
            (
                Style::English,
                "URL:https://a.example/b です",
                "It is a URL.",
                false,
            ),
            (Style::English, "3時に集合", "Meet at three o'clock.", true),
            (
                Style::English,
                "Tel:03-1234-5678です",
                "Tel: 03-1234-5678.",
                true,
            ),
            (
                Style::English,
                "Tel:03-1234-5678です",
                "Tel: 03-1234-5679.",
                false,
            ),
            (Style::Polite, "3つある", "三つございます。", false),
            (Style::English, "500円です", "It is 5,000 yen.", false),
            (Style::English, "300kgです", "It is heavy.", false),
            (
                Style::Japanese,
                "Mr.Smith will come.",
                "スミスさんが来ます。",
                true,
            ),
        ] {
            let result = output(style, original, text);
            assert_eq!(result.is_some(), accepted, "{original} -> {text}");
        }
    }
}
