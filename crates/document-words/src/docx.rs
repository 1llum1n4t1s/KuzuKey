//! Word 文書（docx）の本文を文章にする。

use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::Reader;

/// 展開した本文の上限。小さなファイルから大きな中身を作る細工に備える
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;

/// 本文の段落を、1 行ずつにして返す。ルビは「葛餅（くずもち）」の形にする。
/// ヘッダー・脚注・コメントと、変更履歴で消した文字は入らない。
pub fn text(bytes: &[u8]) -> Result<String, String> {
    let broken =
        || "Word 文書を読めませんでした。壊れているか、パスワードが付いています".to_string();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    let document = archive.by_name("word/document.xml").map_err(|_| broken())?;
    let mut xml = Vec::new();
    document
        .take(MAX_XML_BYTES + 1)
        .read_to_end(&mut xml)
        .map_err(|_| broken())?;
    if xml.len() as u64 > MAX_XML_BYTES {
        return Err("Word 文書の本文が大きすぎます".to_string());
    }
    let xml = std::str::from_utf8(&xml).map_err(|_| broken())?;
    parse(xml).ok_or_else(broken)
}

fn parse(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{FEFF}'));
    let mut text = String::new();
    // 今の `<w:t>` の中か、ルビの読みの部分か、古い Word 向けに同じ内容を繰り返した部分（`mc:Fallback`）の深さ
    let (mut in_text, mut in_ruby, mut fallback) = (false, false, 0);
    let mut ruby = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => match tag.name().as_ref() {
                "w:t" => in_text = true,
                "w:rt" => in_ruby = true,
                "mc:Fallback" => fallback += 1,
                _ => {}
            },
            Event::Empty(tag) if fallback == 0 => match tag.name().as_ref() {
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
                "w:p" if fallback == 0 => text.push('\n'),
                "mc:Fallback" => fallback -= 1,
                _ => {}
            },
            Event::Text(part) if in_text && fallback == 0 => {
                if in_ruby { &mut ruby } else { &mut text }.push_str(&part);
            }
            // `&amp;` など。言葉の切れ目として扱えば足りる
            Event::GeneralRef(_) if in_text && !in_ruby && fallback == 0 => text.push(' '),
            Event::Eof => return Some(text),
            _ => {}
        }
    }
}
