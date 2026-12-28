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

/// 1 枚のシートに `cells` を置いたブック。`shared` は共有の文字列の表
fn workbook(shared: Option<&str>, cells: &str) -> Vec<u8> {
    let sheet = format!("<worksheet><sheetData><row>{cells}</row></sheetData></worksheet>");
    let mut entries = vec![
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/worksheets/sheet1.xml", sheet.as_str()),
    ];
    if let Some(shared) = shared {
        entries.push(("xl/sharedStrings.xml", shared));
    }
    zipped(&entries)
}

#[test]
fn shared_string_numbers_must_point_into_the_table() {
    let shared = "<sst><si><t>戸主権</t></si></sst>";
    let cell = |value: &str| format!(r#"<c t="s">{value}</c>"#);
    for value in ["<v>1</v>", "<v>x</v>", "<v>-1</v>"] {
        assert!(
            xlsx::text(&workbook(Some(shared), &cell(value)), 100).is_err(),
            "{value}"
        );
    }
    assert!(xlsx::text(&workbook(None, &cell("<v>0</v>")), 100).is_err());
    for value in ["<v/>", "<v></v>", "<v>  </v>"] {
        assert_eq!(
            xlsx::text(&workbook(None, &cell(value)), 100).unwrap(),
            "\n",
            "{value}"
        );
    }
    assert_eq!(
        xlsx::text(&workbook(Some(shared), &cell("<v>\n 0 </v>")), 100).unwrap(),
        "戸主権\t\n"
    );
}

#[test]
fn numeric_references_and_cdata_are_text() {
    let slide = r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>&#x845B;<![CDATA[餅]]>&amp;</a:t></a:r></a:p></p:sld>"#;
    let bytes = zipped(&[
        ("ppt/presentation.xml", "<p/>"),
        ("ppt/slides/slide1.xml", slide),
    ]);
    assert_eq!(pptx::text(&bytes).unwrap(), "葛餅 \n");

    let shared = "<sst><si><t>&#x845B;<![CDATA[餅]]>&amp;</t></si></sst>";
    let cells = r#"<c t="s"><v>&#48;</v></c><c t="inlineStr"><is><t>&#x845B;<![CDATA[餅]]></t></is></c><c t="str"><v><![CDATA[店]]></v></c>"#;
    assert_eq!(
        xlsx::text(&workbook(Some(shared), cells), 100).unwrap(),
        "葛餅 \t葛餅\t店\t\n"
    );
}

/// 関係の種類の末尾と、指す先の一覧から作る `.rels`
fn relationships(targets: &[(&str, &str)]) -> String {
    let body: String = targets
        .iter()
        .map(|(kind, target)| format!(r#"<Relationship Type="r/{kind}" Target="{target}"/>"#))
        .collect();
    format!("<Relationships>{body}</Relationships>")
}

fn inline_sheet(word: &str) -> String {
    format!(
        r#"<worksheet><sheetData><row><c t="inlineStr"><is><t>{word}</t></is></c></row></sheetData></worksheet>"#
    )
}

#[test]
fn workbook_parts_are_found_from_the_relationships() {
    let sheet = r#"<worksheet><sheetData><row><c t="s"><v>0</v></c></row></sheetData></worksheet>"#;
    let shared = "<sst><si><t>戸主権</t></si></sst>";
    let rels = relationships(&[
        ("worksheet", "/xl/worksheets/other10.xml"),
        ("sharedStrings", "strings.xml"),
        ("worksheet", "worksheets/other2.xml"),
        ("chartsheet", "chartsheets/sheet1.xml"),
    ]);
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/_rels/workbook.xml.rels", &rels),
        ("xl/strings.xml", shared),
        ("xl/worksheets/other10.xml", &inline_sheet("十")),
        ("xl/worksheets/other2.xml", sheet),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "戸主権\t\n十\t\n");

    // 指す先が使えないときは、決まった名前を読む
    for target in ["missing.xml", "../xl/strings.xml", "./strings.xml"] {
        let rels = relationships(&[("sharedStrings", target), ("worksheet", target)]);
        let bytes = zipped(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/sharedStrings.xml", shared),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        assert_eq!(xlsx::text(&bytes, 100).unwrap(), "戸主権\t\n", "{target}");
    }
}

#[test]
fn part_names_ignore_ascii_case() {
    let sheet = r#"<worksheet><sheetData><row><c t="s"><v>0</v></c></row></sheetData></worksheet>"#;
    let shared = "<sst><si><t>戸主権</t></si></sst>";
    let bytes = zipped(&[
        ("XL/Workbook.xml", "<workbook/>"),
        ("xl/SharedStrings.xml", shared),
        ("xl/Worksheets/Sheet1.xml", sheet),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "戸主権\t\n");
    // 大文字小文字だけが違う部品が 2 つあれば、同じ名前のほうを読む
    let other = inline_sheet("別");
    let own = inline_sheet("本");
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/worksheets/Sheet1.xml", &other),
        ("xl/worksheets/sheet1.xml", &own),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "本\t\n");
}

#[test]
fn slides_are_found_from_the_relationships() {
    let slide = |word: &str| {
        format!(r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:t>{word}</a:t></a:p></p:sld>"#)
    };
    let rels = relationships(&[
        ("slide", "slides/page10.xml"),
        ("slideMaster", "slideMasters/slideMaster1.xml"),
        ("slide", "/ppt/slides/page2.xml"),
    ]);
    let bytes = zipped(&[
        ("ppt/presentation.xml", "<p/>"),
        ("ppt/_rels/presentation.xml.rels", &rels),
        ("ppt/slides/page10.xml", &slide("十")),
        ("ppt/slides/page2.xml", &slide("二")),
        ("ppt/slideMasters/slideMaster1.xml", &slide("型")),
    ]);
    assert_eq!(pptx::text(&bytes).unwrap(), "二\n十\n");
}

#[test]
fn relationships_only_add_to_the_numbered_parts() {
    let first = inline_sheet("一");
    let second = inline_sheet("二");
    // 2 件目の指し先が解決できなくても、番号の付いた部品は落とさない
    for target in [
        "./worksheets/sheet2.xml",
        "../xl/worksheets/sheet2.xml",
        "worksheets/%73heet2.xml",
        "worksheets/missing.xml",
    ] {
        let rels = relationships(&[
            ("worksheet", "worksheets/sheet1.xml"),
            ("worksheet", target),
        ]);
        let bytes = zipped(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/sheet1.xml", &first),
            ("xl/worksheets/sheet2.xml", &second),
        ]);
        assert_eq!(xlsx::text(&bytes, 100).unwrap(), "一\t\n二\t\n", "{target}");
    }
    // 番号の付かない部品は、指し先の書き方を解決して読む
    for target in [
        "./worksheets/other2.xml",
        "../xl/worksheets/other2.xml",
        "worksheets/%6Fther2.xml",
    ] {
        let rels = relationships(&[("worksheet", target)]);
        let bytes = zipped(&[
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/sheet1.xml", &first),
            ("xl/worksheets/other2.xml", &second),
        ]);
        assert_eq!(xlsx::text(&bytes, 100).unwrap(), "一\t\n二\t\n", "{target}");
    }
    // パッケージの外・外部の指し先は読まない。同じ部品は 1 回だけ読む
    let rels = r#"<Relationships><Relationship Type="r/worksheet" Target="../../xl/worksheets/other2.xml"/><Relationship Type="r/worksheet" Target="worksheets/other3.xml" TargetMode="External"/><Relationship Type="r/worksheet" Target="worksheets/sheet1.xml"/><Relationship Type="r/worksheet" Target="/XL/worksheets/SHEET1.xml"/></Relationships>"#;
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/_rels/workbook.xml.rels", rels),
        ("xl/worksheets/sheet1.xml", &first),
        ("xl/worksheets/other2.xml", &second),
        ("xl/worksheets/other3.xml", &second),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "一\t\n");
}

#[test]
fn targets_are_read_as_xml_and_match_encoded_part_names() {
    let shared = "<sst><si><t>戸主権</t></si></sst>";
    let sheet = r#"<worksheet><sheetData><row><c t="s"><v>0</v></c></row></sheetData></worksheet>"#;
    let (ampersand, reference, encoded) =
        (inline_sheet("一"), inline_sheet("二"), inline_sheet("三"));
    let rels = relationships(&[
        ("sharedStrings", "文.xml"),
        ("worksheet", "worksheets/a&amp;b1.xml"),
        ("worksheet", "worksheets/&#x8868;2.xml"),
        ("worksheet", "worksheets/題3.xml"),
        ("worksheet", "worksheets/s4.xml"),
    ]);
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/_rels/workbook.xml.rels", &rels),
        ("xl/%E6%96%87.xml", shared),
        ("xl/worksheets/a&b1.xml", &ampersand),
        ("xl/worksheets/表2.xml", &reference),
        ("xl/worksheets/%E9%A1%8C3.xml", &encoded),
        ("xl/worksheets/s4.xml", sheet),
    ]);
    assert_eq!(
        xlsx::text(&bytes, 100).unwrap(),
        "一\t\n二\t\n三\t\n戸主権\t\n"
    );
}

#[test]
fn a_part_is_not_read_twice_under_another_spelling() {
    let (other, own) = (inline_sheet("別"), inline_sheet("本"));
    // 長すぎる指し先は使わない
    let long = format!("{}worksheets/other.xml", "./".repeat(5000));
    let rels = relationships(&[("worksheet", "worksheets/Sheet1.xml"), ("worksheet", &long)]);
    let bytes = zipped(&[
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/_rels/workbook.xml.rels", &rels),
        ("xl/worksheets/Sheet1.xml", &other),
        ("xl/worksheets/sheet1.xml", &own),
        ("xl/worksheets/other.xml", &other),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "本\t\n");
}

#[test]
fn many_unresolved_relationships_do_not_stall() {
    const COUNT: usize = 60_000;
    // ASCII、非 ASCII、パーセントエンコードした非 ASCII
    let targets: Vec<String> = (0..COUNT)
        .map(|i| match i % 3 {
            0 => format!("worksheets/none{i}.xml"),
            1 => format!("worksheets/無{i}.xml"),
            _ => format!("worksheets/%E7%84%A1{i}.xml"),
        })
        .collect();
    let rels = relationships(
        &targets
            .iter()
            .map(|target| ("worksheet", target.as_str()))
            .collect::<Vec<_>>(),
    );
    let names: Vec<String> = (0..COUNT / 3).map(|i| format!("other/{i}")).collect();
    let mut entries = vec![
        ("xl/workbook.xml", "<workbook/>"),
        ("xl/_rels/workbook.xml.rels", rels.as_str()),
    ];
    entries.extend(names.iter().map(|name| (name.as_str(), "")));
    let bytes = zipped(&entries);
    let started = std::time::Instant::now();
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "");
    // 指し先ごとに全部の項目を調べると、数十秒以上になる
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn a_workbook_under_another_name_is_found() {
    let root = relationships(&[("officeDocument", "/xl/workbook2.xml")]);
    let rels = relationships(&[("worksheet", "worksheets/other.xml")]);
    let bytes = zipped(&[
        ("_rels/.rels", root.as_str()),
        ("xl/workbook2.xml", "<workbook/>"),
        ("xl/_rels/workbook2.xml.rels", &rels),
        ("xl/worksheets/sheet1.xml", &inline_sheet("一")),
        ("xl/worksheets/other.xml", &inline_sheet("他")),
    ]);
    assert_eq!(xlsx::text(&bytes, 100).unwrap(), "一\t\n他\t\n");
}

#[test]
fn a_presentation_under_another_name_is_found() {
    let slide = |word: &str| {
        format!(r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:t>{word}</a:t></a:p></p:sld>"#)
    };
    let root = relationships(&[("officeDocument", "ppt/presentation2.xml")]);
    let rels = relationships(&[("slide", "slides/other.xml")]);
    let bytes = zipped(&[
        ("_rels/.rels", root.as_str()),
        ("ppt/presentation2.xml", "<p/>"),
        ("ppt/_rels/presentation2.xml.rels", &rels),
        ("ppt/slides/slide1.xml", &slide("一")),
        ("ppt/slides/other.xml", &slide("他")),
    ]);
    assert_eq!(pptx::text(&bytes).unwrap(), "一\n他\n");
}

#[test]
fn other_files_are_errors() {
    assert!(pptx::text(b"plain text").is_err());
    assert!(xlsx::text(b"plain text", 10).is_err());
    let other = zipped(&[("word/document.xml", "<w/>")]);
    assert!(pptx::text(&other).is_err());
    assert!(xlsx::text(&other, 10).is_err());
}
