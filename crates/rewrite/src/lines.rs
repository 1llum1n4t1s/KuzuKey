//! 改行を含む文章を 1 行ずつ言い換えて、元の改行でつなぎ直す。
//!
//! 小さいモデルは、複数の行をまとめて渡すと行を落としたり混ぜたりする。1 行ずつなら検査も行ごとにでき、
//! 空行・字下げ・箇条書きの印は、モデルに渡さずに残せる。

use shared::rewrite_text::{has_japanese, has_kana, is_break, is_japanese, is_prose};

use crate::check::{is_amount, is_yen, output, simplified, trimmed, untranslatable};
use crate::prompt::Style;

/// 1 行と、その後ろの改行。
struct Line<'a> {
    text: &'a str,
    ending: &'a str,
}

/// モデルに渡す 1 つの文章。折り返しただけの行は、1 つにまとめる。
struct Passage<'a> {
    /// 字下げと箇条書きの印
    head: &'a str,
    body: String,
    /// 後ろの空白と改行
    tail: String,
    /// 言い換えないときに残す、元の文字列
    original: String,
}

fn lines(mut text: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    while !text.is_empty() {
        let end = text.find(is_break).unwrap_or(text.len());
        let (line, rest) = text.split_at(end);
        let length = if rest.starts_with("\r\n") {
            2
        } else {
            rest.chars().next().map_or(0, char::len_utf8)
        };
        let (ending, rest) = rest.split_at(length);
        lines.push(Line { text: line, ending });
        text = rest;
    }
    lines
}

/// 番号の直後にあれば、番号が文の一部だと分かる字。
const PARTICLES: &str = "のとをはがにでもやか、";
/// 「○月○日」「●名」のような伏せ字の直後の字。
const MASKED_UNITS: &str = "年月日時分秒名人円個回件本枚社階号";

/// 箇条書きの印（後ろの空白を含む）の長さ。文の先頭の数や伏せ字（「1．5倍」「3、4日」「○○株式会社」
/// 「①の案」）は、印とみなすと検査に渡らず、意味の違う案が通るので含めない。
fn marker(body: &str) -> usize {
    let rest = body.trim_start_matches(|c: char| c.is_numeric());
    let digits = &body[..body.len() - rest.len()];
    let circled = |text: &str| text.starts_with(|c: char| ('①'..='⑳').contains(&c));
    let after = if circled(body) {
        body.chars()
            .next()
            .map(|mark| &body[mark.len_utf8()..])
            .filter(|rest| !rest.starts_with(|c: char| c.is_numeric() || PARTICLES.contains(c)))
    } else if !digits.is_empty() && rest.starts_with(['．', '）', '、']) {
        rest.strip_prefix(['．', '）', '、'])
            .filter(|rest| !rest.starts_with(|c: char| c.is_numeric() || PARTICLES.contains(c)))
    } else if !digits.is_empty() && rest.starts_with(['.', ')']) {
        rest.get(1..)
            .filter(|rest| rest.starts_with(char::is_whitespace))
    } else if body.starts_with(['-', '*', '+', '>']) {
        body.get(1..)
            .filter(|rest| rest.starts_with(char::is_whitespace))
    } else {
        body.chars()
            .next()
            .filter(|mark| "・●○■□◆◇▼▽▶▷★☆※•◦".contains(*mark))
            .and_then(|mark| {
                body.strip_prefix(mark)
                    .filter(|rest| !rest.starts_with(|c| c == mark || MASKED_UNITS.contains(c)))
            })
    };
    after.map_or(0, |after| body.len() - after.trim_start().len())
}

/// `next` が、`body` の文の途中で折り返した続きか。途中で切れた文を別々に渡すと、意味が変わる。
fn is_wrapped(body: &str, next: &str) -> bool {
    if marker(next) != 0 || is_label(body) {
        return false;
    }
    if has_japanese(body) {
        return body.ends_with('、')
            || (body.chars().count() >= 10
                && body.ends_with(|c: char| "をにのはがとでへもや".contains(c))
                && !["こと", "もの"].iter().any(|word| body.ends_with(word))
                && has_japanese(next)
                && !is_label(next));
    }
    if !is_prose(body) || body.ends_with(['.', '!', '?', ':', ';']) || has_japanese(next) {
        return false;
    }
    let last = body.rsplit(' ').next().unwrap_or_default();
    let open = [
        "a", "an", "the", "to", "of", "for", "in", "on", "at", "by", "with", "from", "and", "or",
        "but", "because", "that", "is", "are", "was", "will", "be", "my", "your", "our",
    ];
    next.starts_with(|c: char| c.is_ascii_lowercase()) || open.contains(&last)
}

fn passages(text: &str) -> Vec<Passage<'_>> {
    let mut passages: Vec<Passage<'_>> = Vec::new();
    for Line { text, ending } in lines(text) {
        let (indent, body, space) = trimmed(text);
        let original = format!("{text}{ending}");
        let tail = format!("{space}{ending}");
        if let Some(last) = passages
            .last_mut()
            .filter(|last| !body.is_empty() && is_wrapped(&last.body, body))
        {
            if !has_japanese(&last.body) {
                last.body.push(' ');
            }
            last.body.push_str(body);
            last.tail = tail;
            last.original.push_str(&original);
            continue;
        }
        let (mark, body) = body.split_at(marker(body));
        passages.push(Passage {
            head: &text[..indent.len() + mark.len()],
            body: body.to_string(),
            tail,
            original,
        });
    }
    passages
}

/// 宛名か、見出しや名前のような、文でない短い行か。言い換えさせると、無い文を書き足す。
fn is_label(body: &str) -> bool {
    let name = body.trim_end_matches(['、', '，', ',', 'へ']);
    let addressed = [
        "さん",
        "様",
        "さま",
        "殿",
        "御中",
        "各位",
        "先生",
        "くん",
        "ちゃん",
    ]
    .iter()
    .any(|title| name.ends_with(title));
    let length = body.chars().count();
    if addressed && length <= 24 {
        return true;
    }
    // 用言や助詞で終わらなければ、見出しや品名とみなす。迷うものは残すほうに倒す
    // 末尾の絵文字・「〜」「♪」「w」「笑」は、文の終わりを隠すだけなので外して見る
    let kana = |c: char| ('\u{3041}'..='\u{309F}').contains(&c);
    let words = body
        .trim_end_matches(|c: char| matches!(c, 'w' | 'ｗ' | '笑' | 'ー') || !c.is_alphanumeric());
    let sentence = words.ends_with(|c: char| {
        "るうくすつぬむぶぐただいねよなてでんろけかさわぞぜをにのはがとへもやどらしば".contains(c)
    }) || (words.ends_with(|c: char| !kana(c))
        && words.chars().skip(1).any(|c| "はがを".contains(c)));
    has_japanese(body) && !sentence && length <= 16 && !ends(body)
}

/// 文の終わりか区切りの記号で終わるか。
fn ends(body: &str) -> bool {
    body.ends_with(|c: char| "。．.!！?？:：;、，,…」』）)".contains(c))
}

/// 「1500円」「¥1500」を、`yen` を付けた「1500日元」のような形にする。
fn with_yen(body: &str, yen: &str) -> String {
    let mut text = String::new();
    let mut rest = body;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if matches!(c, '¥' | '￥') {
            let amount = rest.trim_start();
            let end = amount
                .find(|c: char| !(is_amount(c) || matches!(c, ',' | '，' | '.')))
                .unwrap_or(amount.len());
            let number = amount[..end].trim_end_matches([',', '，', '.']);
            if !number.is_empty() {
                text.push_str(number);
                text.push_str(yen);
                rest = &amount[number.len()..];
                continue;
            }
        }
        if c == '円' && is_yen(&text, rest) {
            text.truncate(text.trim_end().len());
            text.push_str(yen);
        } else {
            text.push(c);
        }
    }
    text
}

/// 漢字だけの宛名（「田中さん」「田中様、」）の、中国語か韓国語の訳。モデルは、訳さずに返したり、別の人に
/// したりするので、名前を残して敬称だけを訳す。
fn addressee(style: Style, body: &str) -> Option<String> {
    let title = match style {
        Style::Chinese => "",
        Style::Korean => "님",
        _ => return None,
    };
    let called = body.trim_end_matches(['、', '，', ',']);
    let name = ["さん", "さま", "様"]
        .iter()
        .find_map(|title| called.strip_suffix(title))?;
    // 「仕様」「皆様」「奥さん」「駅長さん」「会員様」は、名前ではない
    let word = name.ends_with(|c| {
        "仕同多模異有皆奥客王神父母兄姉妹弟娘嫁孫長者員先主業社師官手輩".contains(c)
    }) || matches!(
        name,
        "一" | "各" | "息子" | "大家" | "旦那" | "彼女" | "彼氏"
    );
    if word
        || !(1..=8).contains(&name.chars().count())
        || !name.chars().all(is_japanese)
        || has_kana(name)
    {
        return None;
    }
    let (name, comma) = match style {
        Style::Chinese => (simplified(name), "，"),
        _ => (name.to_string(), ","),
    };
    let comma = if called == body { "" } else { comma };
    Some(format!("{name}{title}{comma}"))
}

/// 1 行の訳。終わりの記号が無い短い言葉を渡すと、訳さずに説明を始めたり終わらなかったりするので、付けて渡して外す。
fn translate<E>(
    style: Style,
    body: &str,
    generate: &mut impl FnMut(&str) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    if let Some(name) = addressee(style, body) {
        return Ok(Some(name));
    }
    // そのまま渡すと、「1500円」が「1500元」のように別の通貨になりやすい
    let asked = match style {
        Style::Chinese => with_yen(body, "日元"),
        Style::Korean => with_yen(body, "엔"),
        _ => body.to_string(),
    };
    let stop = if has_japanese(body) { "。" } else { "." };
    if !ends(body) {
        let written = generate(&format!("{asked}{stop}"))?;
        return Ok(written.and_then(|written| {
            output(
                style,
                body,
                written.trim_end().trim_end_matches(['.', '。']),
            )
        }));
    }
    if let Some(written) = generate(&asked)?.and_then(|written| output(style, body, &written)) {
        return Ok(Some(written));
    }
    // 「田中さん、」のような読点で終わる言葉
    let Some(open) = asked.strip_suffix(['、', '，', ',']) else {
        return Ok(None);
    };
    let comma = match style {
        Style::Japanese => "、",
        Style::Chinese => "，",
        _ => ",",
    };
    let written = generate(&format!("{open}{stop}"))?;
    Ok(written.and_then(|written| {
        let written = written.trim_end().trim_end_matches(['.', '。']);
        output(style, body, &format!("{written}{comma}"))
    }))
}

/// 「Thank you.」のような短い英文か。社名（「Acme Inc.」）や「OK!」は含めない（訳しても同じことがある）。
fn is_short_sentence(body: &str) -> bool {
    body.ends_with(['.', '!', '?'])
        && body
            .split_whitespace()
            .any(|word| word.starts_with(|c: char| c.is_ascii_lowercase()))
}

/// そのまま使える決まり文句の行か。渡すと、「ご指導ご鞭撻を賜り」のような別の挨拶に変わる。
fn is_greeting(style: Style, body: &str) -> bool {
    let words = body.trim_end_matches(['。', '！', '!']);
    style != Style::Casual
        && [
            "お世話になっております",
            "いつもお世話になっております",
            "お世話になります",
            "お疲れさまです",
            "お疲れ様です",
        ]
        .contains(&words)
}

/// 言い換える意味の無い行か。記号や数字だけの行と、訳した後の言葉で書かれている行、URL や名前だけの行。
fn is_kept(style: Style, body: &str) -> bool {
    if !body.contains(|c: char| c.is_alphabetic() && c != 'ー') {
        return true;
    }
    if has_japanese(body) {
        return !style.translates() && (is_label(body) || is_greeting(style, body));
    }
    match style {
        Style::Japanese => body
            .split_whitespace()
            .all(|word| untranslatable(word).next().is_some()),
        _ => style.translates() || !is_prose(body),
    }
}

/// `text` の案。`generate` は 1 行の案を、検査する前のまま返す。
///
/// 言い換えの案が検査を通らない行は、原文のまま残す。訳せない文がある翻訳と、どの行も変わらない言い換えは
/// `None`。校正で直すところが無いときと、訳しても同じときは、原文をそのまま返す（案を捨てた行があれば `None`）。
///
/// # Errors
/// `generate` が失敗したとき。
pub fn rewrite<E>(
    style: Style,
    text: &str,
    mut generate: impl FnMut(&str) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    let passages = passages(text);
    let single = passages.len() == 1;
    let translates = style.translates();
    let mut result = String::new();
    let mut changed = false;
    let mut rejected = false;
    let mut same = false;
    for passage in passages {
        let body = passage.body.as_str();
        let kept = body.is_empty() || (!single && is_kept(style, body));
        let candidate = if kept {
            None
        } else {
            let written = if translates {
                translate(style, body, &mut generate)?
            } else {
                generate(body)?.and_then(|written| output(style, body, &written))
            };
            if written.is_none()
                && translates
                && (has_japanese(body) || is_prose(body) || is_short_sentence(body))
            {
                return Ok(None);
            }
            rejected |= written.is_none();
            same |= written.as_deref() == Some(body);
            written.filter(|written| written != body)
        };
        match candidate {
            Some(candidate) => {
                changed = true;
                result.push_str(passage.head);
                result.push_str(&candidate);
                result.push_str(&passage.tail);
            }
            None => result.push_str(&passage.original),
        }
    }
    // 「田中太郎」のような、訳しても同じ言葉も、原文をそのまま返す
    let correct = !rejected && (style == Style::Polish || (translates && same));
    Ok((changed || correct).then_some(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greeting_line_is_kept_except_in_a_casual_rewrite() {
        for (style, expected) in [
            (Style::Polite, "お世話になっております。\n案"),
            (Style::Casual, "案\n案"),
        ] {
            let written = rewrite(
                style,
                "お世話になっております。\n荷物が来ない。",
                |_| Ok::<_, ()>(Some("案".to_string())),
            );
            assert_eq!(written, Ok(Some(expected.to_string())));
        }
    }

    /// 渡された行と、`answer` の案でつないだ結果。
    fn run(
        style: Style,
        text: &str,
        answer: impl Fn(&str) -> Option<String>,
    ) -> (Vec<String>, Option<String>) {
        let mut asked = Vec::new();
        let result = rewrite(style, text, |line| {
            asked.push(line.to_string());
            Ok::<_, ()>(answer(line))
        });
        (asked, result.unwrap())
    }

    #[test]
    fn breaks_blank_lines_and_marks_are_kept() {
        let (asked, result) = run(
            Style::Polite,
            "お疲れ。\r\n\r\n  ・資料を送る\r1. 会議は10時\n---\u{B}以上だ",
            |line| Some(format!("{line}です")),
        );
        assert_eq!(asked, ["お疲れ。", "資料を送る", "会議は10時", "以上だ"]);
        assert_eq!(
            result.as_deref(),
            Some("お疲れ。です\r\n\r\n  ・資料を送るです\r1. 会議は10時です\n---\u{B}以上だです")
        );
    }

    #[test]
    fn wrapped_sentences_are_joined() {
        let (asked, _) = run(
            Style::Japanese,
            "I would like to\r\nask you.\r\nThank you.",
            |_| Some("お願いします。".to_string()),
        );
        assert_eq!(asked, ["I would like to ask you.", "Thank you."]);
        let (asked, _) = run(
            Style::English,
            "雨なので、\n中止します。\n連絡は、\n・山田\n",
            |_| Some("It is cancelled.".to_string()),
        );
        assert_eq!(asked, ["雨なので、中止します。", "連絡は、", "山田。"]);
    }

    #[test]
    fn labels_are_not_rewritten_and_short_words_are_translated_as_sentences() {
        let (asked, _) = run(
            Style::Polite,
            "田中さん\n会議資料\n明日送る",
            |_| Some("お送りします".to_string()),
        );
        assert_eq!(asked, ["明日送る"]);
        let (asked, result) = run(Style::English, "田中さん、\n了解", |line| match line {
            "田中さん。" => Some("Mr. Tanaka.".to_string()),
            "了解。" => Some("Understood.".to_string()),
            _ => None,
        });
        assert_eq!(asked, ["田中さん、", "田中さん。", "了解。"]);
        assert_eq!(result.as_deref(), Some("Mr. Tanaka,\nUnderstood"));
    }

    #[test]
    fn numbers_and_masked_names_are_not_marks() {
        for body in [
            "１．５倍に増えました。",
            "3、4日で終わります。",
            "○○株式会社の田中です。",
            "①の案に賛成です。",
            "1）の案に賛成です。",
            "○月○日に伺います。",
            "1.5倍です",
            "-5度です",
        ] {
            assert_eq!(marker(body), 0, "{body}");
        }
        for (body, mark) in [("１．概要", "１．"), ("① 概要", "① "), ("2) Next", "2) ")]
        {
            assert_eq!(marker(body), mark.len(), "{body}");
        }
    }

    #[test]
    fn only_a_line_cut_in_the_middle_is_wrapped() {
        for (body, next, wrapped) in [
            ("Hi John,", "please send it", false),
            ("", "we should go", false),
            ("---", "we should go", false),
            ("https://a.example/b", "please read", false),
            ("eggs", "milk", false),
            (
                "Update the documentation for the new release",
                "Fix the login bug",
                false,
            ),
            ("明日までにやっておくこと", "資料を印刷する", false),
            ("明日の会議で使う資料の", "会議資料", false),
            (
                "The meeting has been moved to",
                "Monday because of rain.",
                true,
            ),
            (
                "予定していた会議の会場を",
                "本社の会議室に変更します。",
                true,
            ),
            ("明日は雨が降るらしいので中止です", "次は未定です", false),
        ] {
            assert_eq!(is_wrapped(body, next), wrapped, "{body}");
        }
    }

    #[test]
    fn headings_and_items_are_labels() {
        for body in [
            "お知らせ",
            "りんご",
            "しょうゆ",
            "打ち合わせのメモ",
            "会議資料",
            "田中さん、",
        ] {
            assert!(is_label(body), "{body}");
        }
        for body in [
            "資料を送る",
            "会議は10時",
            "了解です",
            "よろしく！",
            "明日休みます😊",
            "よろしくね〜",
            "今日行けますw",
            "行きたいけど",
        ] {
            assert!(!is_label(body), "{body}");
        }
    }

    #[test]
    fn lines_without_anything_to_translate_are_not_asked() {
        let (asked, result) = run(
            Style::English,
            "こんにちは\nHello there.\n2026/12/27",
            |_| Some("Hello".to_string()),
        );
        assert_eq!(asked, ["こんにちは。"]);
        assert_eq!(result.as_deref(), Some("Hello\nHello there.\n2026/12/27"));
        let (asked, _) = run(Style::Japanese, "Thank you.\nhttps://a.example/b", |_| {
            Some("ありがとう。".to_string())
        });
        assert_eq!(asked, ["Thank you."]);
    }

    #[test]
    fn the_currency_is_named_before_translating() {
        let (asked, result) = run(Style::Chinese, "円は1500円です。", |line| {
            Some(line.replace("です", ""))
        });
        assert_eq!(asked, ["円は1500日元です。"]);
        assert_eq!(result, None);
        let (asked, result) = run(Style::Chinese, "田中さん\n広告", |_| {
            Some("広告".to_string())
        });
        assert_eq!(asked, ["広告。"]);
        assert_eq!(result.as_deref(), Some("田中\n广告"));
        assert_eq!(with_yen("¥1,500、2万 円", "日元"), "1,500日元、2万日元");
        assert_eq!(with_yen("図3 円グラフ", "日元"), "図3 円グラフ");
        for (style, body, expected) in [
            (Style::Chinese, "広瀬さん、", Some("广瀬，")),
            (Style::Korean, "田中様", Some("田中님")),
            (Style::Chinese, "製品仕様", None),
            (Style::Korean, "皆様", None),
            (Style::Korean, "取引先様", None),
            (Style::Chinese, "大家さん", None),
            (Style::English, "田中様", None),
        ] {
            assert_eq!(addressee(style, body).as_deref(), expected, "{body}");
        }
        let same = |line: &str| Some(line.to_string());
        let (_, result) = run(Style::Chinese, "田中太郎", same);
        assert_eq!(result.as_deref(), Some("田中太郎"));
        let (asked, _) = run(Style::English, "1500円です。", |_| None);
        assert_eq!(asked, ["1500円です。"]);
    }

    #[test]
    fn a_rejected_line_stays_or_fails_the_translation() {
        let one = |line: &str| (line == "行く").then(|| "Go".to_string());
        assert_eq!(run(Style::English, "行く\n戻る", one).1, None);
        let one = |line: &str| (line == "行く").then(|| "参ります".to_string());
        assert_eq!(
            run(Style::Polite, "行く\n戻る", one).1.as_deref(),
            Some("参ります\n戻る")
        );
        assert_eq!(run(Style::Polite, "戻る", one).1, None);
        // 原文と同じ案だけなら、案は無い
        let same = |line: &str| Some(line.to_string());
        assert_eq!(run(Style::Polite, "行く\n戻る", same).1, None);
        // 校正では、直すところが無かったと分かるように返す。捨てた案があれば、分からない
        let text = "行く\n戻る";
        assert_eq!(run(Style::Polish, text, same).1.as_deref(), Some(text));
        let one = |line: &str| (line == "行く").then(|| line.to_string());
        assert_eq!(run(Style::Polish, text, one).1, None);
    }
}
