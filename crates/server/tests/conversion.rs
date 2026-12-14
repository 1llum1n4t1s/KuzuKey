//! 同梱する辞書を使い、サービスの関数を直接呼ぶ（名前付きパイプは使わない）。

use std::path::PathBuf;

use kuzukey_server::engine::{Engine, EnginePaths};
use kuzukey_server::service::MyKuzukeyService;
use shared::proto::edit_clauses_request::Action;
use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, ClearTextRequest, ComposingText, EditClausesRequest, EditClausesResponse,
    MoveCursorRequest, RemoveTextRequest, ShrinkTextRequest,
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

async fn edit(service: &MyKuzukeyService, action: Action, value: i32) -> EditClausesResponse {
    service
        .edit_clauses(Request::new(EditClausesRequest {
            action: action.into(),
            value,
            text: String::new(),
        }))
        .await
        .unwrap()
        .into_inner()
}

async fn commit(service: &MyKuzukeyService, text: String) {
    service
        .clear_text(Request::new(ClearTextRequest {
            committed_text: text,
            committed_index: 0,
        }))
        .await
        .unwrap();
}

fn joined_text(response: &EditClausesResponse) -> String {
    response.clauses.iter().map(|c| c.text.as_str()).collect()
}

fn joined_reading(response: &EditClausesResponse) -> String {
    response
        .clauses
        .iter()
        .map(|c| c.reading.as_str())
        .collect()
}

#[tokio::test]
async fn edits_clauses() {
    let service = service();
    let hiragana = append(&service, "kyouhaiitenkidesu").await.hiragana;

    let started = edit(&service, Action::Start, 0).await;
    assert!(started.clauses.len() >= 2, "{:?}", started.clauses);
    assert_eq!(joined_reading(&started), hiragana);
    assert_eq!((started.focus, started.selection), (0, 0));
    assert_eq!(started.candidates.first(), Some(&started.clauses[0].text));
    assert!(started.candidates.contains(&started.clauses[0].reading));
    assert!(started.composing_text.is_none());

    let focused = edit(&service, Action::Focus, 1).await;
    assert_eq!(focused.focus, 1);
    let selected = edit(&service, Action::Select, 2).await;
    assert_eq!(selected.selection, 2);
    assert_eq!(selected.clauses[1].text, selected.candidates[2]);
    let back = edit(&service, Action::Focus, -1).await;
    assert_eq!(back.clauses[0].text, started.clauses[0].text);
    // 文節ごとの選択は、注目を移しても保つ
    let again = edit(&service, Action::Focus, 1).await;
    assert_eq!(again.selection, 2);
    assert_eq!(again.clauses, selected.clauses);

    for value in [1, -1, i32::MAX, i32::MIN, -1] {
        let resized = edit(&service, Action::Resize, value).await;
        assert_eq!(resized.focus, 1);
        assert_eq!(resized.clauses[0], back.clauses[0], "resize {value}");
        assert_eq!(joined_reading(&resized), hiragana, "resize {value}");
        assert!(!resized.clauses[1].reading.is_empty());
    }

    for value in [i32::MAX, i32::MIN] {
        let focused = edit(&service, Action::Focus, value).await;
        let last = focused.clauses.len() as i32 - 1;
        assert_eq!(focused.focus, if value > 0 { last } else { 0 });
        let selected = edit(&service, Action::Select, value).await;
        let last = selected.candidates.len() as i32 - 1;
        assert_eq!(selected.selection, if value > 0 { last } else { 0 });
    }

    let cancelled = edit(&service, Action::Cancel, 0).await;
    assert!(cancelled.clauses.is_empty() && cancelled.candidates.is_empty());
    assert_eq!(cancelled.composing_text.unwrap().hiragana, hiragana);
    assert!(edit(&service, Action::Focus, 1).await.clauses.is_empty());
}

#[tokio::test]
async fn editing_the_reading_discards_the_clauses() {
    let service = service();

    // 読みが無いときは何も返さない
    assert!(edit(&service, Action::Start, 0).await.clauses.is_empty());

    // カーソルが途中でも、入力全体を分ける
    append(&service, "kyouha").await;
    move_by(&service, -2).await;
    let started = edit(&service, Action::Start, 0).await;
    assert_eq!(joined_reading(&started), "きょうは");

    append(&service, "a").await;
    for action in [Action::Focus, Action::Resize, Action::Select] {
        assert!(edit(&service, action, 1).await.clauses.is_empty());
    }

    // 打ちかけの子音があっても分けられる
    append(&service, "n").await;
    let started = edit(&service, Action::Start, 0).await;
    assert_eq!(joined_reading(&started), "きょうはあn");

    commit(&service, joined_text(&started)).await;
    assert!(edit(&service, Action::Focus, 1).await.clauses.is_empty());
    assert_eq!(append(&service, "a").await.hiragana, "あ");
}

/// 学習を一時フォルダーに書くサービス。使い終えたらフォルダーを消す。
fn learning_service(name: &str) -> (MyKuzukeyService, PathBuf) {
    let directory = std::env::temp_dir().join(format!("kuzukey-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"learning":{"enable":true}}"#).unwrap();
    (service_with(Some(settings)), directory)
}

/// 打った読みを、先頭の候補のまま通常の確定をする。確定した文字列を返す。
async fn commit_first_suggestion(service: &MyKuzukeyService, keys: &str) -> String {
    let text = append(service, keys).await.suggestions[0].text.clone();
    commit(service, text.clone()).await;
    text
}

#[tokio::test]
async fn keeps_the_clauses_after_a_normal_commit() {
    let (service, directory) = learning_service("clause-after-commit");
    let committed = commit_first_suggestion(&service, "kyouhaiitenkidesu").await;

    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    assert!(started.clauses.len() >= 2, "{:?}", started.clauses);
    assert_eq!(joined_text(&started), committed);
    // 区切りを決める変換は、まだ保存していない学習を消さない
    let cancelled = edit(&service, Action::Cancel, 0).await;
    assert_eq!(
        cancelled.composing_text.unwrap().suggestions[0].text,
        committed
    );

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test]
async fn learns_the_choices_of_committed_clauses() {
    let (service, directory) = learning_service("clause-learning");

    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    let first = &started.clauses[0];
    let katakana: String = first
        .reading
        .chars()
        .map(|c| char::from_u32(u32::from(c) + 0x60).unwrap())
        .collect();
    // 区切ったときの文字列でもかなでもない候補を選ぶ
    let index = started
        .candidates
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, text)| **text != first.reading && **text != katakana)
        .map(|(index, _)| index)
        .unwrap();
    let selected = edit(&service, Action::Select, index as i32).await;
    let chosen = selected.clauses[0].text.clone();
    assert_ne!(chosen, first.text);
    commit(&service, joined_text(&selected)).await;

    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    assert_eq!(started.clauses[0].text, chosen);
    // 文節どうしをつないで覚えないので、区切りは変わらない
    assert_eq!(started.clauses.len(), selected.clauses.len());

    // 通常の確定で文節をつないだ語を覚えても、区切りと文節ごとに選んだ候補は保つ
    edit(&service, Action::Cancel, 0).await;
    commit(&service, String::new()).await;
    let committed = commit_first_suggestion(&service, "kyouhaiitenkidesu").await;
    assert!(committed.starts_with(&chosen), "{committed}");
    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    assert_eq!(started.clauses.len(), selected.clauses.len());
    assert_eq!(started.clauses[0].text, chosen);

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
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

async fn move_by(service: &MyKuzukeyService, offset: i32) -> ComposingText {
    service
        .move_cursor(Request::new(MoveCursorRequest { offset }))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap()
}

#[tokio::test]
async fn the_cursor_inside_the_reading_is_reported_without_suggestions() {
    let service = service();
    append(&service, "aiu").await;
    let composing_text = move_by(&service, -1).await;
    assert_eq!(composing_text.after_cursor, "う");
    assert!(composing_text.suggestions.is_empty());

    let composing_text = append(&service, "ka").await;
    assert_eq!(composing_text.hiragana, "あいかう");
    assert_eq!(composing_text.after_cursor, "う");

    let composing_text = move_by(&service, i32::MAX).await;
    assert_eq!(composing_text.after_cursor, "");
    assert_eq!(composing_text.input, "aikau");
    assert!(!composing_text.suggestions.is_empty());
}

#[tokio::test]
async fn replaces_and_commits_the_first_clause() {
    let service = service();
    let hiragana = append(&service, "kyouhaiitenkidesu").await.hiragana;
    let started = edit(&service, Action::Start, 0).await;
    let count = started.clauses.len();
    assert!(count >= 2, "{:?}", started.clauses);
    // 打った文字は、文節ごとに切り分けて返す
    let inputs: String = started.clauses.iter().map(|c| c.input.as_str()).collect();
    assert_eq!(inputs, "kyouhaiitenkidesu");

    // 1 つずつの移動は、端の先が反対の端
    assert_eq!(
        edit(&service, Action::Focus, -1).await.focus,
        count as i32 - 1
    );
    assert_eq!(edit(&service, Action::Focus, 1).await.focus, 0);

    let replaced = service
        .edit_clauses(Request::new(EditClausesRequest {
            action: Action::SetText.into(),
            value: 0,
            text: "テスト".to_string(),
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(replaced.clauses[0].text, "テスト");
    assert_eq!(replaced.clauses[1..], started.clauses[1..]);

    let rest = edit(&service, Action::CommitFirst, 0).await;
    assert_eq!(rest.clauses.len(), count - 1);
    assert_eq!(rest.focus, 0);
    assert_eq!(
        format!("{}{}", started.clauses[0].reading, joined_reading(&rest)),
        hiragana
    );
    let cancelled = edit(&service, Action::Cancel, 0).await;
    assert_eq!(
        cancelled.composing_text.unwrap().hiragana,
        joined_reading(&rest)
    );
}

async fn edit_text(service: &MyKuzukeyService, action: Action, text: &str) -> EditClausesResponse {
    service
        .edit_clauses(Request::new(EditClausesRequest {
            action: action.into(),
            value: 0,
            text: text.to_string(),
        }))
        .await
        .unwrap()
        .into_inner()
}

/// 変換を取り消したときの読み（server が持っている変換対象）。
async fn cancelled_reading(service: &MyKuzukeyService) -> String {
    edit(service, Action::Cancel, 0)
        .await
        .composing_text
        .unwrap()
        .hiragana
}

#[tokio::test]
async fn deletes_and_inserts_inside_clauses() {
    let service = service();
    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    assert!(started.clauses.len() >= 2, "{:?}", started.clauses);
    let tail: Vec<_> = started.clauses[1..].to_vec();
    let first = started.clauses[0].reading.clone();
    let rest: String = tail.iter().map(|c| c.reading.as_str()).collect();
    edit_text(&service, Action::SetText, &first).await;

    // 後ろの文節は変換したまま、注目文節の末尾だけが変わる
    let deleted = edit(&service, Action::DeleteChar, 0).await;
    let mut shorter = first.clone();
    shorter.pop();
    assert_eq!(deleted.clauses[0].text, shorter);
    assert_eq!(deleted.clauses[0].reading, shorter);
    assert_eq!(deleted.clauses[1..], tail);
    assert!(deleted.candidates.len() > 1, "{:?}", deleted.candidates);

    let pending = edit_text(&service, Action::Insert, "k").await;
    assert_eq!(pending.clauses[0].text, format!("{shorter}k"));
    let inserted = edit_text(&service, Action::Insert, "a").await;
    assert_eq!(inserted.clauses[0].text, format!("{shorter}か"));
    assert_eq!(inserted.clauses[0].reading, format!("{shorter}か"));
    assert_eq!(inserted.clauses[1..], tail);
    assert_eq!(
        cancelled_reading(&service).await,
        format!("{shorter}か{rest}")
    );
}

#[tokio::test]
async fn deletes_a_clause() {
    let service = service();
    append(&service, "kyouhaiitenkidesu").await;
    let started = edit(&service, Action::Start, 0).await;
    let count = started.clauses.len();
    assert!(count >= 2, "{:?}", started.clauses);
    edit(&service, Action::Focus, 1).await;

    let deleted = edit(&service, Action::DeleteClause, 0).await;
    assert_eq!(deleted.clauses.len(), count - 1);
    let expected: String = started
        .clauses
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, c)| c.reading.as_str())
        .collect();
    assert_eq!(joined_reading(&deleted), expected);
    assert_eq!(cancelled_reading(&service).await, expected);

    edit(&service, Action::Start, 0).await;
    let mut last = edit(&service, Action::DeleteClause, 0).await;
    while !last.clauses.is_empty() {
        last = edit(&service, Action::DeleteClause, 0).await;
    }
    // 全部消した応答は、状態が無いときの空の応答と区別できる
    assert!(last.composing_text.is_some());
    let lost = edit(&service, Action::DeleteClause, 0).await;
    assert!(lost.clauses.is_empty() && lost.composing_text.is_none());
    assert_eq!(append(&service, "a").await.hiragana, "あ");
}
