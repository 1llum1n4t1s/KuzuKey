#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarIdentifier {
    Gregorian,
    Japanese,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocaleIdentifier {
    EnUS,
    JaJP,
}

use super::era_table::JAPANESE_ERAS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Civil {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millisecond: i64,
    weekday: i64,
    days: i64,
}

const GREGORIAN_CUTOVER_DAYS: i64 = -141_427;

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    if days < GREGORIAN_CUTOVER_DAYS {
        let c = days + 2_440_588 + 32_082;
        let d = (4 * c + 3).div_euclid(1461);
        let e = c - (1461 * d).div_euclid(4);
        let m = (5 * e + 2).div_euclid(153);
        let day = e - (153 * m + 2).div_euclid(5) + 1;
        let month = m + 3 - 12 * m.div_euclid(10);
        let year = d - 4800 + m.div_euclid(10);
        return (year, month, day);
    }
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn civil_at(unix_seconds: f64, utc_offset: i64) -> Civil {
    let local = unix_seconds + utc_offset as f64;
    let whole = local.floor();
    let millisecond = ((local - whole) * 1000.0).floor() as i64;
    let whole = whole as i64;
    let days = whole.div_euclid(86_400);
    let seconds_of_day = whole.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: seconds_of_day / 3600,
        minute: seconds_of_day % 3600 / 60,
        second: seconds_of_day % 60,
        millisecond,
        weekday: (days + 4).rem_euclid(7),
        days,
    }
}

fn japanese_era(civil: &Civil) -> Option<(usize, i64)> {
    let mut found = Some((0, civil.year - 644));
    for (index, &(start_days, _, _, _)) in JAPANESE_ERAS.iter().enumerate().skip(1) {
        if civil.days >= start_days {
            let (start_year, _, _) = civil_from_days(start_days);
            found = Some((index, civil.year - start_year + 1));
        }
    }
    found
}

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const EN_WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const EN_WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const EN_WEEKDAYS_NARROW: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const EN_WEEKDAYS_SHORTEST: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
const JA_WEEKDAYS_SHORT: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
const JA_WEEKDAYS: [&str; 7] = [
    "日曜日",
    "月曜日",
    "火曜日",
    "水曜日",
    "木曜日",
    "金曜日",
    "土曜日",
];

fn pad(value: i64, width: usize) -> String {
    let digits = value.unsigned_abs().to_string();
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{digits:0>width$}")
}

fn at<'a>(table: &[&'a str], index: i64) -> &'a str {
    usize::try_from(index)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or("")
}

#[derive(Clone, Debug)]
pub struct DateFormatter {
    pub locale: LocaleIdentifier,
    pub calendar: CalendarIdentifier,
    pub date_format: String,
}

impl DateFormatter {
    #[must_use]
    pub fn new(
        locale: LocaleIdentifier,
        calendar: CalendarIdentifier,
        date_format: impl Into<String>,
    ) -> Self {
        Self {
            locale,
            calendar,
            date_format: date_format.into(),
        }
    }

    #[must_use]
    pub fn string(&self, unix_seconds: f64, utc_offset: i64) -> String {
        let civil = civil_at(unix_seconds, utc_offset);
        let pattern: Vec<char> = self.date_format.chars().collect();
        let has_han_year_char = self.has_han_year_char(&pattern);
        let mut out = String::new();
        let mut i = 0;
        while let Some(&c) = pattern.get(i) {
            if c == '\'' {
                if pattern.get(i + 1) == Some(&'\'') {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                i += 1;
                while let Some(&q) = pattern.get(i) {
                    if q == '\'' {
                        if pattern.get(i + 1) == Some(&'\'') {
                            out.push('\'');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    out.push(q);
                    i += 1;
                }
                continue;
            }
            if c.is_ascii_alphabetic() {
                let mut count = 1;
                while pattern.get(i + count) == Some(&c) {
                    count += 1;
                }
                self.field(&mut out, c, count, &civil, has_han_year_char);
                i += count;
                continue;
            }
            out.push(c);
            i += 1;
        }
        out
    }

    fn has_han_year_char(&self, pattern: &[char]) -> bool {
        let mut in_quote = false;
        let mut i = 0;
        while let Some(&c) = pattern.get(i) {
            if c == '\'' {
                in_quote = !in_quote;
            } else if !in_quote && c == 'y' {
                let mut j = i;
                while pattern.get(j) == Some(&'y') {
                    j += 1;
                }
                if pattern.get(j) == Some(&'年') {
                    return true;
                }
                i = j;
                continue;
            }
            i += 1;
        }
        false
    }

    fn field(&self, out: &mut String, letter: char, count: usize, civil: &Civil, han: bool) {
        let ja = self.locale == LocaleIdentifier::JaJP;
        match letter {
            'G' => out.push_str(&self.era_name(civil, count)),
            'y' => {
                let (_, year) = self.era_and_year(civil);
                if han && self.calendar == CalendarIdentifier::Japanese && ja && year == 1 {
                    out.push('元');
                } else if han && ja && self.calendar == CalendarIdentifier::Japanese {
                    out.push_str(&year.to_string());
                } else if count == 2 {
                    out.push_str(&pad(year % 100, 2));
                } else {
                    out.push_str(&pad(year, count));
                }
            }
            'M' | 'L' => {
                let index = civil.month - 1;
                match count {
                    1 => out.push_str(&civil.month.to_string()),
                    2 => out.push_str(&pad(civil.month, 2)),
                    3 => {
                        if ja {
                            out.push_str(&format!("{}月", civil.month));
                        } else {
                            out.push_str(at(&EN_MONTHS_SHORT, index));
                        }
                    }
                    4 => {
                        if ja {
                            out.push_str(&format!("{}月", civil.month));
                        } else {
                            out.push_str(at(&EN_MONTHS, index));
                        }
                    }
                    _ => {
                        if ja {
                            out.push_str(&civil.month.to_string());
                        } else {
                            out.push_str(
                                &at(&EN_MONTHS, index).chars().take(1).collect::<String>(),
                            );
                        }
                    }
                }
            }
            'd' => out.push_str(&pad(civil.day, count)),
            'E' => {
                let index = civil.weekday;
                let name = if ja {
                    match count {
                        4 => at(&JA_WEEKDAYS, index),
                        _ => at(&JA_WEEKDAYS_SHORT, index),
                    }
                } else {
                    match count {
                        1..=3 => at(&EN_WEEKDAYS_SHORT, index),
                        4 => at(&EN_WEEKDAYS, index),
                        5 => at(&EN_WEEKDAYS_NARROW, index),
                        _ => at(&EN_WEEKDAYS_SHORTEST, index),
                    }
                };
                out.push_str(name);
            }
            'a' => {
                let pm = civil.hour >= 12;
                out.push_str(match (ja, pm) {
                    (true, false) => "午前",
                    (true, true) => "午後",
                    (false, false) => "AM",
                    (false, true) => "PM",
                });
            }
            'h' => {
                let hour = civil.hour % 12;
                out.push_str(&pad(if hour == 0 { 12 } else { hour }, count));
            }
            'H' => out.push_str(&pad(civil.hour, count)),
            'K' => out.push_str(&pad(civil.hour % 12, count)),
            'k' => out.push_str(&pad(if civil.hour == 0 { 24 } else { civil.hour }, count)),
            'm' => out.push_str(&pad(civil.minute, count)),
            's' => out.push_str(&pad(civil.second, count)),
            'S' => {
                let milli = pad(civil.millisecond, 3);
                let mut fraction: String = milli;
                while fraction.chars().count() < count {
                    fraction.push('0');
                }
                out.push_str(&fraction.chars().take(count).collect::<String>());
            }
            _ => {}
        }
    }

    fn era_and_year(&self, civil: &Civil) -> (usize, i64) {
        match self.calendar {
            CalendarIdentifier::Gregorian => {
                if civil.year >= 1 {
                    (1, civil.year)
                } else {
                    (0, 1 - civil.year)
                }
            }
            CalendarIdentifier::Japanese => japanese_era(civil).unwrap_or((0, civil.year)),
        }
    }

    fn era_name(&self, civil: &Civil, count: usize) -> String {
        let ja = self.locale == LocaleIdentifier::JaJP;
        match self.calendar {
            CalendarIdentifier::Gregorian => {
                let ad = civil.year >= 1;
                match (ja, count) {
                    (true, 5) => (if ad { "AD" } else { "BC" }).to_owned(),
                    (true, _) => (if ad { "西暦" } else { "紀元前" }).to_owned(),
                    (false, 4) => (if ad { "Anno Domini" } else { "Before Christ" }).to_owned(),
                    (false, 5) => (if ad { "A" } else { "B" }).to_owned(),
                    (false, _) => (if ad { "AD" } else { "BC" }).to_owned(),
                }
            }
            CalendarIdentifier::Japanese => match japanese_era(civil) {
                Some((index, _)) => {
                    let (_, name_ja, name_en, narrow) =
                        JAPANESE_ERAS.get(index).copied().unwrap_or_default();
                    if count == 5 && ja {
                        narrow.to_owned()
                    } else if count == 5 {
                        if index >= 232 {
                            narrow.to_owned()
                        } else {
                            name_en.to_owned()
                        }
                    } else if ja {
                        name_ja.to_owned()
                    } else {
                        name_en.to_owned()
                    }
                }
                None => String::new(),
            },
        }
    }
}
