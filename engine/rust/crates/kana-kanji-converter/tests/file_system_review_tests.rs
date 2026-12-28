//! 保存処理の審査で見つかった差の確認（Swift 6.4.3 の `JSONDecoder`・Foundation の実測に合わせたもの）。

use std::fs;
use std::path::PathBuf;

use kana_kanji_converter::converter_api::session::anco_session::AncoSession;
use kana_kanji_converter::converter_api::template_data::TemplateData;
use kana_kanji_converter::file_system::write_atomically;

fn work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("KuzuKeyReview-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    assert!(fs::create_dir_all(&dir).is_ok());
    dir
}

fn utf16le(text: &str, bom: bool) -> Vec<u8> {
    let mut out = if bom { vec![0xFF, 0xFE] } else { Vec::new() };
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

#[test]
fn user_dictionary_with_bom_is_read() {
    let dir = work("userdict");
    let json = "[{\"word\":\"語\",\"reading\":\"ご\"}]";
    let utf8 = dir.join("a.json");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(json.as_bytes());
    assert!(fs::write(&utf8, bytes).is_ok());
    let utf16 = dir.join("b.json");
    assert!(fs::write(&utf16, utf16le(json, true)).is_ok());
    for path in [&utf8, &utf16] {
        let items = AncoSession::parse_user_dictionary_items(Some(path)).unwrap_or_default();
        assert_eq!(items.len(), 1, "{path:?}");
        assert_eq!(items.first().map(|i| i.word.as_str()), Some("語"));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn template_data_with_bom_is_loaded_and_slash_is_escaped_on_save() {
    let dir = work("template");
    let data = vec![TemplateData::new(
        "<date format=\"yyyy/MM/dd\" type=\"western\" language=\"ja_JP\" delta=\"0\" deltaunit=\"1\">",
        "今日/日付",
    )];
    TemplateData::save(&data, &dir);
    let path = dir.join(TemplateData::DATA_FILE_NAME);
    let text = fs::read_to_string(&path).unwrap_or_default();
    assert!(text.contains("\\/"), "{text}");
    assert!(!text.replace("\\/", "").contains('/'), "{text}");
    // BOM 付きにしても読める（既定の一覧に戻らない）
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());
    assert!(fs::write(&path, bytes).is_ok());
    let loaded = TemplateData::load(&dir);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded.first().map(|t| t.name.as_str()), Some("今日/日付"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_atomically_keeps_existing_tmp_file_and_rejects_nameless_path() {
    let dir = work("atomic");
    let target = dir.join("h.txt");
    let existing_tmp = dir.join("h.txt.tmp");
    assert!(fs::write(&target, "old").is_ok());
    assert!(fs::write(&existing_tmp, "keep").is_ok());
    assert!(write_atomically(&target, b"new").is_ok());
    assert_eq!(fs::read_to_string(&target).unwrap_or_default(), "new");
    assert_eq!(
        fs::read_to_string(&existing_tmp).unwrap_or_default(),
        "keep"
    );
    // 一時ファイルは残らない
    let leftovers = fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    assert_eq!(leftovers, 2);
    // ファイル名が無い（`..` で終わる）パスには書かず、エラーにする
    assert!(write_atomically(&dir.join(".."), b"x").is_err());
    let _ = fs::remove_dir_all(&dir);
}
