#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write};

use document_words::docx;

fn docx_with(name: &str, body: &str) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    write!(
        archive,
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="w" xmlns:mc="mc"><w:body>{body}</w:body></w:document>"#
    )
    .unwrap();
    archive.finish().unwrap().into_inner()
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
