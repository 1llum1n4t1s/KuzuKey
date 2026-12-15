//! ユーザー辞書のインポートとエクスポート。Microsoft IME・Google 日本語入力（Mozc）・ATOK の
//! タブ区切りのテキスト（読み・語句・品詞・コメント）を読み書きする。
//!
//! ここはファイルにもダイアログにも触れない。ファイルの選択と読み書きは lib.rs のコマンドが行う。

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use shared::user_dictionary::{UserWord, MAX_ENTRIES};

/// 読み込むファイルの上限。最大の長さの 10 万語を書き出した大きさ（形式と文字によって約 80〜106 MB）が入る値にする。
pub const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    MicrosoftIme,
    Google,
    Atok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TextEncoding {
    #[serde(rename = "UTF-8")]
    Utf8,
    #[serde(rename = "UTF-16LE")]
    Utf16Le,
    #[serde(rename = "UTF-16BE")]
    Utf16Be,
    #[serde(rename = "Shift_JIS")]
    ShiftJis,
}

/// 書き出す品詞名。(KuzuKey の品詞, Microsoft IME, Google, ATOK)
const POS_NAMES: [(&str, &str, &str, &str); 8] = [
    ("noun", "名詞", "名詞", "名詞"),
    ("proper-noun", "固有名詞", "固有名詞", "固有一般"),
    ("person", "人名", "人名", "固有人他"),
    ("surname", "姓", "姓", "固有人姓"),
    ("given-name", "名", "名", "固有人名"),
    ("place", "地名その他", "地名", "固有地名"),
    ("organization", "組織", "組織", "固有組織"),
    ("short-reading", "短縮よみ", "短縮よみ", "短縮読み"),
];

/// 取り込む品詞名の扱い。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosMatch {
    Mapped(&'static str),
    /// KuzuKey に同じ品詞が無いので、名詞にする。
    AsNoun,
    /// 抑制単語など。名詞にすると逆の働きになる。
    Special,
    /// 動詞・形容詞など、名詞にできない品詞。
    Unsupported,
    Unknown,
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
    String::from_utf16(&units).ok()
}

/// BOM、UTF-8、Shift_JIS（CP932）の順に判定する。判別できなければ `None`。
pub fn decode(bytes: &[u8]) -> Option<(String, TextEncoding)> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        let text = std::str::from_utf8(rest).ok()?;
        return Some((text.to_string(), TextEncoding::Utf8));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, u16::from_le_bytes).map(|text| (text, TextEncoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, u16::from_be_bytes).map(|text| (text, TextEncoding::Utf16Be));
    }
    // BOM の無い UTF-16 は UTF-8 としても読めてしまうので、NUL があれば判別できないものにする
    if bytes.contains(&0) {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some((text.to_string(), TextEncoding::Utf8));
    }
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|text| (text.into_owned(), TextEncoding::ShiftJis))
}

/// 半角カナ（U+FF66〜U+FF9D）に対応する全角カナ。
const WIDE_KANA: &str =
    "ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";

/// 濁点（`voiced`）か半濁点の付いた字が、元の字から何番目にあるか。付かない字は 0。
fn mark_step(kana: char, voiced: bool) -> u32 {
    const VOICEABLE: &str =
        "かきくけこさしすせそたちつてとはひふへほカキクケコサシスセソタチツテトハヒフヘホ";
    if !voiced {
        return if "はひふへほハヒフヘホ".contains(kana) {
            2
        } else {
            0
        };
    }
    match kana {
        'う' | 'ウ' => 'ゔ' as u32 - 'う' as u32,
        _ if VOICEABLE.contains(kana) => 1,
        _ => 0,
    }
}

/// 半角カナと半角の中黒を全角にする。濁点と半濁点（半角・全角・結合文字）は前のかなと合わせる。
/// Shift_JIS には「ゔ」が無いので、ATOK などの辞書は読みを「う゛」と書く。
fn widen_kana(text: &str) -> String {
    let mut wide = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{FF65}' => wide.push('・'),
            '\u{FF66}'..='\u{FF9D}' => wide.extend(WIDE_KANA.chars().nth(c as usize - 0xFF66)),
            '\u{FF9E}' | '\u{FF9F}' | '\u{3099}'..='\u{309C}' => {
                let previous = wide.pop();
                let voiced = matches!(c, '\u{FF9E}' | '\u{3099}' | '\u{309B}');
                let step = previous.map_or(0, |p| mark_step(p, voiced));
                match previous.and_then(|p| char::from_u32(p as u32 + step)) {
                    Some(composed) if step > 0 => wide.push(composed),
                    _ => {
                        wide.extend(previous);
                        wide.push(c);
                    }
                }
            }
            _ => wide.push(c),
        }
    }
    wide
}

/// Mozc と同じ整え方。全角英数を半角に、半角カナを全角にし、`:` から後ろと末尾の `$`・`*` を外す。
fn normalize_pos(raw: &str) -> String {
    let narrow: String = widen_kana(raw.trim())
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect();
    let name = narrow.split(':').next().unwrap_or_default();
    name.trim_end_matches(['$', '*']).trim().to_string()
}

/// ATOK の品詞番号。
fn atok_number(number: u32) -> PosMatch {
    match number {
        1 => PosMatch::Mapped("noun"),
        7 | 8 => PosMatch::Mapped("proper-noun"),
        4 => PosMatch::Mapped("person"),
        2 => PosMatch::Mapped("surname"),
        3 => PosMatch::Mapped("given-name"),
        5 => PosMatch::Mapped("place"),
        6 => PosMatch::Mapped("organization"),
        74 => PosMatch::Mapped("short-reading"),
        9..=18 | 39..=41 | 70 => PosMatch::AsNoun,
        20 | 22..=38 | 42..=69 => PosMatch::Unsupported,
        _ => PosMatch::Unknown,
    }
}

/// 3 製品の品詞名（ATOK と判定したファイルでは品詞番号も）を KuzuKey の品詞にする。
fn map_pos(raw: &str, numeric: bool) -> PosMatch {
    let name = normalize_pos(raw);
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
        return match name.parse() {
            Ok(number) if numeric => atok_number(number),
            _ => PosMatch::Unknown,
        };
    }
    match name.as_str() {
        "名詞" | "品詞なし" => PosMatch::Mapped("noun"),
        "固有名詞" | "物品" | "固有一般" | "固有商品" => {
            PosMatch::Mapped("proper-noun")
        }
        "人名" | "固有人他" => PosMatch::Mapped("person"),
        "姓" | "固有人姓" => PosMatch::Mapped("surname"),
        "名" | "固有人名" => PosMatch::Mapped("given-name"),
        "地名その他" | "地名" | "国" | "県" | "郡" | "区" | "市" | "町" | "村" | "駅"
        | "固有地名" => PosMatch::Mapped("place"),
        "組織" | "社名" | "建築物" | "固有組織" => PosMatch::Mapped("organization"),
        "短縮よみ" | "短縮読み" => PosMatch::Mapped("short-reading"),
        ""
        | "さ変名詞"
        | "ざ変名詞"
        | "形動名詞"
        | "副詞的名詞"
        | "さ変形動名詞"
        | "名詞サ変"
        | "名詞ザ変"
        | "名詞形動"
        | "名サ形動"
        | "形容動詞"
        | "形動タリ"
        | "代名詞"
        | "人称代名詞"
        | "指示代名詞"
        | "数"
        | "数量"
        | "数詞"
        | "副詞"
        | "連体詞"
        | "接続詞"
        | "感動詞"
        | "独立語"
        | "慣用句"
        | "単漢字"
        | "その他自立語"
        | "短縮語"
        | "解析不能文字"
        | "顔文字"
        | "顔"
        | "記号"
        | "英字"
        | "アルファベット"
        | "句読点"
        | "複合語" => PosMatch::AsNoun,
        "抑制単語" | "サジェストのみ" => PosMatch::Special,
        other
            if [
                "動詞",
                "五段",
                "四段",
                "一段",
                "変格",
                "形容詞",
                "接頭",
                "接尾",
                "助数詞",
                "冠数詞",
                "終助詞",
            ]
            .iter()
            .any(|part| other.contains(part)) =>
        {
            PosMatch::Unsupported
        }
        _ => PosMatch::Unknown,
    }
}

type Key = (String, String, String);

/// 同じ（読み, 語句, 品詞）は同じ語。
fn key(word: &UserWord) -> Key {
    (word.reading.clone(), word.word.clone(), word.pos.clone())
}

#[derive(Debug, Default)]
pub struct Parsed {
    /// 見出しから分かった形式。見出しが無ければ `None`。
    pub detected: Option<Format>,
    /// 2 列以上ある行の数。
    pub data_lines: usize,
    /// 使える語。ファイル内の重複は除いてある。
    pub words: Vec<UserWord>,
    /// `words` のうち、品詞を名詞に変えた語。
    as_noun: HashSet<Key>,
    pub duplicates: usize,
    /// 除いた行の、理由ごとの数。
    pub excluded: BTreeMap<&'static str, usize>,
}

fn detect(first_line: &str) -> Option<Format> {
    let first_line = first_line.to_ascii_lowercase();
    if first_line.starts_with("!!atok_tango_text_header") || first_line.starts_with("!!dicut") {
        Some(Format::Atok)
    } else if first_line.starts_with("!microsoft ime") {
        Some(Format::MicrosoftIme)
    } else {
        None
    }
}

/// 1 行を語にする。使えなければ理由を返す。語と、品詞を名詞に変えたかを返す。
fn parse_line(columns: &[&str], numeric: bool) -> Result<(UserWord, bool), &'static str> {
    let &[reading, word, ..] = columns else {
        return Err("列が足りない");
    };
    // 入力フォーム向けの sanitized の文言を出さないように、先に判定する
    if reading.trim().is_empty() || word.trim().is_empty() {
        return Err("読みか語句が空");
    }
    let (pos, as_noun) = match map_pos(columns.get(2).copied().unwrap_or_default(), numeric) {
        PosMatch::Mapped(pos) => (pos, false),
        PosMatch::AsNoun => ("noun", true),
        PosMatch::Special => return Err("抑制単語など（KuzuKey に無い働き）"),
        PosMatch::Unsupported => return Err("対応していない品詞"),
        PosMatch::Unknown => return Err("品詞を判別できない"),
    };
    let word = UserWord {
        reading: widen_kana(reading),
        word: word.to_string(),
        pos: pos.to_string(),
        comment: columns.get(3).copied().unwrap_or_default().to_string(),
    }
    .sanitized()?;
    Ok((word, as_noun))
}

/// `!` か `#` で始まる行は、どの形式でも見出しかコメント（読みはこの 2 つで始まらない）。
pub fn parse(text: &str) -> Parsed {
    let lines = || text.split(['\r', '\n']);
    let mut parsed = Parsed {
        detected: lines().next().and_then(detect),
        ..Parsed::default()
    };
    let numeric = parsed.detected == Some(Format::Atok);
    let mut seen = HashSet::new();
    for line in lines() {
        if line.trim().is_empty() || line.starts_with(['!', '#']) {
            continue;
        }
        // 使うのは 4 列目まで。タブの多い行で、列の分だけメモリを使わないようにする
        let columns: Vec<&str> = line.splitn(5, '\t').collect();
        if columns.len() >= 2 {
            parsed.data_lines += 1;
        }
        match parse_line(&columns, numeric) {
            Ok((word, as_noun)) => {
                if !seen.insert(key(&word)) {
                    parsed.duplicates += 1;
                    continue;
                }
                if as_noun {
                    parsed.as_noun.insert(key(&word));
                }
                parsed.words.push(word);
            }
            Err(reason) => *parsed.excluded.entry(reason).or_default() += 1,
        }
    }
    parsed
}

#[derive(Debug)]
pub struct Merge {
    /// 今の辞書の後ろに、追加する語を足したもの。
    pub entries: Vec<UserWord>,
    pub added: usize,
    pub already_registered: usize,
    pub over_limit: usize,
}

/// 今の辞書に無い語を、上限まで後ろに足す。今の語の位置は変えない。
pub fn merge(current: &[UserWord], incoming: &[UserWord]) -> Merge {
    let mut entries = current.to_vec();
    let mut seen: HashSet<Key> = current.iter().map(key).collect();
    let mut already_registered = 0;
    let mut over_limit = 0;
    for word in incoming {
        if !seen.insert(key(word)) {
            already_registered += 1;
        } else if entries.len() >= MAX_ENTRIES {
            over_limit += 1;
        } else {
            entries.push(word.clone());
        }
    }
    Merge {
        added: entries.len() - current.len(),
        entries,
        already_registered,
        over_limit,
    }
}

#[derive(Debug, Serialize)]
pub struct Excluded {
    pub reason: &'static str,
    pub count: usize,
}

/// 追加する前に、画面で確かめる内容。
#[derive(Debug, Serialize)]
pub struct ImportPreview {
    pub file_name: String,
    pub format: Option<Format>,
    pub encoding: TextEncoding,
    /// 追加する語。
    pub words: Vec<UserWord>,
    /// `words` のうち、品詞を名詞に変えた語の数。
    pub as_noun: usize,
    pub already_registered: usize,
    pub duplicates: usize,
    pub over_limit: usize,
    pub excluded: Vec<Excluded>,
    /// 辞書に登録できる語の数。
    pub max: usize,
}

/// ファイルの中身を読み、今の辞書に追加する内容を調べる。
pub fn preview(
    file_name: String,
    bytes: &[u8],
    current: &[UserWord],
) -> Result<ImportPreview, String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    if bytes.is_empty() {
        return Err("ファイルが空です".to_string());
    }
    let (text, encoding) = decode(bytes).ok_or(
        "文字コードを判別できませんでした。UTF-8・UTF-16（BOM 付き）・Shift_JIS のファイルを選んでください",
    )?;
    let parsed = parse(&text);
    if parsed.data_lines == 0 {
        return Err(
            "単語の行が見つかりません。各 IME で書き出したタブ区切りのテキストを選んでください"
                .to_string(),
        );
    }
    let mut merged = merge(current, &parsed.words);
    if merged.added == 0 && merged.over_limit > 0 {
        return Err(format!("すでに {MAX_ENTRIES} 語あるため追加できません"));
    }
    let words = merged.entries.split_off(current.len());
    Ok(ImportPreview {
        file_name,
        format: parsed.detected,
        encoding,
        as_noun: words
            .iter()
            .filter(|word| parsed.as_noun.contains(&key(word)))
            .count(),
        words,
        already_registered: merged.already_registered,
        duplicates: parsed.duplicates,
        over_limit: merged.over_limit,
        excluded: parsed
            .excluded
            .into_iter()
            .map(|(reason, count)| Excluded { reason, count })
            .collect(),
        max: MAX_ENTRIES,
    })
}

pub fn too_large() -> String {
    format!(
        "ファイルが大きすぎます（{} MB まで）",
        MAX_FILE_BYTES / 1024 / 1024
    )
}

fn pos_name(format: Format, pos: &str) -> &'static str {
    let (_, microsoft, google, atok) = POS_NAMES
        .iter()
        .find(|names| names.0 == pos)
        .copied()
        .unwrap_or(POS_NAMES[0]);
    match format {
        Format::MicrosoftIme => microsoft,
        Format::Google => google,
        Format::Atok => atok,
    }
}

/// 各製品が取り込める形にする。Microsoft IME と ATOK は BOM 付きの UTF-16LE、Google は BOM 付きの UTF-8。
pub fn generate(format: Format, words: &[UserWord]) -> Vec<u8> {
    let mut text = String::from(match format {
        Format::MicrosoftIme => {
            "!Microsoft IME Dictionary Tool\r\n!Version:\r\n!Format:WORDLIST\r\n\
             !User Dictionary Name: KuzuKey\r\n!Output File Name:\r\n!DateTime:\r\n\r\n"
        }
        Format::Google => "",
        Format::Atok => "!!ATOK_TANGO_TEXT_HEADER_1\r\n",
    });
    for word in words {
        let pos = pos_name(format, &word.pos);
        // ATOK の辞書の書き方に合わせる（Shift_JIS に無い「ゔ」は「う゛」）
        let reading = match format {
            Format::Atok => word.reading.replace('ゔ', "う゛"),
            _ => word.reading.clone(),
        };
        text.extend([&reading, "\t", &word.word, "\t", pos]);
        // Google は 4 列目を常に書き、他の 2 つはコメントがあるときだけ書く
        if format == Format::Google || !word.comment.is_empty() {
            text.extend(["\t", &word.comment]);
        }
        text.push_str("\r\n");
    }
    match format {
        // Mozc は BOM が無いと文字コードを推定するので、顔文字などが多いと Shift_JIS と誤る
        Format::Google => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        Format::MicrosoftIme | Format::Atok => std::iter::once(0xFEFF)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect(),
    }
}

/// ATOK が登録できない恐れのある読みの語の数。読みは 32 文字まで（濁点・半濁点の付く字は 2 文字）で、
/// 長音では始められない。
pub fn atok_risky(words: &[UserWord]) -> usize {
    const VOICED: &str = "がぎぐげござじずぜぞだぢづでどばびぶべぼぱぴぷぺぽゔ";
    words
        .iter()
        .filter(|word| {
            let length: usize = word
                .reading
                .chars()
                .map(|c| if VOICED.contains(c) { 2 } else { 1 })
                .sum();
            length > 32 || word.reading.starts_with('ー')
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(reading: &str, word: &str, pos: &str, comment: &str) -> UserWord {
        UserWord {
            reading: reading.into(),
            word: word.into(),
            pos: pos.into(),
            comment: comment.into(),
        }
    }

    #[test]
    fn half_width_kana_becomes_full_width() {
        for (input, expected) in [
            ("ｱｲｳｴｵﾜｦﾝ", "アイウエオワヲン"),
            ("ｶﾞｯｺｳ", "ガッコウ"),
            ("ﾊﾟﾋﾞﾎﾟ", "パビポ"),
            ("ｳﾞｧｲｵﾘﾝ", "ヴァイオリン"),
            ("ｰｬ", "ーャ"),
            ("ｴﾌ･ｴﾌ", "エフ・エフ"),
            ("う゛ぃおら", "ゔぃおら"),
            ("か\u{3099}は\u{309C}ウ゛", "がぱヴ"),
            // 合わせる相手の無い濁点・半濁点は、そのまま残す（読みなら除外になる）
            ("あ゛", "あ゛"),
            ("ｱﾞ", "アﾞ"),
            ("ﾜﾟ", "ワﾟ"),
            ("ﾞﾟ", "ﾞﾟ"),
            ("らいとABC漢", "らいとABC漢"),
        ] {
            assert_eq!(widen_kana(input), expected, "{input}");
        }
    }

    #[test]
    fn lines_become_words_and_unusable_lines_are_counted_by_reason() {
        const SPECIAL: &str = "抑制単語など（KuzuKey に無い働き）";
        const UNSUPPORTED: &str = "対応していない品詞";
        const UNKNOWN: &str = "品詞を判別できない";
        const COLUMNS: &str = "列が足りない";
        const READING: &str = "読みに使えるのは、ひらがな、長音（ー）、中黒（・）だけです";
        let long_reading = "あ".repeat(61);
        let long_comment = "あ".repeat(101);
        let limits = format!(
            "ヴぁいおりん\t弦\t名詞\nｶﾞｯｺｳ\t学舎\t名詞\nabc\t英\t名詞\n\
             {long_reading}\t長\t名詞\nあ\t亜\t名詞\t{long_comment}\n"
        );

        struct Case<'a> {
            name: &'a str,
            text: &'a str,
            detected: Option<Format>,
            data_lines: usize,
            words: Vec<UserWord>,
            as_noun: usize,
            duplicates: usize,
            excluded: Vec<(&'a str, usize)>,
        }
        let cases = [
            Case {
                name: "Microsoft IME の見出しと品詞",
                text: "!Microsoft IME Dictionary Tool\r\n!Version:\r\n!Format:WORDLIST\r\n\r\n\
                       らいと\t雷斗\t地名その他\tメモ\r\nみなも\t水面\t姓\r\nそらね\t空音\t人名\r\n\
                       かぶ\t(株)\t短縮よみ\r\nばつ\t罰点\t抑制単語\r\nはしる\t走る\tら行五段\r\n",
                detected: Some(Format::MicrosoftIme),
                data_lines: 6,
                words: vec![
                    word("らいと", "雷斗", "place", "メモ"),
                    word("みなも", "水面", "surname", ""),
                    word("そらね", "空音", "person", ""),
                    word("かぶ", "(株)", "short-reading", ""),
                ],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![(UNSUPPORTED, 1), (SPECIAL, 1)],
            },
            Case {
                name: "Google（改行は CR だけ）",
                text: "らいと\t雷斗\t地名\t\r#メモ\rみなも\tMinamo\t組織\tメモ\r\
                       てすと\tテスト\tサジェストのみ\t\rかく\t書\t動詞カ行五段\t\r",
                detected: None,
                data_lines: 4,
                words: vec![
                    word("らいと", "雷斗", "place", ""),
                    word("みなも", "Minamo", "organization", "メモ"),
                ],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![(UNSUPPORTED, 1), (SPECIAL, 1)],
            },
            Case {
                name: "ATOK の注釈、品詞番号、列の省略",
                text: "!!ATOK_TANGO_TEXT_HEADER_1\r\n!!注釈\r\nらいと\t雷斗\t固有商品\t商品名\tしない\t\r\n\
                       みなも\t水面\t固有人姓*\r\n!!途中の注釈\r\nそらね\t空音\t3\r\n\
                       くもい\t雲居工房\t短縮読み\r\nゆうびん\t〒\r\nかく\t書\t23\r\n",
                detected: Some(Format::Atok),
                data_lines: 6,
                words: vec![
                    word("らいと", "雷斗", "proper-noun", "商品名"),
                    word("みなも", "水面", "surname", ""),
                    word("そらね", "空音", "given-name", ""),
                    word("くもい", "雲居工房", "short-reading", ""),
                    word("ゆうびん", "〒", "noun", ""),
                ],
                as_noun: 1,
                duplicates: 0,
                excluded: vec![(UNSUPPORTED, 1)],
            },
            Case {
                name: "ATOK でなければ、数字の品詞は判別できない",
                text: "あ\t亜\t1\n",
                detected: None,
                data_lines: 1,
                words: vec![],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![(UNKNOWN, 1)],
            },
            Case {
                name: "品詞名の整え方と、品詞番号の割り当て",
                text: "!!DICUT11\nあ\t一\t名詞$\nあ\t二\t名詞:ja-JP\nあ\t三\t１５\nあ\t四\t固有人姓$*\n\
                       あ\t五\tさ変名詞\nあ\t六\t形容動詞\nあ\t七\t感動詞\nあ\t八\t接尾一般\n\
                       あ\t九\t形容詞\nあ\t十\t謎\nあ\t百\t99\n",
                detected: Some(Format::Atok),
                data_lines: 11,
                words: vec![
                    word("あ", "一", "noun", ""),
                    word("あ", "二", "noun", ""),
                    word("あ", "三", "noun", ""),
                    word("あ", "四", "surname", ""),
                    word("あ", "五", "noun", ""),
                    word("あ", "六", "noun", ""),
                    word("あ", "七", "noun", ""),
                ],
                as_noun: 4,
                duplicates: 0,
                excluded: vec![(UNKNOWN, 2), (UNSUPPORTED, 2)],
            },
            Case {
                name: "読みの整形と長さの制限",
                text: &limits,
                detected: None,
                data_lines: 5,
                words: vec![
                    word("ゔぁいおりん", "弦", "noun", ""),
                    word("がっこう", "学舎", "noun", ""),
                ],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![
                    ("コメントが長すぎるか、使えない文字を含みます", 1),
                    (READING, 1),
                    ("読みが長すぎます", 1),
                ],
            },
            Case {
                name: "ファイル内の重複は 1 つにし、品詞が違えば別の語",
                text: "あ\t亜\t名詞\nあ\t亜\t名詞\tメモ\nア\t亜\t名詞\nあ\t亜\t人名\n",
                detected: None,
                data_lines: 4,
                words: vec![word("あ", "亜", "noun", ""), word("あ", "亜", "person", "")],
                as_noun: 0,
                duplicates: 2,
                excluded: vec![],
            },
            Case {
                name: "見出しとコメントだけ",
                text: "!Microsoft IME Dictionary Tool\n#メモ\n\n \t \n",
                detected: Some(Format::MicrosoftIme),
                data_lines: 0,
                words: vec![],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![],
            },
            Case {
                name: "タブ区切りでない",
                text: "a,b,c\n",
                detected: None,
                data_lines: 0,
                words: vec![],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![(COLUMNS, 1)],
            },
            Case {
                name: "読みか語句が空の行と、5 列目より後ろ",
                text: "\t亜\t名詞\nあ\t\t名詞\n \t亜\nあ\t亜\t名詞\tメモ\tしない\t\t\t\n",
                detected: None,
                data_lines: 4,
                words: vec![word("あ", "亜", "noun", "メモ")],
                as_noun: 0,
                duplicates: 0,
                excluded: vec![("読みか語句が空", 3)],
            },
        ];
        for case in cases {
            let parsed = parse(case.text);
            let name = case.name;
            assert_eq!(parsed.detected, case.detected, "{name}");
            assert_eq!(parsed.data_lines, case.data_lines, "{name}");
            assert_eq!(parsed.words, case.words, "{name}");
            assert_eq!(parsed.as_noun.len(), case.as_noun, "{name}");
            assert_eq!(parsed.duplicates, case.duplicates, "{name}");
            assert_eq!(
                parsed.excluded,
                case.excluded.into_iter().collect(),
                "{name}"
            );
        }
    }

    #[test]
    fn exported_bytes_have_the_expected_form_and_read_back_unchanged() {
        let mut words: Vec<UserWord> = POS_NAMES
            .iter()
            .enumerate()
            .map(|(i, names)| {
                let comment = if i % 2 == 0 { "メモ" } else { "" };
                word("らいと", &format!("語{i}"), names.0, comment)
            })
            .collect();
        words.push(word("ゔぃおら", "弦楽", "noun", ""));
        for (format, bom, start, encoding) in [
            (
                Format::MicrosoftIme,
                &b"\xFF\xFE"[..],
                "!Microsoft IME Dictionary Tool\r\n",
                TextEncoding::Utf16Le,
            ),
            (
                Format::Google,
                &b"\xEF\xBB\xBF"[..],
                "らいと\t語0\t名詞\tメモ\r\nらいと\t語1\t固有名詞\t\r\n",
                TextEncoding::Utf8,
            ),
            (
                Format::Atok,
                &b"\xFF\xFE"[..],
                "!!ATOK_TANGO_TEXT_HEADER_1\r\nらいと\t語0\t名詞\tメモ\r\nらいと\t語1\t固有一般\r\n",
                TextEncoding::Utf16Le,
            ),
        ] {
            let bytes = generate(format, &words);
            assert!(bytes.starts_with(bom), "{format:?}");
            let (text, detected) = decode(&bytes).unwrap();
            assert_eq!(detected, encoding, "{format:?}");
            assert!(text.starts_with(start), "{format:?}: {text}");
            assert!(text.ends_with("\r\n"), "{format:?}");
            // ATOK には「ゔ」を「う゛」と書く
            let vu = if format == Format::Atok { "う゛" } else { "ゔ" };
            assert!(text.contains(&format!("{vu}ぃおら\t")), "{format:?}");
            let parsed = parse(&text);
            assert_eq!(parsed.words, words, "{format:?}");
            assert!(parsed.excluded.is_empty(), "{format:?}");
            // Google は見出しが無いので、形式は分からない
            let header = (format != Format::Google).then_some(format);
            assert_eq!(parsed.detected, header, "{format:?}");
        }
    }
}
