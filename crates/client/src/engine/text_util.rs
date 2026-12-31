use std::collections::HashMap;
use std::sync::LazyLock;

use super::{
    client_action::SetTextType,
    full_width::{to_fullwidth, to_halfwidth},
};

#[allow(dead_code)]
static KANA_MAP: LazyLock<HashMap<&'static str, (&'static str, &'static str)>> =
    LazyLock::new(|| {
        HashMap::from([
            ("あ", ("ア", "ｱ")),
            ("ぁ", ("ァ", "ｧ")),
            ("い", ("イ", "ｲ")),
            ("ぃ", ("ィ", "ｨ")),
            ("う", ("ウ", "ｳ")),
            ("ゔ", ("ヴ", "ｳﾞ")),
            ("ぅ", ("ゥ", "ｩ")),
            ("え", ("エ", "ｴ")),
            ("ぇ", ("ェ", "ｪ")),
            ("お", ("オ", "ｵ")),
            ("ぉ", ("ォ", "ｫ")),
            ("か", ("カ", "ｶ")),
            ("が", ("ガ", "ｶﾞ")),
            ("か゚", ("カ゚", "ｶﾟ")),
            ("ゕ", ("ヵ", "ｶ")),
            ("き", ("キ", "ｷ")),
            ("ぎ", ("ギ", "ｷﾞ")),
            ("き゚", ("キ゚", "ｷﾟ")),
            ("く", ("ク", "ｸ")),
            ("ぐ", ("グ", "ｸﾞ")),
            ("く゚", ("ク゚", "ｸﾟ")),
            ("け", ("ケ", "ｹ")),
            ("げ", ("ゲ", "ｹﾞ")),
            ("け゚", ("ケ゚", "ｹﾟ")),
            ("ゖ", ("ヶ", "ｹ")),
            ("こ", ("コ", "ｺ")),
            ("ご", ("ゴ", "ｺﾞ")),
            ("こ゚", ("コ゚", "ｺﾟ")),
            ("さ", ("サ", "ｻ")),
            ("ざ", ("ザ", "ｻﾞ")),
            ("さ゚", ("サ゚", "ｻﾟ")),
            ("し", ("シ", "ｼ")),
            ("じ", ("ジ", "ｼﾞ")),
            ("し゚", ("シ゚", "ｼﾟ")),
            ("す", ("ス", "ｽ")),
            ("ず", ("ズ", "ｽﾞ")),
            ("す゚", ("ス゚", "ｽﾟ")),
            ("せ", ("セ", "ｾ")),
            ("ぜ", ("ゼ", "ｾﾞ")),
            ("せ゚", ("セ゚", "ｾﾟ")),
            ("そ", ("ソ", "ｿ")),
            ("ぞ", ("ゾ", "ｿﾞ")),
            ("そ゚", ("ソ゚", "ｿﾟ")),
            ("た", ("タ", "ﾀ")),
            ("だ", ("ダ", "ﾀﾞ")),
            ("た゚", ("タ゚", "ﾀﾟ")),
            ("ち", ("チ", "ﾁ")),
            ("ぢ", ("ヂ", "ﾁﾞ")),
            ("ち゚", ("チ゚", "ﾁﾟ")),
            ("つ", ("ツ", "ﾂ")),
            ("づ", ("ヅ", "ﾂﾞ")),
            ("つ゚", ("ツ゚", "ﾂﾟ")),
            ("っ", ("ッ", "ｯ")),
            ("て", ("テ", "ﾃ")),
            ("で", ("デ", "ﾃﾞ")),
            ("て゚", ("テ゚", "ﾃﾟ")),
            ("と", ("ト", "ﾄ")),
            ("ど", ("ド", "ﾄﾞ")),
            ("と゚", ("ト゚", "ﾄﾟ")),
            ("な", ("ナ", "ﾅ")),
            ("に", ("ニ", "ﾆ")),
            ("ぬ", ("ヌ", "ﾇ")),
            ("ね", ("ネ", "ﾈ")),
            ("の", ("ノ", "ﾉ")),
            ("は", ("ハ", "ﾊ")),
            ("ば", ("バ", "ﾊﾞ")),
            ("ぱ", ("パ", "ﾊﾟ")),
            ("ひ", ("ヒ", "ﾋ")),
            ("び", ("ビ", "ﾋﾞ")),
            ("ぴ", ("ピ", "ﾋﾟ")),
            ("ふ", ("フ", "ﾌ")),
            ("ぶ", ("ブ", "ﾌﾞ")),
            ("ぷ", ("プ", "ﾌﾟ")),
            ("へ", ("ヘ", "ﾍ")),
            ("べ", ("ベ", "ﾍﾞ")),
            ("ぺ", ("ペ", "ﾍﾟ")),
            ("ほ", ("ホ", "ﾎ")),
            ("ぼ", ("ボ", "ﾎﾞ")),
            ("ぽ", ("ポ", "ﾎﾟ")),
            ("ま", ("マ", "ﾏ")),
            ("み", ("ミ", "ﾐ")),
            ("む", ("ム", "ﾑ")),
            ("め", ("メ", "ﾒ")),
            ("も", ("モ", "ﾓ")),
            ("や", ("ヤ", "ﾔ")),
            ("ゃ", ("ャ", "ｬ")),
            ("ゆ", ("ユ", "ﾕ")),
            ("ゅ", ("ュ", "ｭ")),
            ("よ", ("ヨ", "ﾖ")),
            ("ょ", ("ョ", "ｮ")),
            ("ら", ("ラ", "ﾗ")),
            ("ら゚", ("ラ゚", "ﾗﾟ")),
            ("り", ("リ", "ﾘ")),
            ("り゚", ("リ゚", "ﾘﾟ")),
            ("る", ("ル", "ﾙ")),
            ("る゚", ("ル゚", "ﾙﾟ")),
            ("れ", ("レ", "ﾚ")),
            ("れ゚", ("レ゚", "ﾚﾟ")),
            ("ろ", ("ロ", "ﾛ")),
            ("ろ゚", ("ロ゚", "ﾛﾟ")),
            ("わ", ("ワ", "ﾜ")),
            ("ゎ", ("ヮ", "ﾜ")),
            ("ゐ", ("ヰ", "ｲ")),
            ("ゑ", ("ヱ", "ｴ")),
            ("を", ("ヲ", "ｦ")),
            ("ん", ("ン", "ﾝ")),
        ])
    });

pub fn to_katakana(s: &str) -> String {
    let mut result = String::new();

    for c in s.chars() {
        if let Some(&(katakana, _)) = KANA_MAP.get(&c.to_string().as_str()) {
            result.push_str(katakana);
        } else {
            result.push(c);
        }
    }

    result
}

pub fn to_half_katakana(s: &str) -> String {
    let mut result = String::new();

    for c in s.chars() {
        if let Some(half) = half_kana_symbol(c) {
            result.push(half);
            continue;
        }
        let c = to_halfwidth(&c.to_string()).chars().next().unwrap_or(c);

        if let Some(&(_, hankaku_katakana)) = KANA_MAP.get(&c.to_string().as_str()) {
            result.push_str(hankaku_katakana);
        } else {
            result.push(c);
        }
    }

    result
}

/// 半角カナの記号（U+FF61〜U+FF65、U+FF70）になる全角の記号。
fn half_kana_symbol(c: char) -> Option<char> {
    Some(match c {
        '。' => '｡',
        '「' => '｢',
        '」' => '｣',
        '、' => '､',
        '・' => '･',
        'ー' => 'ｰ',
        _ => return None,
    })
}

/// F6〜F10 で表示する文字列。`shown` は、直前の F キーで表示している文字列。
///
/// F9・F10 は、続けて押すと打ったとおり → 大文字 → 先頭だけ大文字 → 小文字の順に切り替える。
/// `progressive`（Microsoft IME）では、続けて押すと、F6 は先頭から 1 字ずつカタカナに、
/// F7・F8 は末尾から 1 字ずつひらがなに戻す。
pub fn form_text(
    kind: SetTextType,
    reading: &str,
    input: &str,
    shown: Option<&str>,
    progressive: bool,
) -> String {
    let chars: Vec<char> = reading.chars().collect();
    let count = chars.len();
    let split = |at: usize| {
        let (head, tail) = chars.split_at(at.min(count));
        (
            head.iter().collect::<String>(),
            tail.iter().collect::<String>(),
        )
    };
    let step = |first: String, mix: &dyn Fn(usize) -> String| {
        let Some(shown) = shown.filter(|_| progressive) else {
            return first;
        };
        match (0..count).rev().find(|&k| mix(k) == shown) {
            Some(k) if mix(k + 1) != shown => mix(k + 1),
            _ => first,
        }
    };
    match kind {
        SetTextType::Hiragana => step(reading.to_string(), &|k| {
            let (head, tail) = split(k);
            to_katakana(&head) + &tail
        }),
        SetTextType::Katakana => step(to_katakana(reading), &|k| {
            let (head, tail) = split(count.saturating_sub(k));
            to_katakana(&head) + &tail
        }),
        SetTextType::HalfKatakana => step(to_half_katakana(reading), &|k| {
            let (head, tail) = split(count.saturating_sub(k));
            to_half_katakana(&head) + &tail
        }),
        SetTextType::FullLatin => next_case(&to_halfwidth(input), shown, full_latin),
        SetTextType::HalfLatin => next_case(&to_halfwidth(input), shown, str::to_string),
    }
}

/// 全角英数。`to_fullwidth` が変えない大文字と数字も全角にする。かなの句読点などになる記号は、
/// 打ったとおりの記号の全角にする（「3.14」を「３。１４」にしない）。
fn full_latin(text: &str) -> String {
    let symbols: String = text
        .chars()
        .map(|c| match c {
            ',' | '-' | '.' | '/' | '[' | ']' => char::from_u32(u32::from(c) + 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect();
    to_fullwidth(&symbols, true)
        .chars()
        .map(|c| match c {
            'A'..='Z' | '0'..='9' => char::from_u32(u32::from(c) + 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn next_case(typed: &str, shown: Option<&str>, width: impl Fn(&str) -> String) -> String {
    let lower = typed.to_ascii_lowercase();
    let upper = typed.to_ascii_uppercase();
    let mut rest = lower.chars();
    let capitalized: String = rest
        .next()
        .map(|first| first.to_ascii_uppercase())
        .into_iter()
        .chain(rest)
        .collect();
    let is = |text: &str| shown == Some(width(text).as_str());
    let next = if is(typed) && typed != upper || is(&lower) {
        &upper
    } else if is(&upper) && upper != capitalized {
        &capitalized
    } else if is(&upper) || is(&capitalized) {
        &lower
    } else {
        typed
    };
    width(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(kind: SetTextType, times: usize, progressive: bool) -> Vec<String> {
        let mut shown: Option<String> = None;
        (0..times)
            .map(|_| {
                let text = form_text(kind, "てんき", "tenki", shown.as_deref(), progressive);
                shown = Some(text.clone());
                text
            })
            .collect()
    }

    #[test]
    fn half_katakana_keeps_the_kana_symbols() {
        assert_eq!(to_half_katakana("らーめん、。・「」"), "ﾗｰﾒﾝ､｡･｢｣");
        assert_eq!(to_half_katakana("がっこう"), "ｶﾞｯｺｳ");
        assert_eq!(to_katakana("らーめん"), "ラーメン");
        assert_eq!(
            form_text(SetTextType::HalfKatakana, "らーめん", "raamen", None, false),
            "ﾗｰﾒﾝ"
        );
        assert_eq!(
            form_text(SetTextType::HalfLatin, "らーめん", "ra-men", None, false),
            "ra-men"
        );
    }

    #[test]
    fn full_latin_keeps_the_typed_symbols() {
        let mut shown: Option<String> = None;
        for expected in [
            "ｒａ－ｍｅｎ",
            "ＲＡ－ＭＥＮ",
            "Ｒａ－ｍｅｎ",
            "ｒａ－ｍｅｎ",
        ] {
            let text = form_text(
                SetTextType::FullLatin,
                "らーめん",
                "ra-men",
                shown.as_deref(),
                false,
            );
            assert_eq!(text, expected);
            shown = Some(text);
        }
        assert_eq!(full_latin("3.14,[a/b]"), "３．１４，［ａ／ｂ］");
        assert_eq!(full_latin("\"'\\"), "”’￥");
    }

    #[test]
    fn repeating_a_function_key_cycles_the_form() {
        assert_eq!(
            press(SetTextType::HalfLatin, 5, false),
            ["tenki", "TENKI", "Tenki", "tenki", "TENKI"]
        );
        assert_eq!(
            press(SetTextType::FullLatin, 2, false),
            ["ｔｅｎｋｉ", "ＴＥＮＫＩ"]
        );
        assert_eq!(
            press(SetTextType::Katakana, 5, true),
            ["テンキ", "テンき", "テんき", "てんき", "テンキ"]
        );
        assert_eq!(
            press(SetTextType::Hiragana, 5, true),
            ["てんき", "テんき", "テンき", "テンキ", "てんき"]
        );
        assert_eq!(press(SetTextType::Katakana, 2, false), ["テンキ", "テンキ"]);
    }
}
