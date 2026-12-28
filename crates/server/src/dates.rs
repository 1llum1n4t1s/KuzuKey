//! 「きょう」「らいねん」などの読みに出す日付の候補。

/// 令和の年は、西暦からこの数を引いたもの
const REIWA_OFFSET: i64 = 2018;
/// 1 年を通して令和の、最初の年
const FIRST_WHOLE_REIWA_YEAR: i64 = 2020;

/// 読み `reading` が指す日か年の、日付の表記。ほかの読みでは空。
pub fn candidates(reading: &str) -> Vec<String> {
    let reading = &finished(reading);
    // 打鍵ごとに呼ばれるので、日付を指す読みのときだけ時計を見る
    if days(reading).is_none() && years(reading).is_none() {
        return Vec::new();
    }
    candidates_on(reading, shared::log::local_date())
}

/// `text` が、読み `reading` の日付の候補か。一覧を出してから 0 時を過ぎても分かるように、
/// 今日の日付とは比べず、日付の形だけを見る（ユーザー辞書の「KYO2」のような語とは区別する）。
pub fn is_date(reading: &str, text: &str) -> bool {
    let reading = &finished(reading);
    let shapes: &[&str] = if days(reading).is_some() {
        &["//", "年月日", "令和年月日"]
    } else if years(reading).is_some() {
        &["年", "令和年"]
    } else {
        return false;
    };
    let shape: String = text.chars().filter(|c| !c.is_ascii_digit()).collect();
    shape.len() < text.len() && shapes.contains(&shape.as_str())
}

/// 打ちかけの「n」を「ん」にした読み。
pub fn finished(reading: &str) -> String {
    reading
        .strip_suffix('n')
        .map_or_else(|| reading.to_string(), |head| format!("{head}ん"))
}

/// 今日から数えた日数。
fn days(reading: &str) -> Option<i64> {
    Some(match reading {
        "おととい" | "いっさくじつ" => -2,
        "きのう" | "さくじつ" => -1,
        "きょう" | "ほんじつ" => 0,
        "あした" | "あす" | "みょうにち" => 1,
        "あさって" => 2,
        _ => return None,
    })
}

/// 今年から数えた年数。
fn years(reading: &str) -> Option<i64> {
    Some(match reading {
        "おととし" => -2,
        "きょねん" | "さくねん" => -1,
        "ことし" | "ほんねん" => 0,
        "らいねん" => 1,
        "さらいねん" => 2,
        _ => return None,
    })
}

fn candidates_on(reading: &str, (year, month, day): (i64, i64, i64)) -> Vec<String> {
    if let Some(offset) = days(reading) {
        let (year, month, day) = moved((year, month, day), offset);
        let mut dates = vec![
            format!("{year}/{month}/{day}"),
            format!("{year}年{month}月{day}日"),
        ];
        dates.extend(reiwa(year).map(|era| format!("{era}{month}月{day}日")));
        return dates;
    }
    let Some(offset) = years(reading) else {
        return Vec::new();
    };
    let year = year + offset;
    let mut dates = vec![format!("{year}年")];
    dates.extend(reiwa(year));
    dates
}

/// 令和で書いた年。途中で元号が変わった年より前には出さない。
fn reiwa(year: i64) -> Option<String> {
    (year >= FIRST_WHOLE_REIWA_YEAR).then(|| format!("令和{}年", year - REIWA_OFFSET))
}

/// `offset` 日後（負なら前）の日付。
fn moved((mut year, mut month, day): (i64, i64, i64), offset: i64) -> (i64, i64, i64) {
    let mut day = day + offset;
    while day < 1 {
        month -= 1;
        if month < 1 {
            month = 12;
            year -= 1;
        }
        day += month_length(year, month);
    }
    while day > month_length(year, month) {
        day -= month_length(year, month);
        month += 1;
        if month > 12 {
            month = 1;
            year += 1;
        }
    }
    (year, month, day)
}

fn month_length(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_years_are_written_in_each_format() {
        let on = |reading| candidates_on(reading, (2026, 12, 1));
        assert_eq!(
            on("きょう"),
            ["2026/12/1", "2026年12月1日", "令和8年12月1日"]
        );
        assert_eq!(on("ことし"), ["2026年", "令和8年"]);
        assert_eq!(on("きょねん"), ["2025年", "令和7年"]);
        assert_eq!(on("らいねん"), ["2027年", "令和9年"]);
        assert!(on("きょうは").is_empty());
        assert_eq!(candidates_on("きょねん", (2020, 1, 1)), ["2019年"]);
    }

    #[test]
    fn a_date_listed_before_midnight_is_still_a_date() {
        for text in candidates_on("きょう", (2020, 12, 31)) {
            assert!(is_date("きょう", &text));
            assert!(!is_date("はいきょう", &text));
        }
        assert!(is_date("ことし", "令和2年"));
        assert!(!is_date("きょう", "今日"));
        assert!(!is_date("きょう", "KYO2"));
        assert!(!is_date("ことし", "年"));
    }

    #[test]
    fn a_day_crosses_months_and_years() {
        for (reading, today, expected) in [
            ("きのう", (2026, 12, 1), "2026/11/30"),
            ("きのう", (2027, 1, 1), "2026/12/31"),
            ("おととい", (2028, 3, 1), "2028/2/28"),
            ("きのう", (2028, 3, 1), "2028/2/29"),
            ("きのう", (2027, 3, 1), "2027/2/28"),
            ("あした", (2026, 12, 31), "2027/1/1"),
            ("あさって", (2027, 2, 27), "2027/3/1"),
        ] {
            assert_eq!(candidates_on(reading, today)[0], expected, "{reading}");
        }
    }
}
