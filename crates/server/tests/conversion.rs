//! 同梱する辞書を使い、サービスの関数を直接呼ぶ（名前付きパイプは使わない）。

use std::path::PathBuf;

use kuzukey_server::engine::{Engine, EnginePaths};
use kuzukey_server::service::MyKuzukeyService;
use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, ClearTextRequest, ComposingText, MoveCursorRequest, RemoveTextRequest,
    ShrinkTextRequest,
};
use tonic::Request;

fn service() -> MyKuzukeyService {
    service_with(None)
}

fn service_with(settings_file: Option<PathBuf>) -> MyKuzukeyService {
    let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
    let engine = Engine::new(EnginePaths {
        dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
        emoji_dictionary_file: storage
            .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
        zenzai_weight_file: PathBuf::new(),
        settings_file,
    })
    .unwrap();
    MyKuzukeyService::new(engine)
}

async fn append(service: &MyKuzukeyService, text: &str) -> ComposingText {
    service
        .append_text(Request::new(AppendTextRequest {
            text_to_append: text.to_string(),
        }))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap()
}

async fn shrink(service: &MyKuzukeyService, offset: i32) -> ComposingText {
    service
        .shrink_text(Request::new(ShrinkTextRequest {
            offset,
            committed_text: String::new(),
            committed_index: 0,
        }))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap()
}

#[tokio::test]
async fn converts_typed_romaji() {
    let service = service();

    let composing_text = append(&service, "a").await;
    assert_eq!(composing_text.hiragana, "あ");
    assert!(!composing_text.suggestions.is_empty());

    service
        .clear_text(Request::new(ClearTextRequest::default()))
        .await
        .unwrap();

    let composing_text = append(&service, "kanji").await;
    assert_eq!(composing_text.hiragana, "かんじ");
    let kanji = composing_text
        .suggestions
        .iter()
        .find(|s| s.text == "漢字")
        .unwrap();
    assert_eq!((kanji.corresponding_count, kanji.subtext.as_str()), (5, ""));

    let mut texts: Vec<&str> = composing_text
        .suggestions
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    let total = texts.len();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), total);
}

#[tokio::test]
async fn user_words_with_a_middle_dot_in_the_reading_are_suggested() {
    let directory =
        std::env::temp_dir().join(format!("kuzukey-server-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("user_dictionary.json"),
        r#"{"entries":[
            {"reading":"えふ・えふ","word":"中黒の試験語","pos":"noun"},
            {"reading":"さん・ば","word":"中黒の短縮語","pos":"short-reading"}
        ]}"#,
    )
    .unwrap();
    let service = service_with(Some(directory.join("settings.json")));

    // client はローマ字入力の「/」を「・」にしてから、1 打鍵ずつ送る
    for (keys, hiragana, word) in [
        ("efu・efu", "えふ・えふ", "中黒の試験語"),
        ("san・ba", "さん・ば", "中黒の短縮語"),
    ] {
        let mut composing_text = ComposingText::default();
        for key in keys.chars() {
            composing_text = append(&service, &key.to_string()).await;
        }
        assert_eq!(composing_text.hiragana, hiragana);
        let found = composing_text
            .suggestions
            .iter()
            .find(|s| s.text == word)
            .unwrap_or_else(|| panic!("{word} is not suggested"));
        assert_eq!(
            (found.corresponding_count, found.subtext.as_str()),
            (keys.chars().count() as i32, "")
        );
        service
            .clear_text(Request::new(ClearTextRequest::default()))
            .await
            .unwrap();
    }

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test]
async fn shrinking_by_a_suggested_count_keeps_the_rest() {
    let service = service();
    let composing_text = append(&service, "kyouhaiitenkidesu").await;

    // 先頭の文節だけを確定する候補を 1 つ選び、返した件数と残りが一致することを確かめる
    let partial = composing_text
        .suggestions
        .iter()
        .find(|s| !s.subtext.is_empty())
        .unwrap();
    let rest = shrink(&service, partial.corresponding_count).await;
    assert_eq!(rest.hiragana, partial.subtext);

    // 範囲外の offset は全部の確定になる
    let empty = shrink(&service, i32::MAX).await;
    assert_eq!(empty.hiragana, "");
    assert!(empty.suggestions.is_empty());
}

#[tokio::test]
async fn edits_at_the_cursor() {
    let service = service();
    append(&service, "aiu").await;

    service
        .move_cursor(Request::new(MoveCursorRequest { offset: -1 }))
        .await
        .unwrap();
    let composing_text = service
        .remove_text(Request::new(RemoveTextRequest {}))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap();
    assert_eq!(composing_text.hiragana, "あう");

    // 範囲外の移動と、左端での削除は何も壊さない
    service
        .move_cursor(Request::new(MoveCursorRequest { offset: i32::MIN }))
        .await
        .unwrap();
    let composing_text = service
        .remove_text(Request::new(RemoveTextRequest {}))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap();
    assert_eq!(composing_text.hiragana, "あう");
}
