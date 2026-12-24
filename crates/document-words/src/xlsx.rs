//! Excel のブック（xlsx・xlsm）のセルを文章にする。

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::ooxml::Package;

/// 全部のシートの文字のセルを、行を改行、列をタブで区切って返す。数値のセルは入らない。
/// `max_chars` 字を超えたら、そこでやめる（超えた分を含むので、呼ぶ側で長さを確かめられる）。
pub fn text(bytes: &[u8], max_chars: usize) -> Result<String, String> {
    let mut package = Package::open(bytes, "Excel のブック")?;
    package.read("xl/workbook.xml")?;
    // 文字のセルが無いブックには、共有の文字列の表が無い
    let shared = match package.read_optional("xl/sharedStrings.xml")? {
        Some(xml) => shared_strings(&xml).ok_or_else(|| package.broken())?,
        None => Vec::new(),
    };
    let mut sheets = Sheets {
        shared,
        text: String::new(),
        length: 0,
        max_chars,
    };
    for name in package.numbered("xl/worksheets/sheet") {
        if sheets.length > max_chars {
            break;
        }
        let xml = package.read(&name)?;
        sheets.parse(&xml).ok_or_else(|| package.broken())?;
    }
    Ok(sheets.text)
}

/// 共有の文字列の表。ふりがな（`rPh`）は入れない
fn shared_strings(xml: &str) -> Option<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    let mut strings = Vec::new();
    let mut current = String::new();
    let (mut in_text, mut phonetic) = (false, 0);
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => match tag.local_name().as_ref() {
                "si" => current.clear(),
                "t" => in_text = true,
                "rPh" => phonetic += 1,
                _ => {}
            },
            // 中身の無い項目も、番号がずれないように数える
            Event::Empty(tag) if tag.local_name().as_ref() == "si" => strings.push(String::new()),
            Event::End(tag) => match tag.local_name().as_ref() {
                "si" => strings.push(std::mem::take(&mut current)),
                "t" => in_text = false,
                "rPh" => phonetic -= 1,
                _ => {}
            },
            Event::Text(part) if in_text && phonetic == 0 => current.push_str(&part),
            Event::GeneralRef(_) if in_text && phonetic == 0 => current.push(' '),
            Event::Eof => return Some(strings),
            _ => {}
        }
    }
}

struct Sheets {
    shared: Vec<String>,
    text: String,
    /// `text` の字数
    length: usize,
    max_chars: usize,
}

impl Sheets {
    fn parse(&mut self, xml: &str) -> Option<()> {
        let mut reader = Reader::from_str(xml);
        // セルの種類（`t` 属性）と、その中身
        let mut kind = String::new();
        let mut value = String::new();
        let (mut in_value, mut phonetic) = (false, 0);
        while self.length <= self.max_chars {
            match reader.read_event().ok()? {
                Event::Start(tag) => match tag.local_name().as_ref() {
                    "c" => {
                        kind = tag
                            .try_get_attribute("t")
                            .ok()?
                            .map(|attribute| attribute.value.into_owned())
                            .unwrap_or_default();
                        value.clear();
                    }
                    // `v` は値、`t` はセルに直接書いた文字列
                    "v" | "t" => in_value = true,
                    "rPh" => phonetic += 1,
                    _ => {}
                },
                Event::End(tag) => match tag.local_name().as_ref() {
                    "v" | "t" => in_value = false,
                    "rPh" => phonetic -= 1,
                    "c" => self.cell(&kind, &value),
                    "row" => self.text.push('\n'),
                    _ => {}
                },
                Event::Text(part) if in_value && phonetic == 0 => value.push_str(&part),
                Event::GeneralRef(_) if in_value && phonetic == 0 => value.push(' '),
                Event::Eof => break,
                _ => {}
            }
        }
        Some(())
    }

    fn cell(&mut self, kind: &str, value: &str) {
        let word = match kind {
            "s" => value
                .parse::<usize>()
                .ok()
                .and_then(|index| self.shared.get(index))
                .map(String::as_str),
            // 直接書いた文字列と、式の結果の文字列
            "str" | "inlineStr" => Some(value),
            _ => None,
        };
        if let Some(word) = word.filter(|word| !word.is_empty()) {
            self.length += word.chars().count() + 1;
            self.text.push_str(word);
            self.text.push('\t');
        }
    }
}
