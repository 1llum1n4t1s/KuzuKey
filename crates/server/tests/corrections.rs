//! 訂正の記録（`corrections.jsonl`）。同梱する辞書を使う。

use std::path::PathBuf;

use kuzukey_server::engine::Engine;
use kuzukey_server::reading::Segment;
use serde_json::Value;
use shared::proto::edit_clauses_request::Action;
use shared::proto::Suggestion;

mod common;

use common::Home;

const ON: &str =
    r#"{"learning":{"enable":false,"record_corrections":true},"candidates":{"prediction":false}}"#;

/// 設定を置いた一時フォルダーと、それを使う Engine
fn setup(name: &str, settings: &str) -> (Home, Engine) {
    let home = Home::new(name, settings);
    let engine = home.engine();
    (home, engine)
}

/// 一時フォルダーの訂正の記録
trait Records {
    fn file(&self) -> PathBuf;
    fn records(&self, engine: &mut Engine) -> Vec<Value>;
}

impl Records for Home {
    fn file(&self) -> PathBuf {
        self.path().join("corrections.jsonl")
    }

    /// 保存して、記録を古い順に読む
    fn records(&self, engine: &mut Engine) -> Vec<Value> {
        engine.save_learning();
        std::fs::read_to_string(self.file())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn start(engine: &mut Engine, keys: &str, private: bool) -> Vec<Suggestion> {
    engine.set_client(true, private);
    engine.commit_text("", 0);
    keys.chars()
        .map(|key| engine.append_text(&key.to_string()).suggestions)
        .last()
        .unwrap()
}

/// 先頭と違い、読み全体を使う候補
fn other(suggestions: &[Suggestion]) -> (usize, &Suggestion) {
    suggestions
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, s)| s.corresponding_count == suggestions[0].corresponding_count)
        .unwrap()
}

/// 「紙」以外を選んで確定する
fn correct(engine: &mut Engine, private: bool) -> (String, String, usize) {
    let suggestions = start(engine, "kami", private);
    let (index, chosen) = other(&suggestions);
    engine.commit_text(&chosen.text, i32::try_from(index).unwrap());
    (suggestions[0].text.clone(), chosen.text.clone(), index + 1)
}

#[test]
fn a_candidate_other_than_the_first_is_recorded() {
    let (home, mut engine) = setup("list", ON);
    let suggestions = start(&mut engine, "kami", false);
    engine.commit_text(&suggestions[0].text, 0);
    assert!(!engine.request_save());

    let (first, committed, position) = correct(&mut engine, false);
    assert!(engine.request_save());
    let records = home.records(&mut engine);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["kind"], "list");
    assert_eq!(records[0]["reading"], "かみ");
    assert_eq!(records[0]["first"], first);
    assert_eq!(records[0]["committed"], committed);
    assert_eq!(records[0]["position"], position);
    assert_eq!(records[0]["partial"], false);

    // 後の記録は、前の記録の後ろに足す
    correct(&mut engine, false);
    assert_eq!(home.records(&mut engine).len(), 2);
}

#[test]
fn the_surrounding_text_is_recorded() {
    let (home, mut engine) = setup("context", ON);
    engine.set_context("前の段落\n白い", "を買う\n次の段落");
    correct(&mut engine, false);

    // 文節の変換は、始めたときの文章を残す
    start(&mut engine, "kyouhaamegafuru", false);
    engine.edit_clauses(Action::Start, 0);
    engine.edit_clauses(Action::Select, 1);
    engine.set_context("別の文章", "");
    let rest = engine.edit_clauses(Action::CommitFirst, 0);
    let tail: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
    engine.commit_text(&tail, 0);

    let records = home.records(&mut engine);
    assert_eq!(records.len(), 2);
    for record in &records {
        assert_eq!(record["before"], "白い");
        assert_eq!(record["after"], "を買う");
    }
}

#[test]
fn nothing_is_recorded_when_off_or_private() {
    let (home, mut engine) = setup("off", "{}");
    correct(&mut engine, false);
    assert!(home.records(&mut engine).is_empty());

    let (home, mut engine) = setup("private", ON);
    correct(&mut engine, true);
    assert!(home.records(&mut engine).is_empty());
}

#[test]
fn a_partial_commit_is_compared_with_the_head_of_the_first() {
    let (home, mut engine) = setup("partial", ON);
    for (same, count) in [(true, 0), (false, 1)] {
        let suggestions = start(&mut engine, "ryokouniikou", false);
        let first = suggestions[0].text.clone();
        let whole = suggestions[0].corresponding_count;
        let (index, head) = suggestions
            .iter()
            .enumerate()
            .find(|(_, s)| s.corresponding_count < whole && first.starts_with(&s.text) == same)
            .unwrap();
        engine.shrink_text(
            head.corresponding_count,
            &head.text,
            i32::try_from(index).unwrap(),
        );
        let records = home.records(&mut engine);
        assert_eq!(records.len(), count);
        if let Some(record) = records.first() {
            assert_eq!(record["reading"], "りょこうにいこう");
            assert_eq!(record["first"], first);
            assert_eq!(record["committed"], head.text);
            assert_eq!(record["partial"], true);
        }
    }
}

#[test]
fn clauses_committed_one_by_one_are_recorded_as_one_input() {
    let (home, mut engine) = setup("clauses", ON);
    // 選び直さなければ、文節ごとに確定しても残さない
    for (select, count) in [(0, 0), (1, 1)] {
        start(&mut engine, "kyouhaamegafuru", false);
        let begun = engine.edit_clauses(Action::Start, 0);
        assert!(begun.clauses.len() >= 2);
        let first: String = begun.clauses.iter().map(|c| c.text.as_str()).collect();
        let head = engine.edit_clauses(Action::Select, select).clauses[0]
            .text
            .clone();
        let rest = engine.edit_clauses(Action::CommitFirst, 0);
        let tail: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
        engine.commit_text(&tail, 0);

        let records = home.records(&mut engine);
        assert_eq!(records.len(), count);
        if let Some(record) = records.first() {
            assert_eq!(record["kind"], "clauses");
            assert_eq!(record["reading"], "きょうはあめがふる");
            assert_eq!(record["first"], first);
            assert_eq!(record["committed"], format!("{head}{tail}"));
        }
    }
}

#[test]
fn retyped_clauses_are_not_recorded() {
    let (home, mut engine) = setup("retyped", ON);
    start(&mut engine, "kyouhaamegafuru", false);
    engine.edit_clauses(Action::Start, 0);
    let rest = engine.edit_clauses(Action::DeleteClause, 0);
    let text: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
    engine.commit_text(&text, 0);
    assert!(home.records(&mut engine).is_empty());
}

#[test]
fn clauses_committed_before_a_change_are_recorded_alone() {
    let (home, mut engine) = setup("head", ON);
    for (at, action) in [Action::Cancel, Action::DeleteChar, Action::DeleteClause]
        .into_iter()
        .enumerate()
    {
        start(&mut engine, "kyouhaamegafuru", false);
        let begun = engine.edit_clauses(Action::Start, 0);
        // 読みのままでも、最初の表示でもない候補
        let other = begun
            .candidates
            .iter()
            .position(|c| *c != begun.clauses[0].reading && *c != begun.clauses[0].text)
            .unwrap();
        let head = engine
            .edit_clauses(Action::Select, i32::try_from(other).unwrap())
            .clauses[0]
            .text
            .clone();
        engine.edit_clauses(Action::CommitFirst, 0);
        engine.edit_clauses(action, 0);
        engine.commit_text("", 0);

        let records = home.records(&mut engine);
        assert_eq!(records.len(), at + 1, "{action:?}");
        assert_eq!(records[at]["committed"], head);
        assert_eq!(records[at]["partial"], true);
    }
}

#[test]
fn kana_committed_without_conversion_is_not_recorded_when_live_conversion_is_off() {
    let off = r#"{"learning":{"record_corrections":true},"input":{"live_conversion":false},"candidates":{"prediction":false}}"#;
    let (home, mut engine) = setup("live-off", off);
    let suggestions = start(&mut engine, "kami", false);
    assert_ne!(suggestions[0].text, "かみ");
    engine.commit_text("かみ", 0);
    assert!(home.records(&mut engine).is_empty());

    correct(&mut engine, false);
    assert_eq!(home.records(&mut engine).len(), 1);
}

#[test]
fn a_reconverted_text_is_compared_with_the_original() {
    let (home, mut engine) = setup("reconversion", ON);
    engine.reconvert(&[Segment {
        text: "神".to_string(),
        reading: "かみ".to_string(),
    }]);
    let chosen = engine.edit_clauses(Action::Select, 1).clauses[0]
        .text
        .clone();
    engine.commit_text(&chosen, 0);
    let records = home.records(&mut engine);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["kind"], "reconversion");
    assert_eq!(records[0]["first"], "神");
    assert_eq!(records[0]["committed"], chosen);
}

#[test]
fn old_records_are_dropped_and_clearing_removes_the_file() {
    let (home, mut engine) = setup("capacity", ON);
    std::fs::write(home.file(), "{\"old\":1}\n".repeat(2000)).unwrap();
    correct(&mut engine, false);
    let records = home.records(&mut engine);
    assert_eq!(records.len(), 2000);
    assert_eq!(records[1999]["kind"], "list");

    // まだ書いていない記録も消す
    correct(&mut engine, false);
    // 書いている途中で終わったときの残り
    let temporary = home.file().with_extension("jsonl.tmp");
    std::fs::write(&temporary, "{}").unwrap();
    engine.reset_learning().unwrap();
    assert!(!temporary.exists());
    assert!(home.records(&mut engine).is_empty());
    assert!(!home.file().exists());
}
