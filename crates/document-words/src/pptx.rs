//! PowerPoint（pptx）のスライドを文章にする。

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::ooxml::{numeric_reference, Package};

/// スライドの段落を、順に 1 行ずつにして返す。表のマス目も段落ごと。
/// ノートと、図表（SmartArt・グラフ）の中の文字は入らない。
pub fn text(bytes: &[u8]) -> Result<String, String> {
    let mut package = Package::open(bytes, "PowerPoint のファイル")?;
    // スライドが 1 枚も無いファイルもあるので、本体があるかで形式を確かめる
    let main = package.main_part("ppt/presentation.xml");
    package.read(&main)?;
    let (folder, file) = main.split_at(main.rfind('/').map_or(0, |slash| slash + 1));
    let mut text = String::new();
    let relationships = package.relationships(folder, file);
    let beside = format!("{folder}slides/slide");
    for name in package.parts(&relationships, "/slide", &[&beside, "ppt/slides/slide"]) {
        let xml = package.read(&name)?;
        parse(&xml, &mut text).ok_or_else(|| package.broken())?;
    }
    Ok(text)
}

fn parse(xml: &str, text: &mut String) -> Option<()> {
    let mut reader = Reader::from_str(xml);
    // 今の `<a:t>` の中か、古い版向けに同じ内容を繰り返した部分（`mc:Fallback`）の深さ
    let (mut in_text, mut fallback) = (false, 0);
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => match tag.name().as_ref() {
                "a:t" => in_text = true,
                "mc:Fallback" => fallback += 1,
                _ => {}
            },
            Event::Empty(tag) if fallback == 0 => {
                if tag.name().as_ref() == "a:br" {
                    text.push('\n');
                }
            }
            Event::End(tag) => match tag.name().as_ref() {
                "a:t" => in_text = false,
                "a:p" if fallback == 0 => text.push('\n'),
                "mc:Fallback" => fallback -= 1,
                _ => {}
            },
            Event::Text(part) if in_text && fallback == 0 => text.push_str(&part),
            Event::CData(part) if in_text && fallback == 0 => text.push_str(&part),
            // `&amp;` などの名前の参照は、言葉の切れ目として扱えば足りる
            Event::GeneralRef(reference) if in_text && fallback == 0 => {
                text.push(numeric_reference(&reference).unwrap_or(' '));
            }
            Event::Eof => return Some(()),
            _ => {}
        }
    }
}
