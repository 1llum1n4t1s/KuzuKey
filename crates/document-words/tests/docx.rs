#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write};

use document_words::docx;

fn docx_with(name: &str, body: &str) -> Vec<u8> {
    zipped(&[(name, &document(body))])
}

fn document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="w" xmlns:mc="mc"><w:body>{body}</w:body></w:document>"#
    )
}

fn zipped(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in entries {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(xml.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// 本文の部品を `target` と指す `_rels/.rels`
fn relationships(namespace: &str, target: &str) -> String {
    format!(
        r#"<Relationships><Relationship Id="rId2" Type="{namespace}/metadata" Target="docProps/app.xml"/><Relationship Id="rId1" Type="{namespace}/officeDocument" Target="{target}"/></Relationships>"#
    )
}

fn text(body: &str) -> String {
    docx::text(&docx_with("word/document.xml", body)).unwrap()
}

#[test]
fn joins_the_runs_of_a_paragraph() {
    let body = "<w:p><w:r><w:t>戸主</w:t></w:r><w:r><w:t>権</w:t><w:tab/><w:t>A&amp;B</w:t><w:br/><w:t>次</w:t></w:r></w:p>\n<w:p><w:r><w:t>二</w:t></w:r></w:p>";
    assert_eq!(text(body), "戸主権\tA B\n次\n二\n");
}

#[test]
fn ruby_follows_its_base_in_brackets() {
    let body = "<w:p><w:r><w:ruby><w:rt><w:r><w:t>くずもち</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>葛餅</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:t>の店</w:t></w:r></w:p>";
    assert_eq!(text(body), "葛餅（くずもち）の店\n");
}

#[test]
fn skips_deleted_text_and_repeated_fallbacks() {
    let body = "<w:p><w:del><w:r><w:delText>旧</w:delText></w:r></w:del><w:r><w:instrText>PAGE</w:instrText><mc:AlternateContent><mc:Choice><w:t>図</w:t></mc:Choice><mc:Fallback><w:p><w:t>図</w:t><w:br/></w:p></mc:Fallback></mc:AlternateContent></w:r></w:p>";
    assert_eq!(text(body), "図\n");
    // 変更履歴の移動前の文は、移動先と二重になるので入れない
    let moved = "<w:p><w:pPr><w:rPr><w:moveFrom/></w:rPr></w:pPr><w:moveFrom><w:r><w:t>移</w:t><w:tab/></w:r></w:moveFrom></w:p><w:p><w:moveTo><w:r><w:t>移</w:t></w:r></w:moveTo></w:p>";
    assert_eq!(text(moved), "\n移\n");
}

#[test]
fn numeric_references_and_cdata_are_text() {
    let body =
        "<w:p><w:r><w:t>&#x845B;&#39173;<![CDATA[の店]]>&#9;&#xD800;&amp;A</w:t></w:r></w:p>";
    assert_eq!(text(body), "葛餅の店   A\n");
    let ruby = "<w:p><w:r><w:ruby><w:rt><w:r><w:t>&#x304F;&amp;<![CDATA[ず]]></w:t></w:r></w:rt><w:rubyBase><w:r><w:t>葛</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>";
    assert_eq!(text(ruby), "葛（くず）\n");
}

#[test]
fn the_body_is_found_from_the_package_relationships() {
    let body = document("<w:p><w:r><w:t>本文</w:t></w:r></w:p>");
    for (namespace, target) in [
        (
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            "word/document2.xml",
        ),
        (
            "http://purl.oclc.org/ooxml/officeDocument/relationships",
            "/word/document2.xml",
        ),
    ] {
        let rels = relationships(namespace, target);
        let bytes = zipped(&[("_rels/.rels", &rels), ("word/document2.xml", &body)]);
        assert_eq!(docx::text(&bytes).unwrap(), "本文\n");
    }
    // 属性値の参照を戻し、項目名だけがエンコードされていても引く
    for (target, name) in [
        ("word/a&amp;b.xml", "word/a&b.xml"),
        ("word/&#x672C;.xml", "word/本.xml"),
        ("word/本.xml", "word/%E6%9C%AC.xml"),
    ] {
        let rels = relationships("r", target);
        let bytes = zipped(&[("_rels/.rels", &rels), (name, &body)]);
        assert_eq!(docx::text(&bytes).unwrap(), "本文\n", "{target}");
    }
    // 指す先が無い・`word/` の外のときは、決まった名前を読む
    for target in ["word/missing.xml", "other/document.xml"] {
        let rels = relationships("r", target);
        let bytes = zipped(&[
            ("_rels/.rels", &rels),
            ("other/document.xml", "<w/>"),
            ("word/document.xml", &body),
        ]);
        assert_eq!(docx::text(&bytes).unwrap(), "本文\n");
    }
    // 拡張子だけ docx の xlsx
    let rels = relationships("r", "xl/workbook.xml");
    let workbook = zipped(&[("_rels/.rels", &rels), ("xl/workbook.xml", "<workbook/>")]);
    assert_eq!(
        docx::text(&workbook).unwrap_err(),
        docx::text(b"plain text").unwrap_err()
    );
}

#[test]
fn broken_files_are_errors() {
    assert!(docx::text(b"").is_err());
    assert!(docx::text(b"plain text").is_err());
    assert!(docx::text(&docx_with("other.xml", "")).is_err());
    assert!(docx::text(&docx_with("word/document.xml", "<w:p></w:t>")).is_err());
    let whole = docx_with("word/document.xml", "<w:p/>");
    assert!(docx::text(&whole[..whole.len() / 2]).is_err());
}
