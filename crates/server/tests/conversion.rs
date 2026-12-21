//! 同梱する辞書を使い、サービスの関数を直接呼ぶ（名前付きパイプは使わない）。

use std::collections::HashSet;
use std::path::PathBuf;

use kuzukey_server::engine::Engine;
use kuzukey_server::reading::Segment;
use kuzukey_server::service::MyKuzukeyService;
use kuzukey_server::typo::Tuning;
use shared::proto::edit_clauses_request::Action;
use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, ClearTextRequest, ComposingText, EditClausesRequest, EditClausesResponse,
    ForgetCandidateRequest, MoveCursorRequest, RemoveTextRequest, SetContextRequest,
    ShrinkTextRequest, Suggestion, UpdateConfigRequest,
};
use tonic::Request;

mod common;

fn service() -> MyKuzukeyService {
    service_with(None)
}

fn service_with(settings_file: Option<PathBuf>) -> MyKuzukeyService {
    let engine = Engine::new(common::paths("", settings_file)).unwrap();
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
            unknown_text: false,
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

/// ライブ変換中の最初の Space は、選んでいる候補が表示している文字列と一致し、2 回目の Space で
/// その候補を選んでも表示は変わらない。
#[tokio::test]
async fn first_space_selects_the_shown_clause() {
    let service = service();
    for keys in ["kyouha", "kyouhaiitenkidesu"] {
        let shown = append(&service, keys).await.suggestions[0].text.clone();
        let started = edit(&service, Action::Start, 1).await;
        assert!(shown.starts_with(&started.clauses[0].text), "{keys}");
        let selected = started.candidates.get(started.selection as usize);
        assert_eq!(selected, Some(&started.clauses[0].text), "{keys}");
        let opened = edit(&service, Action::Select, started.selection).await;
        assert_eq!(joined_text(&opened), joined_text(&started), "{keys}");
        assert_eq!(opened.selection, started.selection, "{keys}");
        commit(&service, joined_text(&started)).await;
    }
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

/// 入力履歴を消せなかったときは、成功を返さない。
#[cfg(windows)]
#[tokio::test]
async fn reports_a_history_that_cannot_be_removed() {
    use std::os::windows::fs::OpenOptionsExt;

    let (service, directory) = learning_service("reset-failure");
    let file = directory.join("learning/memory.louds");
    std::fs::write(&file, []).unwrap();
    // 共有を許さずに開くと、消せない
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let reset = || {
        service.update_config(Request::new(UpdateConfigRequest {
            reset_learning: true,
        }))
    };
    assert_eq!(reset().await.unwrap_err().code(), tonic::Code::Internal);
    drop(held);
    reset().await.unwrap();

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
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
    // 区切ったときの文字列でもかなでもなく、助詞を残した候補を選ぶ。助詞の無い候補（「教派」）は、
    // 相性の点数に負けて先頭に出ないことがある（ADR-037）
    let particle = first.reading.chars().last().unwrap();
    let index = started
        .candidates
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, text)| **text != first.reading && **text != katakana && text.ends_with(particle))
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

/// 何度も確定した語があるとき、1 度だけのカタカナでは順位を入れ替えない。2 度目からは普通に覚える。
#[tokio::test]
async fn a_single_katakana_commit_does_not_beat_a_repeated_word() {
    for (keys, usual, katakana) in [
        ("tokusimatarou", "徳島太郎", "トクシマタロウ"),
        ("ringo", "林檎", "リンゴ"),
    ] {
        let (service, directory) = learning_service("katakana");
        let choose = async |word: &str| {
            append(&service, keys).await;
            commit(&service, word.to_string()).await;
        };
        let first = async || {
            let text = append(&service, keys).await.suggestions[0].text.clone();
            commit(&service, String::new()).await;
            text
        };
        choose(usual).await;
        choose(usual).await;
        // ファイルに保存した回数も、まだ保存していない回数と合わせて数える
        tokio::time::sleep(std::time::Duration::from_secs(7)).await;
        choose(katakana).await;
        assert_eq!(first().await, usual);
        choose(katakana).await;
        assert_eq!(first().await, katakana);

        drop(service);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}

/// 1 度の確定は、品詞の違う語をつないだ文でも、部分確定でも、1 度と数える。
#[tokio::test]
async fn counts_each_commit_once() {
    let (service, directory) = learning_service("count-once");
    let choose = async |keys: &str, word: &str| {
        append(&service, keys).await;
        commit(&service, word.to_string()).await;
    };
    let first = async |keys: &str| {
        let text = append(&service, keys).await.suggestions[0].text.clone();
        commit(&service, String::new()).await;
        text
    };
    // 1 度しか確定していない漢字には、1 度のカタカナが勝つ
    choose("tokusimatarou", "徳島太郎").await;
    choose("tokusimatarou", "トクシマタロウ").await;
    assert_eq!(first("tokusimatarou").await, "トクシマタロウ");

    choose("ringo", "林檎").await;
    choose("ringo", "林檎").await;
    let typed = append(&service, "ringowotaberu").await;
    let part = typed
        .suggestions
        .iter()
        .find(|s| s.text == "リンゴ")
        .unwrap();
    service
        .shrink_text(Request::new(ShrinkTextRequest {
            offset: part.corresponding_count,
            committed_text: part.text.clone(),
            committed_index: 0,
        }))
        .await
        .unwrap();
    commit(&service, "を食べる".to_string()).await;
    assert_eq!(first("ringo").await, "林檎");

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 2 回目で覚える設定では、カタカナも 2 回目から先頭に出る。
#[tokio::test]
async fn learns_katakana_on_the_configured_commit() {
    let (service, directory) = learning_service("katakana-threshold");
    drop(service);
    std::fs::write(
        directory.join("settings.json"),
        r#"{"learning":{"enable":true,"threshold":2}}"#,
    )
    .unwrap();
    let service = service_with(Some(directory.join("settings.json")));
    for (word, shown) in [
        ("林檎", None),
        ("林檎", None),
        ("林檎", Some("林檎")),
        ("リンゴ", Some("林檎")),
        ("リンゴ", Some("リンゴ")),
    ] {
        append(&service, "ringo").await;
        commit(&service, word.to_string()).await;
        let text = append(&service, "ringo").await.suggestions[0].text.clone();
        commit(&service, String::new()).await;
        assert!(shown.is_none_or(|shown| shown == text), "{word}: {text}");
    }

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test]
async fn learns_after_the_configured_number_of_commits() {
    let (service, directory) = learning_service("threshold");
    std::fs::write(
        directory.join("settings.json"),
        r#"{"learning":{"enable":true,"threshold":2}}"#,
    )
    .unwrap();
    let service = {
        drop(service);
        service_with(Some(directory.join("settings.json")))
    };

    let suggestions = append(&service, "kanji").await.suggestions;
    let first = suggestions[0].text.clone();
    let (index, chosen) = suggestions
        .iter()
        .enumerate()
        .find(|(_, s)| s.subtext.is_empty() && s.text != first && s.text != "カンジ")
        .map(|(index, s)| (index, s.text.clone()))
        .unwrap();
    let mut shown = Vec::new();
    for _ in 0..2 {
        service
            .clear_text(Request::new(ClearTextRequest {
                committed_text: chosen.clone(),
                committed_index: index as i32,
                unknown_text: false,
            }))
            .await
            .unwrap();
        // 確定した語の続きではない場所に、打ち直す
        service
            .set_context(Request::new(SetContextRequest::default()))
            .await
            .unwrap();
        let suggestions = append(&service, "kanji").await.suggestions;
        shown.push(suggestions[0].text.clone());
        if shown.len() == 1 {
            // 同じ候補をもう一度確定できる位置にあること
            assert_eq!(suggestions[index].text, chosen);
        }
    }
    // 1 回目では順位を変えず、2 回目で覚える
    assert_eq!(shown, [first, chosen]);

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test]
async fn keeps_the_width_of_typed_digits() {
    let service = service();
    let composing = append(&service, "１ko").await;
    assert!(composing.suggestions.iter().any(|s| s.text == "１個"));
    commit(&service, String::new()).await;

    // かなの読みから作られた数字は、打った数字の幅を受け取らない
    let composing = append(&service, "zyuunizini１kai").await;
    let texts: Vec<&str> = composing
        .suggestions
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert!(texts.contains(&"12時に１回"), "{texts:?}");
}

#[tokio::test]
async fn lists_both_widths_of_a_typed_digit_clause() {
    let service = service();
    append(&service, "９").await;
    let started = edit(&service, Action::Start, 0).await;
    let count = |text: &str| started.candidates.iter().filter(|c| *c == text).count();
    assert_eq!(
        (count("９"), count("9")),
        (1, 1),
        "{:?}",
        started.candidates
    );
    assert_eq!(started.clauses[0].text, "９");
}

#[tokio::test]
async fn deletes_a_wide_digit_from_a_clause() {
    let service = service();
    // クライアントと同じく 1 打鍵ずつ送る
    append(&service, "１").await;
    append(&service, "２").await;
    edit(&service, Action::Start, 0).await;
    let deleted = edit(&service, Action::DeleteChar, 0).await;
    assert_eq!(joined_reading(&deleted), "１", "{deleted:?}");
    assert_eq!(joined_text(&deleted), "１", "{deleted:?}");
    let inserted = service
        .edit_clauses(Request::new(EditClausesRequest {
            action: Action::Insert.into(),
            value: 0,
            text: "３".to_string(),
        }))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(joined_reading(&inserted), "１３", "{inserted:?}");
    assert_eq!(joined_text(&inserted), "１３", "{inserted:?}");
}

#[tokio::test]
async fn learns_a_typed_clause_word_on_the_configured_commit() {
    let (service, directory) = learning_service("typed-threshold");
    drop(service);
    std::fs::write(
        directory.join("settings.json"),
        r#"{"learning":{"enable":true,"threshold":2}}"#,
    )
    .unwrap();
    let service = service_with(Some(directory.join("settings.json")));
    // クライアントと同じく 1 打鍵ずつ送り、文節変換で選んで確定する
    let mut positions = Vec::new();
    for _ in 0..3 {
        for key in "kanji".chars() {
            append(&service, &key.to_string()).await;
        }
        let started = edit(&service, Action::Start, 1).await;
        let index = started.candidates.iter().position(|c| c == "幹事").unwrap();
        positions.push(index);
        edit(&service, Action::Select, index as i32).await;
        service
            .clear_text(Request::new(ClearTextRequest {
                committed_text: "幹事".to_string(),
                committed_index: index as i32,
                unknown_text: false,
            }))
            .await
            .unwrap();
    }
    // 1 回目では順位を変えず、2 回目で上がる
    assert_eq!(positions[1], positions[0], "{positions:?}");
    assert!(positions[2] < positions[1], "{positions:?}");

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test]
async fn shows_a_conversion_of_the_typed_reading_first() {
    let service = service();
    for (keys, expected) in [
        ("kanji", "感じ"),
        ("kikai", "機会"),
        ("otukaresama", "お疲れ様"),
    ] {
        for key in keys.chars() {
            append(&service, &key.to_string()).await;
        }
        let suggestions = append(&service, "").await.suggestions;
        assert_eq!(suggestions[0].text, expected, "{keys}: {suggestions:?}");
        service
            .clear_text(Request::new(ClearTextRequest::default()))
            .await
            .unwrap();
    }
}

/// 打ったかなに戻る予測（「感じで」の「かんじ」）は、読みに収まる同じ文字列の候補に置き換わり、
/// 確定しても打っていない語を数えない。
#[tokio::test]
async fn does_not_learn_words_beyond_the_typed_reading() {
    let (service, directory) = learning_service("beyond");
    drop(service);
    // 回数を数えた語が `selections.json` に残るように、覚える回数を大きくする
    std::fs::write(
        directory.join("settings.json"),
        r#"{"learning":{"enable":true,"threshold":9}}"#,
    )
    .unwrap();
    let service = service_with(Some(directory.join("settings.json")));

    // 出た候補を 1 つずつ確定する。クライアントと同じく 1 打鍵ずつ送る
    let type_word = async || {
        service
            .clear_text(Request::new(ClearTextRequest::default()))
            .await
            .unwrap();
        for key in "kanji".chars() {
            append(&service, &key.to_string()).await;
        }
        append(&service, "").await.suggestions
    };
    let count = type_word().await.len();
    for index in 0..count {
        let text = type_word().await[index].text.clone();
        service
            .clear_text(Request::new(ClearTextRequest {
                committed_text: text,
                committed_index: index as i32,
                unknown_text: false,
            }))
            .await
            .unwrap();
    }
    // 保存は応答の後にまとめて行われる
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;

    let saved = std::fs::read_to_string(directory.join("learning/selections.json")).unwrap();
    let entries: Vec<(String, String, u32)> = serde_json::from_str(&saved).unwrap();
    assert!(
        entries
            .iter()
            .all(|(reading, _, _)| "カンジ".contains(reading.as_str())),
        "{saved}"
    );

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
    // 語釈を同じ表記の別の語から選ぶために、候補は読みを持つ
    assert_eq!(kanji.reading, "かんじ");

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

/// 覚えた候補には印が付き、忘れると印が外れて元の順に戻る。覚えていない候補は忘れられない。
#[tokio::test]
async fn forgets_a_learned_candidate() {
    let (service, directory) = learning_service("forget");
    let type_kanji = async || {
        service
            .clear_text(Request::new(ClearTextRequest::default()))
            .await
            .unwrap();
        for key in "kanji".chars() {
            append(&service, &key.to_string()).await;
        }
        append(&service, "").await.suggestions
    };
    let position =
        |suggestions: &[Suggestion]| suggestions.iter().position(|s| s.text == "幹事").unwrap();
    let before = type_kanji().await;
    let original = position(&before);
    assert!(before.iter().all(|s| !s.learned), "{before:?}");
    service
        .clear_text(Request::new(ClearTextRequest {
            committed_text: "幹事".to_string(),
            committed_index: original as i32,
            unknown_text: false,
        }))
        .await
        .unwrap();

    let learned = type_kanji().await;
    let index = position(&learned);
    assert!(learned[index].learned, "{learned:?}");
    assert!(index < original);
    let forget = |index: usize, text: &str| {
        service.forget_candidate(Request::new(ForgetCandidateRequest {
            index: index as i32,
            text: text.to_string(),
        }))
    };
    // 違う文字列（一覧が変わった）・覚えていない候補は何もしない
    assert!(!forget(index, "感じ").await.unwrap().into_inner().forgotten);
    let other = learned.iter().position(|s| !s.learned).unwrap();
    assert!(
        !forget(other, &learned[other].text)
            .await
            .unwrap()
            .into_inner()
            .forgotten
    );
    assert!(forget(index, "幹事").await.unwrap().into_inner().forgotten);
    assert!(!forget(index, "幹事").await.unwrap().into_inner().forgotten);

    let after = type_kanji().await;
    assert_eq!(position(&after), original, "{after:?}");
    assert!(after.iter().all(|s| !s.learned), "{after:?}");

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 入力を続けたまま忘れても、前の変換の途中結果から覚えた語が戻らない。語をつないだ記憶（「紙を」）も残らない。
#[tokio::test]
async fn forgotten_words_do_not_come_back() {
    let (service, directory) = learning_service("forget-again");
    let type_keys = async |keys: &str| {
        service
            .clear_text(Request::new(ClearTextRequest::default()))
            .await
            .unwrap();
        for key in keys.chars() {
            append(&service, &key.to_string()).await;
        }
        append(&service, "").await.suggestions
    };
    for (keys, word) in [("kanji", "幹事"), ("kamiwo", "髪を")] {
        let before = type_keys(keys).await;
        let index = before.iter().position(|s| s.text == word).unwrap();
        service
            .clear_text(Request::new(ClearTextRequest {
                committed_text: word.to_string(),
                committed_index: index as i32,
                unknown_text: false,
            }))
            .await
            .unwrap();

        let learned = type_keys(keys).await;
        let index = learned.iter().position(|s| s.text == word).unwrap();
        assert!(learned[index].learned, "{keys}: {learned:?}");
        let forgotten = service
            .forget_candidate(Request::new(ForgetCandidateRequest {
                index: index as i32,
                text: word.to_string(),
            }))
            .await
            .unwrap()
            .into_inner()
            .forgotten;
        assert!(forgotten);
        // 同じ読みのまま変換し直す
        let again = append(&service, "").await.suggestions;
        assert!(again.iter().all(|s| !s.learned), "{keys}: {again:?}");
        append(&service, "h").await;
        let longer = append(&service, "a").await.suggestions;
        assert!(longer.iter().all(|s| !s.learned), "{keys}+ha: {longer:?}");
        service
            .remove_text(Request::new(RemoveTextRequest::default()))
            .await
            .unwrap();
        let back = service
            .remove_text(Request::new(RemoveTextRequest::default()))
            .await
            .unwrap()
            .into_inner()
            .composing_text
            .unwrap()
            .suggestions;
        assert!(back.iter().all(|s| !s.learned), "{keys} back: {back:?}");
        let typed = type_keys(keys).await;
        assert!(typed.iter().all(|s| !s.learned), "{keys}: {typed:?}");
    }

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 約 20 語のユーザー辞書（中黒・ゔ・長音・短縮よみ・同じ読みの複数語・前方一致になる読みを含む）。
const COMPARISON_DICTIONARY: &str = r#"{"entries":[
    {"reading":"えふ・えふ","word":"中黒の試験語","pos":"noun"},
    {"reading":"さん・ば","word":"中黒の短縮語","pos":"short-reading"},
    {"reading":"ゔぁいおりん","word":"ヴァ試験","pos":"noun"},
    {"reading":"らーめん","word":"拉麺試験","pos":"proper-noun"},
    {"reading":"ぜっと","word":"Z試験","pos":"short-reading"},
    {"reading":"ぜっとえっくす","word":"ZX試験","pos":"short-reading"},
    {"reading":"ほげふが","word":"甲試験","pos":"noun"},
    {"reading":"ほげふが","word":"乙試験","pos":"person"},
    {"reading":"ほげふが","word":"丙試験","pos":"place"},
    {"reading":"ほげ","word":"穂毛試験","pos":"noun"},
    {"reading":"ほげふがぴよ","word":"長い試験","pos":"organization"},
    {"reading":"ほげふがぴよぴよ","word":"さらに長い試験","pos":"noun"},
    {"reading":"かわさき","word":"川崎試験","pos":"surname"},
    {"reading":"かわ","word":"河試験","pos":"given-name"},
    {"reading":"もげら","word":"もげら試験","pos":"noun"},
    {"reading":"もげらもげら","word":"もげらもげら試験","pos":"short-reading"},
    {"reading":"くずきー","word":"葛木試験","pos":"proper-noun"},
    {"reading":"くずきーぼーど","word":"葛木盤試験","pos":"noun"},
    {"reading":"てすと","word":"テスト試験","pos":"noun"},
    {"reading":"てすと","word":"TEST試験","pos":"short-reading"}
]}"#;

/// 入力を 1 打鍵ずつ送り、打鍵ごとの候補列 (文字列, 対応する打鍵数, 残りの読み) を集める。
async fn suggestions_per_keystroke(
    service: &MyKuzukeyService,
    keys: &str,
) -> Vec<Vec<(String, i32, String)>> {
    let mut states = Vec::new();
    for key in keys.chars() {
        let composing_text = append(service, &key.to_string()).await;
        states.push(
            composing_text
                .suggestions
                .iter()
                .map(|s| (s.text.clone(), s.corresponding_count, s.subtext.clone()))
                .collect(),
        );
    }
    service
        .clear_text(Request::new(ClearTextRequest::default()))
        .await
        .unwrap();
    states
}

/// 比較に使う入力と、最後の打鍵で候補に出るはずのユーザー語。
const COMPARISON_INPUTS: [(&str, &[&str]); 11] = [
    ("efu・efu", &["中黒の試験語"]),
    ("san・ba", &["中黒の短縮語"]),
    ("vaiorin", &["ヴァ試験"]),
    ("raーmen", &["拉麺試験"]),
    ("zettoekkusu", &["ZX試験"]),
    ("hogefugapiyopiyo", &["さらに長い試験"]),
    ("kawasaki", &["川崎試験"]),
    ("mogeramogera", &["もげらもげら試験"]),
    ("kuzukiーboーdo", &["葛木盤試験"]),
    ("tesuto", &["テスト試験", "TEST試験"]),
    ("kyouhatesutodesu", &[]),
];

/// LOUDS と動的の候補列の差。各要素は「文字列/対応する打鍵数/残りの読み」。
#[derive(Debug, PartialEq)]
struct Difference {
    only_louds: Vec<String>,
    only_dynamic: Vec<String>,
    /// 両方にある候補の並びが違うとき、最初に食い違う位置の (LOUDS, 動的)
    first_order_difference: Option<(String, String)>,
}

fn label((text, count, subtext): &(String, i32, String)) -> String {
    format!("{text}/{count}/{subtext}")
}

fn difference(louds: &[(String, i32, String)], dynamic: &[(String, i32, String)]) -> Difference {
    let common_louds: Vec<_> = louds.iter().filter(|e| dynamic.contains(e)).collect();
    let common_dynamic: Vec<_> = dynamic.iter().filter(|e| louds.contains(e)).collect();
    Difference {
        only_louds: louds
            .iter()
            .filter(|e| !dynamic.contains(e))
            .map(label)
            .collect(),
        only_dynamic: dynamic
            .iter()
            .filter(|e| !louds.contains(e))
            .map(label)
            .collect(),
        first_order_difference: common_louds
            .iter()
            .zip(&common_dynamic)
            .find(|(a, b)| a != b)
            .map(|(a, b)| (label(a), label(b))),
    }
}

fn pinned(
    only_louds: &[&str],
    only_dynamic: &[&str],
    first_order_difference: Option<(&str, &str)>,
) -> Difference {
    Difference {
        only_louds: only_louds.iter().map(ToString::to_string).collect(),
        only_dynamic: only_dynamic.iter().map(ToString::to_string).collect(),
        first_order_difference: first_order_difference.map(|(a, b)| (a.to_string(), b.to_string())),
    }
}

/// 同じ辞書で LOUDS の経路と動的の経路が返す候補の違い (入力, 何打鍵目か)。
///
/// 打ち間違いの補正（「hog」を「ほご」と読むなど）で出る候補がある打鍵での、
/// 1. 補正で当たったユーザー語の評価が、動的では減点され LOUDS では減点されない
/// 2. 同点のときの並びが、動的は全ノードの前、LOUDS は先頭文字の辞書の後
///
/// と、打ちかけのローマ字がある打鍵（「kawas」「kawasak」）での、
/// 3. LOUDS は打ちかけのローマ字からもユーザー語を予測し、動的は予測しない
///
/// に当たる差だけである（ADR-033）。それ以外の打鍵では、候補列は完全に一致する。
fn known_differences() -> Vec<((&'static str, usize), Difference)> {
    vec![
        (
            ("hogefugapiyopiyo", 4),
            pinned(&[], &[], Some(("穂毛試験/4/f", "ほげf/5/"))),
        ),
        (
            ("hogefugapiyopiyo", 7),
            pinned(&[], &["穂毛試験婦画/8/"], None),
        ),
        (
            ("hogefugapiyopiyo", 8),
            pinned(&[], &["穂毛試験付がp/9/"], None),
        ),
        (
            ("kawasaki", 4),
            pinned(&[], &[], Some(("川s/5/", "交わす/5/"))),
        ),
        (
            ("kawasaki", 6),
            pinned(&[], &[], Some(("川崎試験/7/", "川崎/7/"))),
        ),
        (
            ("mogeramogera", 11),
            pinned(
                &[],
                &[],
                Some(("もげら試験モゲラ/12/", "モゲラもげら試験/12/")),
            ),
        ),
        (
            ("kuzukiーboーdo", 2),
            pinned(&[], &["クズ/3/"], Some(("くz/3/", "くじ/3/"))),
        ),
        (
            ("tesuto", 5),
            pinned(&[], &[], Some(("TEST試験/6/", "テスト試験/6/"))),
        ),
    ]
}

/// 打ち間違いの補正の探索に、時間の上限を付けないサービス。リリースビルドの上限（40 ms）があると、
/// 負荷で試す読みの数が変わり、2 つの経路の候補を比べられない。
fn unhurried_service(settings_file: PathBuf) -> MyKuzukeyService {
    let mut engine = Engine::new(common::paths("", Some(settings_file))).unwrap();
    engine.set_typo_tuning(Tuning {
        budget_ms: 0,
        ..Tuning::default()
    });
    MyKuzukeyService::new(engine)
}

fn write_settings_directory(name: &str, dictionary: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("user_dictionary.json"), dictionary).unwrap();
    directory
}

fn cache_folders(directory: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(directory.join("user_dictionary_cache"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn louds_and_dynamic_user_dictionaries_suggest_the_same_candidates() {
    let louds_directory = write_settings_directory("kuzukey-server-louds", COMPARISON_DICTIONARY);
    let louds = unhurried_service(louds_directory.join("settings.json"));
    // user_dictionary_cache が普通のファイルだと、フォルダーを作れず動的の経路に戻る
    let dynamic_directory =
        write_settings_directory("kuzukey-server-dynamic", COMPARISON_DICTIONARY);
    std::fs::write(
        dynamic_directory.join("user_dictionary_cache"),
        "not a directory",
    )
    .unwrap();
    let dynamic = unhurried_service(dynamic_directory.join("settings.json"));

    // 片方は LOUDS のフォルダーを作り、もう片方は作っていない
    let folders = cache_folders(&louds_directory);
    assert_eq!(folders.len(), 1, "{folders:?}");
    let folder = louds_directory
        .join("user_dictionary_cache")
        .join(&folders[0]);
    assert!(folder.join("user.louds").is_file());
    assert!(folder.join("user_shortcuts.louds").is_file());
    assert!(dynamic_directory.join("user_dictionary_cache").is_file());

    let known = known_differences();
    let mut seen = Vec::new();
    for (keys, expected_words) in COMPARISON_INPUTS {
        let from_louds = suggestions_per_keystroke(&louds, keys).await;
        let from_dynamic = suggestions_per_keystroke(&dynamic, keys).await;
        assert_eq!(from_louds.len(), from_dynamic.len());
        for (index, (a, b)) in from_louds.iter().zip(&from_dynamic).enumerate() {
            let actual = difference(a, b);
            let expected = known
                .iter()
                .find(|(key, _)| *key == (keys, index))
                .map(|(_, difference)| difference);
            match expected {
                Some(expected) => {
                    assert_eq!(&actual, expected, "{keys} at keystroke {index}");
                    seen.push((keys, index));
                }
                None => assert_eq!(
                    actual,
                    pinned(&[], &[], None),
                    "{keys} at keystroke {index}"
                ),
            }
        }
        // どちらの経路も、最後の打鍵でユーザー語を出す
        for words in [&from_louds, &from_dynamic] {
            let last = words.last().unwrap();
            for word in expected_words {
                assert!(
                    last.iter().any(|(text, _, _)| text == word),
                    "{word} is not suggested for {keys}"
                );
            }
        }
    }
    // 取りこぼし（差が無くなった打鍵）に気づけるよう、固定した差が全部出たことも確かめる
    assert_eq!(seen.len(), known.len());

    drop(louds);
    drop(dynamic);
    std::fs::remove_dir_all(&louds_directory).unwrap();
    std::fs::remove_dir_all(&dynamic_directory).unwrap();
}

async fn reload(service: &MyKuzukeyService) {
    service
        .update_config(Request::new(UpdateConfigRequest::default()))
        .await
        .unwrap();
}

async fn final_suggestions(service: &MyKuzukeyService, keys: &str) -> Vec<String> {
    let mut texts = Vec::new();
    for key in keys.chars() {
        texts = append(service, &key.to_string())
            .await
            .suggestions
            .into_iter()
            .map(|s| s.text)
            .collect();
    }
    service
        .clear_text(Request::new(ClearTextRequest::default()))
        .await
        .unwrap();
    texts
}

#[tokio::test]
async fn reloading_the_user_dictionary_replaces_words_and_the_old_cache() {
    let directory = write_settings_directory(
        "kuzukey-server-reload",
        r#"{"entries":[
            {"reading":"ほほえみぽ","word":"旧語QQ","pos":"noun"},
            {"reading":"ふるいた","word":"旧短縮QQ","pos":"short-reading"}
        ]}"#,
    );
    let service = service_with(Some(directory.join("settings.json")));
    let before = cache_folders(&directory);
    assert_eq!(before.len(), 1, "{before:?}");
    assert!(final_suggestions(&service, "hohoemipo")
        .await
        .contains(&"旧語QQ".to_string()));
    assert!(final_suggestions(&service, "huruita")
        .await
        .contains(&"旧短縮QQ".to_string()));

    std::fs::write(
        directory.join("user_dictionary.json"),
        r#"{"entries":[
            {"reading":"ぬるぽが","word":"新語QQ","pos":"noun"}
        ]}"#,
    )
    .unwrap();
    reload(&service).await;

    let after = cache_folders(&directory);
    assert_eq!(after.len(), 1, "{after:?}");
    assert_ne!(after, before);
    let texts = final_suggestions(&service, "nurupoga").await;
    assert!(texts.contains(&"新語QQ".to_string()), "{texts:?}");
    let texts = final_suggestions(&service, "hohoemipo").await;
    assert!(!texts.contains(&"旧語QQ".to_string()), "{texts:?}");
    let texts = final_suggestions(&service, "huruita").await;
    assert!(!texts.contains(&"旧短縮QQ".to_string()), "{texts:?}");

    // 空にすると、古いフォルダーも片付き、新語QQも出なくなる
    std::fs::write(directory.join("user_dictionary.json"), r#"{"entries":[]}"#).unwrap();
    reload(&service).await;
    assert!(cache_folders(&directory).is_empty());
    let texts = final_suggestions(&service, "nurupoga").await;
    assert!(!texts.contains(&"新語QQ".to_string()), "{texts:?}");

    drop(service);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 候補に無い文字列（F6〜F10 の表示）を確定したら、その前に確定した語の続きにしない。
/// 取り消しでは、前に確定した語の続きのまま。
#[tokio::test]
async fn forgets_the_left_when_an_unknown_text_is_committed() {
    let service = service();
    for (unknown_text, partial, expected) in [
        (false, false, "行こう"),
        (true, false, "以降"),
        (false, true, "以降"),
    ] {
        service
            .set_context(Request::new(SetContextRequest::default()))
            .await
            .unwrap();
        assert_eq!(
            commit_first_suggestion(&service, "ryokouni").await,
            "旅行に"
        );
        append(&service, "toukyou").await;
        if partial {
            shrink(&service, 7).await;
        } else {
            service
                .clear_text(Request::new(ClearTextRequest {
                    unknown_text,
                    ..Default::default()
                }))
                .await
                .unwrap();
        }
        let found = append(&service, "ikou").await.suggestions;
        assert_eq!(found[0].text, expected, "{unknown_text} {partial}");
        commit(&service, String::new()).await;
    }
}

fn phrases(phrases: &[(&str, &str)]) -> Vec<Segment> {
    phrases
        .iter()
        .map(|&(text, reading)| Segment {
            text: text.to_string(),
            reading: reading.to_string(),
        })
        .collect()
}

#[test]
fn reconverts_a_committed_text() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    let segments = phrases(&[
        ("今日は", "きょうは"),
        ("良い", "いい"),
        ("天気で", "てんきで"),
        ("３個", "3こ"),
    ]);
    let started = engine.reconvert(&segments);
    assert_eq!(joined_text(&started), "今日は良い天気で３個");
    assert_eq!(joined_reading(&started), "きょうはいいてんきで3こ");
    assert_eq!((started.focus, started.selection), (0, 0));
    let composing = started.composing_text.unwrap();
    assert_eq!(composing.hiragana, "きょうはいいてんきで3こ");
    assert!(!composing.suggestions.is_empty());

    // どの文節も、0 番目が元の表記で、同じ候補は 2 つ無い
    for (index, segment) in segments.iter().enumerate() {
        let value = i32::from(index > 0);
        let focused = engine.edit_clauses(Action::Focus, value);
        assert_eq!(focused.candidates.first(), Some(&segment.text));
        assert!(focused.candidates.len() > 1, "{:?}", focused.candidates);
        let unique: HashSet<&String> = focused.candidates.iter().collect();
        assert_eq!(
            unique.len(),
            focused.candidates.len(),
            "{:?}",
            focused.candidates
        );
        assert_eq!(joined_text(&focused), "今日は良い天気で３個");
    }

    let cancelled = engine.edit_clauses(Action::Cancel, 0);
    assert_eq!(
        cancelled.composing_text.unwrap().hiragana,
        "きょうはいいてんきで3こ"
    );

    engine.reconvert(&segments);
    let resized = engine.edit_clauses(Action::Resize, -1);
    assert_eq!(joined_reading(&resized), "きょうはいいてんきで3こ");
    assert_eq!(resized.clauses[0].reading, "きょう");

    // 変換できないときは、何も入力していない状態になる
    assert_eq!(engine.reconvert(&[]), EditClausesResponse::default());
    assert_eq!(engine.edit_clauses(Action::Start, 0).clauses, []);
}

/// 打った英字が無い文節には、ローマ字の候補を出す設定でも「きょうは,」のような候補を足さない。
#[test]
fn adds_no_romaji_choice_without_typed_keys() {
    let directory = std::env::temp_dir().join(format!("kuzukey-no-romaji-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"candidates":{"romaji":true}}"#).unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();

    let response = engine.reconvert(&phrases(&[("今日は、", "きょうは、")]));
    assert!(
        !response.candidates.contains(&"きょうは,".to_string()),
        "{:?}",
        response.candidates
    );

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 文節が固定できる、4 つの文節。
const FOUR_PHRASES: [(&str, &str); 4] = [
    ("今日は", "きょうは"),
    ("良い", "いい"),
    ("天気で", "てんきで"),
    ("歩く", "あるく"),
];

fn decided(response: &EditClausesResponse) -> Vec<bool> {
    response.clauses.iter().map(|c| c.decided).collect()
}

fn texts(response: &EditClausesResponse) -> Vec<&str> {
    response.clauses.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn decides_clauses_in_any_order() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    engine.reconvert(&phrases(&FOUR_PHRASES));
    engine.edit_clauses(Action::Focus, 1);

    // 印を付けるだけで、文字列は変わらず、注目は右の未決定へ
    let marked = engine.edit_clauses(Action::Decide, 0);
    assert_eq!(decided(&marked), [false, true, false, false]);
    assert_eq!((marked.committed, marked.focus), (0, 2));
    assert_eq!(joined_text(&marked), "今日は良い天気で歩く");

    // 移動は決定済みを飛ばす
    assert_eq!(engine.edit_clauses(Action::Focus, -1).focus, 0);
    assert_eq!(engine.edit_clauses(Action::Focus, 1).focus, 2);
    assert_eq!(engine.edit_clauses(Action::Focus, i32::MAX).focus, 3);
    // 最後を決定すると、左端から
    let marked = engine.edit_clauses(Action::Decide, 0);
    assert_eq!((marked.committed, marked.focus), (0, 0));
    assert_eq!(engine.edit_clauses(Action::Focus, i32::MAX).focus, 2);
    assert_eq!(engine.edit_clauses(Action::Focus, 1).focus, 0);
    assert_eq!(engine.edit_clauses(Action::Focus, -1).focus, 2);
    assert_eq!(engine.edit_clauses(Action::Focus, i32::MIN).focus, 0);

    // 先頭から続く決定済みは確定し、残りの印は残る
    let committed = engine.edit_clauses(Action::Decide, 0);
    assert_eq!((committed.committed, committed.focus), (2, 0));
    assert_eq!(texts(&committed), ["天気で", "歩く"]);
    assert_eq!(decided(&committed), [false, true]);
}

#[test]
fn commits_typed_clauses_decided_out_of_order() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    engine.append_text("kyouhaiitenkidesu");
    let started = engine.edit_clauses(Action::Start, 0);
    let count = started.clauses.len();
    assert!(count >= 2, "{:?}", started.clauses);
    engine.edit_clauses(Action::Focus, 1);
    assert_eq!(engine.edit_clauses(Action::Decide, 0).committed, 0);
    engine.edit_clauses(Action::Focus, i32::MIN);
    let rest = engine.edit_clauses(Action::Decide, 0);
    // 最後の 1 つは残す（client が全体の確定にする）
    let committed = (count - 1).min(2);
    assert_eq!(rest.committed, i32::try_from(committed).unwrap());
    let reading: String = started.clauses[committed..]
        .iter()
        .map(|c| c.reading.as_str())
        .collect();
    assert_eq!(joined_reading(&rest), reading);
    assert_eq!(
        engine
            .edit_clauses(Action::Cancel, 0)
            .composing_text
            .unwrap()
            .hiragana,
        reading
    );
}

#[test]
fn edits_around_decided_clauses() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    engine.reconvert(&phrases(&FOUR_PHRASES));
    engine.edit_clauses(Action::Focus, 1);
    engine.edit_clauses(Action::Focus, 1);
    engine.edit_clauses(Action::Decide, 0);
    engine.edit_clauses(Action::Focus, i32::MIN);

    // 決定済みの「天気で」は、伸ばしても越えず、壊れない
    let resized = (0..10)
        .map(|_| engine.edit_clauses(Action::Resize, 1))
        .last()
        .unwrap();
    assert_eq!(resized.clauses[0].reading, "きょうはいい");
    assert_eq!(texts(&resized)[1..], ["天気で", "歩く"]);
    assert_eq!(decided(&resized), [false, true, false]);

    // 消した後の注目は、決定済みを避ける
    let deleted = engine.edit_clauses(Action::DeleteClause, 0);
    assert_eq!(texts(&deleted), ["天気で", "歩く"]);
    assert_eq!(deleted.focus, 1);

    engine.reconvert(&phrases(&FOUR_PHRASES));
    engine.edit_clauses(Action::Focus, i32::MAX);
    engine.edit_clauses(Action::Decide, 0);
    assert_eq!(engine.edit_clauses(Action::Focus, i32::MAX).focus, 2);
}

/// client は、削除で先頭に来た決定済みの文節を CommitFirst で確定する。
#[test]
fn commits_a_decided_clause_left_at_the_head_by_a_deletion() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    engine.reconvert(&phrases(&FOUR_PHRASES));
    engine.edit_clauses(Action::Focus, 1);
    engine.edit_clauses(Action::Decide, 0);
    engine.edit_clauses(Action::Focus, i32::MIN);
    let deleted = engine.edit_clauses(Action::DeleteClause, 0);
    assert_eq!(decided(&deleted), [true, false, false]);

    let committed = engine.edit_clauses(Action::CommitFirst, 0);
    assert_eq!(texts(&committed), texts(&deleted)[1..]);
    // 注目は、同じ文節のまま
    assert_eq!((deleted.focus, committed.focus), (1, 0));
}

#[test]
fn learns_a_decided_clause_once_when_committed() {
    let directory = std::env::temp_dir().join(format!("kuzukey-decide-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"learning":{"enable":true,"threshold":2}}"#).unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();
    let segments = phrases(&[("今日の", "きょうの"), ("感じ", "かんじ"), ("です", "です")]);
    let choose = |engine: &mut Engine| {
        engine.reconvert(&segments);
        let second = engine.edit_clauses(Action::Focus, 1);
        let index = second.candidates.iter().position(|c| c == "幹事").unwrap();
        engine.edit_clauses(Action::Select, i32::try_from(index).unwrap())
    };
    let learned = |engine: &mut Engine| {
        engine.reconvert(&segments);
        let second = engine.edit_clauses(Action::Focus, 1);
        let index = second.candidates.iter().position(|c| c == "幹事").unwrap();
        second.learned[index]
    };

    // 2 番目に印を付けてから 1 番目を決定して 2 番目まで確定し、残りを全体の確定にする
    choose(&mut engine);
    assert_eq!(engine.edit_clauses(Action::Decide, 0).committed, 0);
    engine.edit_clauses(Action::Focus, i32::MIN);
    let rest = engine.edit_clauses(Action::Decide, 0);
    assert_eq!(rest.committed, 2);
    engine.commit_text(&joined_text(&rest), 0);
    assert!(!learned(&mut engine));

    let selected = choose(&mut engine);
    engine.commit_text(&joined_text(&selected), 0);
    assert!(learned(&mut engine));

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn learns_only_the_reconverted_clauses() {
    let directory = std::env::temp_dir().join(format!("kuzukey-reconvert-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"learning":{"enable":true,"threshold":1}}"#).unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();
    let segments = phrases(&[("今日の", "きょうの"), ("感じ", "かんじ")]);
    let learned_clauses = |engine: &mut Engine| {
        let first = engine.reconvert(&segments);
        let second = engine.edit_clauses(Action::Focus, 1);
        [first, second]
    };

    // 元の表記のまま確定しても、何も覚えない
    engine.reconvert(&segments);
    engine.commit_text("今日の感じ", 0);
    let [first, second] = learned_clauses(&mut engine);
    assert!(!first.learned.contains(&true), "{:?}", first.candidates);
    assert!(!second.learned.contains(&true), "{:?}", second.candidates);

    // 2 番目の文節だけ選び直して確定する
    let index = second.candidates.iter().position(|c| c == "幹事").unwrap();
    let selected = engine.edit_clauses(Action::Select, i32::try_from(index).unwrap());
    engine.commit_text(&joined_text(&selected), 0);
    let [first, second] = learned_clauses(&mut engine);
    assert!(!first.learned.contains(&true), "{:?}", first.candidates);
    let index = second.candidates.iter().position(|c| c == "幹事").unwrap();
    assert!(second.learned[index], "{:?}", second.candidates);

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 内蔵辞書に足した苗字と下の名前（ADR-045）が候補に出る。
#[tokio::test]
async fn added_names_are_candidates() {
    let service = service();
    for (reading, name) in [("ひまり", "陽葵"), ("ゆいと", "結翔"), ("えま", "咲茉")]
    {
        commit(&service, String::new()).await;
        let composing = append(&service, reading).await;
        assert!(
            composing.suggestions.iter().any(|s| s.text == name),
            "{reading} {name}"
        );
    }
}
