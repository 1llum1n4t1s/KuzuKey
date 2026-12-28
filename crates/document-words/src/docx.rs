//! Word 文書（docx）の本文を文章にする。

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::ooxml::{numeric_reference, Package};

/// 本文の段落を、1 行ずつにして返す。ルビは「葛餅（くずもち）」の形にする。
/// ヘッダー・脚注・コメントと、変更履歴で消した文字は入らない。
pub fn text(bytes: &[u8]) -> Result<String, String> {
    let mut package = Package::open(bytes, "Word 文書")?;
    let name = package.main_part("word/document.xml");
    let xml = package.read(&name)?;
    parse(&xml).ok_or_else(|| package.broken())
}

fn parse(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut text = String::new();
    // 今の `<w:t>` の中か、ルビの読みの部分か、本文が二重になる部分の深さ。二重になるのは、古い Word
    // 向けに同じ内容を繰り返した部分（`mc:Fallback`）と、変更履歴の移動前（`w:moveFrom`）
    let (mut in_text, mut in_ruby, mut skipped) = (false, false, 0);
    let mut ruby = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => match tag.name().as_ref() {
                "w:t" => in_text = true,
                "w:rt" => in_ruby = true,
                "mc:Fallback" | "w:moveFrom" => skipped += 1,
                _ => {}
            },
            Event::Empty(tag) if skipped == 0 => match tag.name().as_ref() {
                "w:br" | "w:cr" => text.push('\n'),
                "w:tab" => text.push('\t'),
                _ => {}
            },
            Event::End(tag) => match tag.name().as_ref() {
                "w:t" => in_text = false,
                "w:rt" => in_ruby = false,
                "w:ruby" if !ruby.is_empty() => {
                    text.push('（');
                    text.push_str(&std::mem::take(&mut ruby));
                    text.push('）');
                }
                "w:p" if skipped == 0 => text.push('\n'),
                "mc:Fallback" | "w:moveFrom" => skipped -= 1,
                _ => {}
            },
            Event::Text(part) if in_text && skipped == 0 => {
                if in_ruby { &mut ruby } else { &mut text }.push_str(&part);
            }
            Event::CData(part) if in_text && skipped == 0 => {
                if in_ruby { &mut ruby } else { &mut text }.push_str(&part);
            }
            Event::GeneralRef(reference) if in_text && skipped == 0 => {
                match numeric_reference(&reference) {
                    Some(c) if in_ruby => ruby.push(c),
                    Some(c) => text.push(c),
                    // `&amp;` など。言葉の切れ目として扱えば足りる
                    None if !in_ruby => text.push(' '),
                    None => {}
                }
            }
            Event::Eof => return Some(text),
            _ => {}
        }
    }
}
