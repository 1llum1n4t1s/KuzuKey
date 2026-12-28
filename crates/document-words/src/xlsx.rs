//! Excel のブック（xlsx・xlsm）のセルを文章にする。

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::ooxml::{numeric_reference, Package};

/// 全部のシートの文字のセルを、行を改行、列をタブで区切って返す。数値のセルは入らない。
/// `max_chars` 字を超えたら、そこでやめる（超えた分を含むので、呼ぶ側で長さを確かめられる）。
pub fn text(bytes: &[u8], max_chars: usize) -> Result<String, String> {
    let mut package = Package::open(bytes, "Excel のブック")?;
    let main = package.main_part("xl/workbook.xml");
    package.read(&main)?;
    let (folder, file) = main.split_at(main.rfind('/').map_or(0, |slash| slash + 1));
    // 文字のセルが無いブックには、共有の文字列の表が無い
    let relationships = package.relationships(folder, file);
    let mut default = format!("{folder}sharedStrings.xml");
    if package.find(&default).is_none() {
        default = "xl/sharedStrings.xml".to_string();
    }
    let table = package.part(&relationships, "/sharedStrings", &default);
    let shared = match package.read_optional(&table)? {
        Some(xml) => shared_strings(&xml).ok_or_else(|| package.broken())?,
        None => Vec::new(),
    };
    let mut sheets = Sheets {
        shared,
        text: String::new(),
        length: 0,
        max_chars,
    };
    let beside = format!("{folder}worksheets/sheet");
    let sheet_names = package.parts(
        &relationships,
        "/worksheet",
        &[&beside, "xl/worksheets/sheet"],
    );
    for name in sheet_names {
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
            Event::CData(part) if in_text && phonetic == 0 => current.push_str(&part),
            Event::GeneralRef(reference) if in_text && phonetic == 0 => {
                current.push(numeric_reference(&reference).unwrap_or(' '));
            }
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
                    "c" => self.cell(&kind, &value)?,
                    "row" => self.text.push('\n'),
                    _ => {}
                },
                Event::Text(part) if in_value && phonetic == 0 => value.push_str(&part),
                Event::CData(part) if in_value && phonetic == 0 => value.push_str(&part),
                Event::GeneralRef(reference) if in_value && phonetic == 0 => {
                    value.push(numeric_reference(&reference).unwrap_or(' '));
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Some(())
    }

    /// 共有の文字列の番号が、数値でないか表の外なら `None`
    fn cell(&mut self, kind: &str, value: &str) -> Option<()> {
        let word = match kind {
            "s" => match value.trim() {
                "" => None,
                index => Some(self.shared.get(index.parse::<usize>().ok()?)?.as_str()),
            },
            // 直接書いた文字列と、式の結果の文字列
            "str" | "inlineStr" => Some(value),
            _ => None,
        };
        if let Some(word) = word.filter(|word| !word.is_empty()) {
            self.length += word.chars().count() + 1;
            self.text.push_str(word);
            self.text.push('\t');
        }
        Some(())
    }
}
