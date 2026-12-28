#![allow(clippy::unwrap_used)]

use std::fmt::Write;

use document_words::pdf;

/// `words` を (x, y) に置いた 1 ページの PDF。日本の古い PDF にある、定義済みの CMap で書く。
fn pdf_with(words: &[(u32, u32, &str)]) -> Vec<u8> {
    let mut content = String::new();
    for (x, y, word) in words {
        let hex: String = word
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        writeln!(content, "BT /F1 12 Tf {x} {y} Td <{hex}> Tj ET").unwrap();
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type0 /BaseFont /MS-Mincho /Encoding /UniJIS-UCS2-H /DescendantFonts [6 0 R] >>".to_string(),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /MS-Mincho /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /DW 1000 >>".to_string(),
    ];
    let mut file = "%PDF-1.4\n".to_string();
    let mut offsets = Vec::new();
    for (number, object) in (1..).zip(&objects) {
        offsets.push(file.len());
        writeln!(file, "{number} 0 obj\n{object}\nendobj").unwrap();
    }
    let table = file.len();
    write!(file, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for offset in offsets {
        writeln!(file, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        file,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    file.into_bytes()
}

#[test]
fn reads_japanese_lines() {
    let bytes = pdf_with(&[
        (50, 750, "戸主権は残った。"),
        (50, 730, "限定承認を述べる。"),
    ]);
    let pdf = pdf::text(bytes, 1000).unwrap();
    assert_eq!(
        pdf.text.split_whitespace().collect::<Vec<_>>(),
        ["戸主権は残った。", "限定承認を述べる。"]
    );
    assert!(pdf.unread.is_empty());
}

#[test]
fn files_without_text_are_errors() {
    assert!(pdf::text(Vec::new(), 10)
        .unwrap_err()
        .contains("読めません"));
    assert!(pdf::text(b"plain text".to_vec(), 10).is_err());
    assert!(pdf::text(pdf_with(&[]), 10)
        .unwrap_err()
        .contains("文字がありません"));
}

#[test]
fn pages_that_cannot_be_read_are_reported() {
    // 2 ページ目は、無いオブジェクトを指す
    let broken = String::from_utf8(pdf_with(&[(50, 750, "戸主権は残った。")]))
        .unwrap()
        .replace("/Kids [3 0 R] /Count 1", "/Kids [3 0 R 9 0 R] /Count 2");
    let pdf = pdf::text(broken.into_bytes(), 1000).unwrap();
    assert!(pdf.text.contains("戸主権は残った。"));
    assert_eq!(pdf.unread, [2]);
}
