#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write};

use document_words::{pptx, xlsx};

fn zipped<T: AsRef<[u8]>>(entries: &[(&str, T)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in entries {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(xml.as_ref()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn slides_are_read_in_number_order() {
    let slide =
        |body: &str| format!(r#"<p:sld xmlns:p="p" xmlns:a="a" xmlns:mc="mc">{body}</p:sld>"#);
    let first = slide(
        "<a:p><a:r><a:t>戸主</a:t></a:r><a:r><a:t>権</a:t></a:r><a:br/><a:r><a:t>次</a:t></a:r></a:p><mc:AlternateContent><mc:Fallback><a:p><a:t>繰り返し</a:t></a:p></mc:Fallback></mc:AlternateContent>",
    );
    let second = slide("<a:p><a:r><a:t>二枚目</a:t></a:r></a:p>");
    let tenth = slide("<a:p><a:r><a:t>十枚目</a:t></a:r></a:p>");
    let bytes = zipped(&[
        ("ppt/presentation.xml", "<p/>"),
        ("ppt/slides/slide10.xml", &tenth),
        ("ppt/slides/slide2.xml", &second),
        ("ppt/slides/slide1.xml", &first),
    ]);
    assert_eq!(pptx::text(&bytes).unwrap(), "戸主権\n次\n二枚目\n十枚目\n");
}

#[test]
fn cells_keep_every_use_of_a_word_and_skip_phonetics_and_numbers() {
    let shared = r#"<sst><si><t>戸主権</t><rPh sb="0" eb="3"><t>コシュケン</t></rPh></si><si/><si><r><t>断行</t></r><r><t>派</t></r></si></sst>"#;
    let sheet = r#"<worksheet><sheetData><row><c t="s"><v>0</v></c><c><v>42</v></c><c t="s"><v>2</v></c></row><row><c t="inlineStr"><is><t>用益権</t></is></c><c t="str"><f>A1</f><v>戸主権</v></c><c t="s"><v>0</v></c><c t="s"><v>1</v></c></row></sheetData></worksheet>"#;
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/sharedStrings.xml", shared),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);
    assert_eq!(
        xlsx::text(&bytes, 1000).unwrap(),
        "戸主権\t断行派\t\n用益権\t戸主権\t戸主権\t\n"
    );
    // 上限を超えたら、そこでやめる
    assert_eq!(xlsx::text(&bytes, 3).unwrap(), "戸主権\t");
}

#[test]
fn a_missing_shared_string_table_is_not_an_error_but_a_broken_one_is() {
    let sheet: &[u8] =
        br#"<worksheet><sheetData><row><c t="str"><v>word</v></c></row></sheetData></worksheet>"#;
    let without = [
        ("xl/workbook.xml", &b"<workbook/>"[..]),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    assert_eq!(xlsx::text(&zipped(&without), 100).unwrap(), "word\t\n");
    let mut broken = without.to_vec();
    broken.push(("xl/sharedStrings.xml", b"<sst>\xff</sst>"));
    assert!(xlsx::text(&zipped(&broken), 100).is_err());
}

#[test]
fn other_files_are_errors() {
    assert!(pptx::text(b"plain text").is_err());
    assert!(xlsx::text(b"plain text", 10).is_err());
    let other = zipped(&[("word/document.xml", "<w/>")]);
    assert!(pptx::text(&other).is_err());
    assert!(xlsx::text(&other, 10).is_err());
}
