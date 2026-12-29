//! 入力中の予測候補と入力の履歴。同梱する辞書を使う。

use std::time::Instant;

use kuzukey_server::engine::Engine;
use kuzukey_server::service::MyKuzukeyService;
use shared::proto::edit_clauses_request::Action;
use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, ComposingText, ForgetCandidateRequest, SetContextRequest, Suggestion,
};
use tonic::Request;

mod common;

use common::Home;

const SENTENCE: &str = "現在のオーケストレーション設定を表示";
const SENTENCE_KEYS: &str = "genzainooーkesutoreーshonsetteiwohyouji";

fn predictions(response: &ComposingText) -> &[Suggestion] {
    &response.suggestions[..usize::try_from(response.prediction_count).unwrap()]
}

fn texts(suggestions: &[Suggestion]) -> Vec<&str> {
    suggestions.iter().map(|s| s.text.as_str()).collect()
}

/// 新しい入力を始めて `keys` を 1 字ずつ打つ
fn start(engine: &mut Engine, keys: &str, private: bool) -> ComposingText {
    engine.set_client(true, private);
    engine.commit_text("", 0);
    type_keys(engine, keys)
}

fn type_keys(engine: &mut Engine, keys: &str) -> ComposingText {
    let mut response = ComposingText::default();
    for key in keys.chars() {
        response = engine.append_text(&key.to_string());
    }
    response
}

/// 一覧の `index` 番目で入力全体を確定する
fn commit(engine: &mut Engine, response: &ComposingText, index: usize) -> String {
    let text = response.suggestions[index].text.clone();
    engine.commit_text(&text, i32::try_from(index).unwrap());
    text
}

/// 先頭の候補（入力中に表示する候補）で確定する
fn commit_live(engine: &mut Engine, response: &ComposingText) -> String {
    commit(
        engine,
        response,
        usize::try_from(response.prediction_count).unwrap(),
    )
}

fn type_and_commit(engine: &mut Engine, keys: &str, private: bool) -> String {
    let response = start(engine, keys, private);
    commit_live(engine, &response)
}

/// 「げ」の予測のうち、入力の履歴から出たもの（覚えた語の印が付く）
fn remembered(engine: &mut Engine, keys: &str) -> Vec<String> {
    predictions(&start(engine, keys, false))
        .iter()
        .filter(|s| s.learned)
        .map(|s| s.text.clone())
        .collect()
}

#[test]
fn predicts_dictionary_words_only_for_a_client_that_supports_them() {
    let home = Home::new("dictionary", "{}");
    let mut engine = home.engine();

    let response = start(&mut engine, "ge", false);
    let shown = predictions(&response);
    println!("げ: {:?}", texts(shown));
    println!("げ live: {}", response.suggestions[shown.len()].text);
    for word in ["原因", "限定", "現在", "ゲーム"] {
        assert!(texts(shown).contains(&word), "{:?}", texts(shown));
    }
    for suggestion in shown {
        assert_eq!(suggestion.subtext, "");
        assert_eq!(suggestion.corresponding_count, 2);
        assert!(suggestion.reading.starts_with('げ'), "{suggestion:?}");
        assert_ne!(suggestion.text, response.suggestions[shown.len()].text);
    }
    // 対応していない client には、今までと同じ一覧を返す
    let mut old = || {
        engine.set_client(false, false);
        engine.commit_text("", 0);
        type_keys(&mut engine, "ge")
    };
    let old = old();
    assert_eq!(old.prediction_count, 0);
    assert_eq!(
        texts(&old.suggestions),
        texts(&response.suggestions[usize::try_from(response.prediction_count).unwrap()..])
    );
    // 対応を知らせた入力が終わった後は、知らせない client に返さない
    type_and_commit(&mut engine, "ge", false);
    engine.commit_text("", 0);
    assert_eq!(type_keys(&mut engine, "ge").prediction_count, 0);
}

#[test]
fn setting_turns_predictions_off() {
    let home = Home::new("off", r#"{"candidates":{"prediction":false}}"#);
    let mut engine = home.engine();
    assert_eq!(start(&mut engine, "ge", false).prediction_count, 0);
}

#[test]
fn shows_no_predictions_while_the_cursor_is_inside() {
    let home = Home::new("cursor", "{}");
    let mut engine = home.engine();
    assert!(start(&mut engine, "genin", false).prediction_count > 0);
    assert_eq!(engine.move_cursor(-1).prediction_count, 0);
    assert!(engine.move_cursor(1).prediction_count > 0);
}

#[test]
fn predicts_a_committed_sentence_from_one_character() {
    let home = Home::new("sentence", "{}");
    let mut engine = home.engine();
    assert_eq!(type_and_commit(&mut engine, SENTENCE_KEYS, false), SENTENCE);

    let response = start(&mut engine, "ge", false);
    println!("げ (履歴あり): {:?}", texts(predictions(&response)));
    assert_eq!(response.suggestions[0].text, SENTENCE);
    assert!(response.suggestions[0].learned);
    assert_eq!(
        response.suggestions[0].reading,
        "げんざいのおーけすとれーしょんせっていをひょうじ"
    );
    assert!(response.prediction_count <= 5);
    assert_eq!(commit(&mut engine, &response, 0), SENTENCE);
    assert!(engine.request_save());
    engine.save_learning();

    let history = std::fs::read_to_string(home.path().join("history.json")).unwrap();
    assert_eq!(
        history,
        format!(r#"[["げんざいのおーけすとれーしょんせっていをひょうじ","{SENTENCE}",2]]"#)
    );
    let mut restarted = home.engine();
    assert_eq!(
        start(&mut restarted, "ge", false).suggestions[0].text,
        SENTENCE
    );

    restarted.reset_learning().unwrap();
    assert!(!home.path().join("history.json").exists());
    assert!(remembered(&mut restarted, "ge").is_empty());
}

#[test]
fn joins_partial_commits_into_one_input() {
    let home = Home::new("partial", "{}");
    let mut engine = home.engine();

    // 文節だけの確定の後に、残りを確定する
    start(&mut engine, "kyouhaiitenkidesu", false);
    engine.edit_clauses(Action::Start, 0);
    let rest = engine.edit_clauses(Action::CommitFirst, 0);
    let rest: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
    engine.commit_text(&rest, 0);
    let history = remembered(&mut engine, "kyou");
    assert!(
        history
            .iter()
            .any(|text| text.ends_with(&rest) && *text != rest),
        "{history:?} {rest}"
    );

    // 候補で先頭だけを確定した後に、残りを確定する
    let response = start(&mut engine, "natunoumi", false);
    let count = usize::try_from(response.prediction_count).unwrap();
    let (index, first) = response
        .suggestions
        .iter()
        .enumerate()
        .skip(count)
        .find(|(_, s)| !s.subtext.is_empty())
        .unwrap();
    let response = engine.shrink_text(
        first.corresponding_count,
        &first.text,
        i32::try_from(index).unwrap(),
    );
    let whole = first.text.clone() + &commit_live(&mut engine, &response);
    let history = remembered(&mut engine, "natu");
    assert!(history.contains(&whole), "{history:?} {whole}");
}

#[test]
fn does_not_remember_text_that_is_not_a_candidate() {
    let home = Home::new("unknown", "{}");
    let mut engine = home.engine();

    start(&mut engine, "genin", false);
    engine.commit_text("候補にない", 0);
    // F6〜F10 の表示での確定
    start(&mut engine, "gentei", false);
    engine.forget_left();
    engine.commit_text("", 0);
    let response = start(&mut engine, "genzai", false);
    let count = usize::try_from(response.prediction_count).unwrap();
    let response = engine.shrink_text(response.suggestions[count].corresponding_count, "", 0);
    assert_eq!(response.prediction_count, 0);
    engine.commit_text("", 0);
    // 2 字に満たない読みと、英字を含む読み
    type_and_commit(&mut engine, "ge", false);
    type_and_commit(&mut engine, "gemux", false);
    engine.request_save();
    engine.save_learning();

    assert!(!home.path().join("history.json").exists());
}

#[test]
fn does_not_remember_clauses_that_are_not_candidates() {
    let home = Home::new("literal", "{}");
    let mut engine = home.engine();

    // 文節に指定した文字列のまま、全体を確定する
    start(&mut engine, "gennin", false);
    engine.edit_clauses(Action::Start, 0);
    let shown = engine.set_clause_text("ｹﾞﾝｲﾝ");
    let text: String = shown.clauses.iter().map(|c| c.text.as_str()).collect();
    engine.commit_text(&text, 0);

    // 指定した文字列の文節だけを先に確定する
    start(&mut engine, "kyouhaiitenkidesu", false);
    engine.edit_clauses(Action::Start, 0);
    engine.set_clause_text("ｷｮｳﾊ");
    let rest = engine.edit_clauses(Action::CommitFirst, 0);
    let rest: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
    assert!(!rest.is_empty());
    engine.commit_text(&rest, 0);

    engine.request_save();
    engine.save_learning();
    assert!(!home.path().join("history.json").exists());
}

#[test]
fn remembers_an_input_used_up_by_a_partial_commit() {
    let home = Home::new("used-up", "{}");
    let mut engine = home.engine();

    // 予測を選んでそのまま打ち続けると、全体を使う ShrinkText が来る
    let response = start(&mut engine, "gennin", false);
    let count = usize::try_from(response.prediction_count).unwrap();
    let live = &response.suggestions[count];
    engine.shrink_text(
        live.corresponding_count,
        &live.text,
        i32::try_from(count).unwrap(),
    );
    engine.request_save();
    engine.save_learning();

    let history = std::fs::read_to_string(home.path().join("history.json")).unwrap();
    assert_eq!(history, r#"[["げんいん","原因",1]]"#);
}

#[test]
fn forgetting_a_listed_candidate_also_forgets_its_history() {
    let home = Home::new("forget-listed", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);

    // 全部打つと通常の候補にあるので、予測には重ねない
    let response = start(&mut engine, SENTENCE_KEYS, false);
    assert!(!texts(predictions(&response)).contains(&SENTENCE));
    let index = response
        .suggestions
        .iter()
        .position(|s| s.text == SENTENCE)
        .unwrap();
    assert!(engine
        .forget_candidate(i32::try_from(index).unwrap(), SENTENCE)
        .unwrap());

    let response = start(&mut engine, "ge", false);
    assert!(!texts(&response.suggestions).contains(&SENTENCE));
}

#[test]
fn remembers_nothing_after_a_partial_commit_in_a_private_field() {
    let home = Home::new("private-partial", "{}");
    let mut engine = home.engine();

    start(&mut engine, "kyouhaiitenkidesu", true);
    engine.edit_clauses(Action::Start, 0);
    engine.edit_clauses(Action::CommitFirst, 0);
    // 残りを確定しないまま、普通の欄の入力を始める
    start(&mut engine, "ge", false);
    engine.request_save();
    engine.save_learning();

    assert!(!home.path().join("history.json").exists());
}

#[test]
fn remembers_nothing_in_a_private_field() {
    let home = Home::new("private", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, true);

    let response = start(&mut engine, "genzainooーkesu", false);
    assert!(response.suggestions.iter().all(|s| !s.learned));
    engine.request_save();
    engine.save_learning();
    assert!(!home.path().join("history.json").exists());
}

#[test]
fn keeps_no_history_without_learning() {
    let home = Home::new("no-learning", r#"{"learning":{"enable":false}}"#);
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);

    let response = start(&mut engine, "ge", false);
    assert!(!texts(&response.suggestions).contains(&SENTENCE));
    assert!(response.prediction_count > 0);
    engine.request_save();
    engine.save_learning();
    assert!(!home.path().join("history.json").exists());
}

#[test]
fn waits_until_the_learning_threshold() {
    let home = Home::new("threshold", r#"{"learning":{"threshold":2}}"#);
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);
    assert!(!texts(&start(&mut engine, "ge", false).suggestions).contains(&SENTENCE));
    type_and_commit(&mut engine, SENTENCE_KEYS, false);
    assert_eq!(
        start(&mut engine, "ge", false).suggestions[0].text,
        SENTENCE
    );
}

#[test]
fn forgetting_a_history_item_also_forgets_the_learned_sentence() {
    let home = Home::new("forget", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);
    // 長く打つと、学習の記憶からも同じ文が予測に出る
    let long = "genzainooーkesutoreーshonsetteiwo";
    assert_eq!(
        start(&mut engine, long, false).suggestions[0].text,
        SENTENCE
    );

    start(&mut engine, "ge", false);
    assert!(!engine.forget_candidate(0, "別の文").unwrap());
    assert!(engine.forget_candidate(0, SENTENCE).unwrap());
    assert!(!engine.forget_candidate(0, SENTENCE).unwrap());

    for keys in ["ge", long] {
        let response = start(&mut engine, keys, false);
        assert!(
            !texts(predictions(&response)).contains(&SENTENCE),
            "{keys}: {:?}",
            texts(predictions(&response))
        );
    }
    // 単語ごとの学習は残る
    let response = start(&mut engine, "genzai", false);
    assert!(response
        .suggestions
        .iter()
        .any(|s| s.text == "現在" && s.learned));
}

#[test]
fn forgetting_a_single_word_also_forgets_its_learning() {
    let home = Home::new("forget-word", "{}");
    let mut engine = home.engine();
    assert_eq!(type_and_commit(&mut engine, "gennin", false), "原因");

    let response = start(&mut engine, "ge", false);
    assert_eq!(response.suggestions[0].text, "原因");
    assert!(engine.forget_candidate(0, "原因").unwrap());
    for keys in ["ge", "gennin"] {
        let response = start(&mut engine, keys, false);
        assert!(
            !response
                .suggestions
                .iter()
                .any(|s| s.text == "原因" && s.learned),
            "{keys}: {:?}",
            texts(&response.suggestions)
        );
    }
}

/// 文節の一覧（Space の後の Delete）で忘れた語は、入力の履歴からも消える。
#[test]
fn forgetting_in_a_clause_also_forgets_the_history() {
    let home = Home::new("forget-clause", "{}");
    let mut engine = home.engine();
    assert_eq!(type_and_commit(&mut engine, "gennin", false), "原因");
    assert_eq!(remembered(&mut engine, "ge"), ["原因"]);

    start(&mut engine, "gennin", false);
    let response = engine.edit_clauses(Action::Start, 1);
    let index = response
        .candidates
        .iter()
        .position(|text| text == "原因")
        .unwrap();
    let index = i32::try_from(index).unwrap();
    engine.edit_clauses(Action::Select, index);
    assert!(engine.forget_candidate(index, "原因").unwrap());
    let marks = engine.learned_marks(index, "原因");
    assert_eq!(marks.len(), response.candidates.len());
    assert!(!marks[usize::try_from(index).unwrap()]);
    assert!(engine.learned_marks(index, "別の語").is_empty());
    assert_eq!(remembered(&mut engine, "ge"), [""; 0]);
}

/// 更新前から開いているアプリは、記憶を消した候補を一覧から外せず、そのまま確定する。
#[test]
fn a_forgotten_candidate_committed_in_the_same_input_is_not_remembered() {
    let home = Home::new("forget-commit", "{}");
    let mut engine = home.engine();
    let remember = |engine: &mut Engine| {
        type_and_commit(engine, SENTENCE_KEYS, false);
        let response = start(engine, "ge", false);
        assert_eq!(response.suggestions[0].text, SENTENCE);
        assert!(engine.forget_candidate(0, SENTENCE).unwrap());
        response
    };

    // 全体の確定
    let response = remember(&mut engine);
    commit(&mut engine, &response, 0);
    assert!(!texts(&start(&mut engine, "ge", false).suggestions).contains(&SENTENCE));

    // 候補を選んだまま打ち続けたときの確定
    let response = remember(&mut engine);
    let count = response.suggestions[0].corresponding_count;
    engine.shrink_text(count, SENTENCE, 0);
    assert!(!texts(&start(&mut engine, "ge", false).suggestions).contains(&SENTENCE));

    // 文節や一覧で分けて確定したとき
    remember(&mut engine);
    start(&mut engine, SENTENCE_KEYS, false);
    let index = start(&mut engine, SENTENCE_KEYS, false)
        .suggestions
        .iter()
        .position(|s| s.text == SENTENCE)
        .unwrap();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);
    start(&mut engine, SENTENCE_KEYS, false);
    assert!(engine
        .forget_candidate(i32::try_from(index).unwrap(), SENTENCE)
        .unwrap());
    let clauses = engine.edit_clauses(Action::Start, 0).clauses;
    let mut text = String::new();
    for clause in &clauses[..clauses.len() - 1] {
        text.push_str(&clause.text);
        engine.edit_clauses(Action::CommitFirst, 0);
    }
    let last = clauses.last().unwrap().text.clone();
    engine.commit_text(&last, 0);
    assert_eq!(text + &last, SENTENCE);
    assert!(!texts(&start(&mut engine, "ge", false).suggestions).contains(&SENTENCE));

    // 全体を使う部分確定で入力は終わるので、続けて打った次の入力は覚える
    type_and_commit(&mut engine, "gennin", false);
    let response = start(&mut engine, "gennin", false);
    let index = response
        .suggestions
        .iter()
        .position(|s| s.text == "原因" && s.learned)
        .unwrap();
    let index = i32::try_from(index).unwrap();
    assert!(engine.forget_candidate(index, "原因").unwrap());
    engine.shrink_text(6, "原因", index);
    let response = type_keys(&mut engine, "gennin");
    let index = response
        .suggestions
        .iter()
        .position(|s| s.text == "原因")
        .unwrap();
    engine.commit_text("原因", i32::try_from(index).unwrap());
    assert!(remembered(&mut engine, "ge").contains(&"原因".to_string()));
}

#[test]
fn a_forgotten_clause_committed_in_the_same_input_is_not_remembered() {
    let home = Home::new("forget-commit-clause", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, "gennin", false);
    start(&mut engine, "gennin", false);
    let clauses = engine.edit_clauses(Action::Start, 1);
    let index = clauses.candidates.iter().position(|t| t == "原因").unwrap();
    let index = i32::try_from(index).unwrap();
    engine.edit_clauses(Action::Select, index);
    assert!(engine.forget_candidate(index, "原因").unwrap());
    engine.commit_text("原因", index);
    assert_eq!(remembered(&mut engine, "ge"), [""; 0]);
}

/// 消した文を文節に分けて確定しても、中の語を覚え直さない。
#[test]
fn the_words_of_a_forgotten_sentence_are_not_remembered_by_clauses() {
    for whole in [true, false] {
        let home = Home::new(&format!("forget-commit-words-{whole}"), "{}");
        let mut engine = home.engine();
        type_and_commit(&mut engine, SENTENCE_KEYS, false);
        let response = start(&mut engine, SENTENCE_KEYS, false);
        let index = response
            .suggestions
            .iter()
            .position(|s| s.text == SENTENCE && s.learned)
            .unwrap();
        assert!(engine
            .forget_candidate(i32::try_from(index).unwrap(), SENTENCE)
            .unwrap());
        let clauses = engine.edit_clauses(Action::Start, 0).clauses;
        assert!(clauses.len() > 1);
        if whole {
            engine.commit_text(SENTENCE, 0);
        } else {
            for _ in 1..clauses.len() {
                engine.edit_clauses(Action::CommitFirst, 0);
            }
            engine.commit_text(&clauses.last().unwrap().text, 0);
        }
        let response = start(&mut engine, SENTENCE_KEYS, false);
        assert!(
            !response
                .suggestions
                .iter()
                .any(|s| s.text == SENTENCE && s.learned),
            "{whole}"
        );
    }
}

/// 全角で打った数字を含む履歴を忘れると、半角で覚えた学習も消える。
#[test]
fn forgetting_a_history_item_with_wide_digits_forgets_the_learning() {
    let home = Home::new("forget-digits", "{}");
    let mut engine = home.engine();
    let word = type_and_commit(&mut engine, "３gatu", false);
    assert!(word.starts_with('３'), "{word}");
    let response = start(&mut engine, "３ga", false);
    let index = predictions(&response)
        .iter()
        .position(|s| s.text == word)
        .unwrap();
    assert!(engine
        .forget_candidate(i32::try_from(index).unwrap(), &word)
        .unwrap());
    for keys in ["３ga", "３gatu"] {
        let response = start(&mut engine, keys, false);
        assert!(
            !response
                .suggestions
                .iter()
                .any(|s| s.learned && [word.clone(), word.replace('３', "3")].contains(&s.text)),
            "{keys}: {:?}",
            texts(&response.suggestions)
        );
    }
}

/// `text` の行を忘れて、変換し直しても出ないものだけが一覧から外れることを確かめる。返すのは外れたか。
fn forget_and_remove(engine: &mut Engine, keys: &str, text: &str) -> bool {
    let response = start(engine, keys, false);
    let shown = texts(&response.suggestions);
    let index = shown.iter().position(|shown| *shown == text).unwrap();
    let predicted = index < usize::try_from(response.prediction_count).unwrap();
    let at = i32::try_from(index).unwrap();
    assert!(engine.forget_candidate(at, text).unwrap());
    let rest = engine.remove_forgotten(at, text);
    if let Some((marks, removed)) = &rest {
        assert_eq!(*removed, 1);
        assert_eq!(marks.len(), shown.len() - 1);
        // 一覧の位置は、外した後のものと合う
        for (at, text) in shown.iter().filter(|shown| **shown != text).enumerate() {
            let at = i32::try_from(at).unwrap();
            assert_eq!(engine.learned_marks(at, text), *marks, "{at}");
        }
    } else {
        assert_eq!(engine.learned_marks(at, text).len(), shown.len());
    }
    let again = start(engine, keys, false);
    let again = if predicted {
        texts(predictions(&again))
    } else {
        texts(&again.suggestions)
    };
    assert_eq!(rest.is_none(), again.contains(&text), "{keys}: {again:?}");
    rest.is_some()
}

#[test]
fn removes_a_forgotten_candidate_that_only_the_memory_offered() {
    let home = Home::new("remove-memory", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, SENTENCE_KEYS, false);
    assert!(forget_and_remove(&mut engine, "ge", SENTENCE));
}

#[test]
fn keeps_a_forgotten_candidate_of_the_dictionary() {
    let home = Home::new("keep-dictionary", "{}");
    let mut engine = home.engine();
    assert_eq!(type_and_commit(&mut engine, "gennin", false), "原因");
    assert!(!forget_and_remove(&mut engine, "gennin", "原因"));
}

/// 記憶だけの先頭を外すと、それを直した校正の候補も外れ、残った先頭のまま文節に分けられる。
#[test]
fn removes_the_correction_of_a_forgotten_first_candidate() {
    let home = Home::new("remove-first", "{}");
    let mut engine = home.engine();
    let keys = "eigawomirete";
    start(&mut engine, keys, false);
    let shown = engine.edit_clauses(Action::Start, 1);
    let index = shown
        .candidates
        .iter()
        .position(|t| t.starts_with("栄花"))
        .unwrap();
    engine.edit_clauses(Action::Select, i32::try_from(index).unwrap());
    engine.commit_text("栄花を見れて", -1);

    let response = start(&mut engine, keys, false);
    let at = usize::try_from(response.prediction_count).unwrap();
    let shown = texts(&response.suggestions);
    assert_eq!(shown[at..at + 2], ["栄花を見れて", "栄花を見られて"]);
    let first = i32::try_from(at).unwrap();
    assert!(engine.forget_candidate(first, "栄花を見れて").unwrap());
    let (marks, removed) = engine.remove_forgotten(first, "栄花を見れて").unwrap();
    assert_eq!((marks.len(), removed), (shown.len() - 2, 2));
    let clauses = engine.edit_clauses(Action::Start, 1).clauses;
    let text: String = clauses.iter().map(|clause| clause.text.as_str()).collect();
    assert_eq!(text, shown[at + 2]);
}

/// 文節の一覧でも、辞書から出る語は残り、記憶だけから出ていた語は外れる。
#[test]
fn removes_a_forgotten_choice_of_a_clause() {
    let home = Home::new("remove-choice", "{}");
    let mut engine = home.engine();
    type_and_commit(&mut engine, "gennin", false);
    start(&mut engine, "gennin", false);
    let shown = engine.edit_clauses(Action::Start, 1);
    let index = shown.candidates.iter().position(|t| t == "原因").unwrap();
    let index = i32::try_from(index).unwrap();
    assert!(engine.forget_candidate(index, "原因").unwrap());
    assert!(engine.remove_forgotten(index, "原因").is_none());
    // 並べ直しても出ない語（F6〜F10 で指定した文字列と同じ置き方で足す）
    let literal = engine.set_clause_text("ｹﾞﾝｲﾝﾃｽﾄ");
    let count = literal.candidates.len();
    let (marks, _) = engine
        .remove_forgotten(literal.selection, "ｹﾞﾝｲﾝﾃｽﾄ")
        .unwrap();
    assert_eq!(marks.len(), count - 1);
    let after = engine.edit_clauses(Action::Focus, 0);
    assert_eq!(after.candidates.len(), count - 1);
    assert!(!after.candidates.contains(&"ｹﾞﾝｲﾝﾃｽﾄ".to_string()));
    assert!(usize::try_from(after.selection).unwrap() < count - 1);
}

/// 一覧を外せない古い client と ui には、外さずに返す。
#[tokio::test]
async fn the_service_removes_only_when_asked() {
    for remove in [false, true] {
        let home = Home::new(&format!("service-remove-{remove}"), "{}");
        let mut engine = home.engine();
        type_and_commit(&mut engine, SENTENCE_KEYS, false);
        let shown = start(&mut engine, "ge", false).suggestions;
        let service = MyKuzukeyService::new(engine);
        let response = service
            .forget_candidate(Request::new(ForgetCandidateRequest {
                index: 0,
                text: SENTENCE.to_string(),
                remove,
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(response.forgotten);
        assert_eq!(response.removed, i32::from(remove));
        assert_eq!(response.learned.len(), shown.len() - usize::from(remove));
    }
}

/// 履歴の 1 件を忘れても、読みの違う同じ表記の学習は残る。
#[test]
fn forgetting_a_history_item_keeps_other_readings() {
    let home = Home::new("forget-reading", "{}");
    let mut engine = home.engine();
    for keys in ["ninnki", "hitoke"] {
        let response = start(&mut engine, keys, false);
        let index = response
            .suggestions
            .iter()
            .position(|s| s.text == "人気")
            .unwrap();
        commit(&mut engine, &response, index);
    }
    engine.save_learning();
    let response = start(&mut engine, "ni", false);
    let index = predictions(&response)
        .iter()
        .position(|s| s.text == "人気")
        .unwrap();
    assert!(engine
        .forget_candidate(i32::try_from(index).unwrap(), "人気")
        .unwrap());
    // 同じ行をもう一度消しても、読みの違う履歴は残る
    assert!(!engine
        .forget_candidate(i32::try_from(index).unwrap(), "人気")
        .unwrap());
    assert_eq!(remembered(&mut engine, "hi"), ["人気"]);
    for (keys, kept) in [("ninnki", false), ("hitoke", true)] {
        let response = start(&mut engine, keys, false);
        let learned = response
            .suggestions
            .iter()
            .any(|s| s.text == "人気" && s.learned);
        assert_eq!(learned, kept, "{keys}");
    }
}

#[tokio::test]
async fn service_passes_the_client_flags() {
    let engine = Engine::new(common::paths("", None)).unwrap();
    let service = MyKuzukeyService::new(engine);
    service
        .set_context(Request::new(SetContextRequest {
            predictions: true,
            ..SetContextRequest::default()
        }))
        .await
        .unwrap();
    let response = service
        .append_text(Request::new(AppendTextRequest {
            text_to_append: "ge".to_string(),
        }))
        .await
        .unwrap()
        .into_inner()
        .composing_text
        .unwrap();
    assert!(response.prediction_count > 0);
}

/// 予測にかかる時間を表示する。`cargo test --release --test predictions -- --ignored --nocapture`
#[test]
#[ignore = "時間の計測"]
fn measures_latency() {
    let home = Home::new("latency", "{}");
    let mut engine = home.engine();

    let mut first = Vec::new();
    for reading in 'ぁ'..='ゖ' {
        let started = Instant::now();
        engine.warm_prediction(reading.encode_utf8(&mut [0; 4]));
        first.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    first.sort_by(f64::total_cmp);
    let total: f64 = first.iter().sum();
    println!(
        "1 字の読みの初回: 合計 {total:.1}ms 中央 {:.2}ms 最大 {:.2}ms",
        first[first.len() / 2],
        first[first.len() - 1]
    );
    let mut cached = Vec::new();
    for reading in 'ぁ'..='ゖ' {
        let started = Instant::now();
        engine.warm_prediction(reading.encode_utf8(&mut [0; 4]));
        cached.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    cached.sort_by(f64::total_cmp);
    println!(
        "覚えた 1 字の読み: 中央 {:.3}ms 最大 {:.3}ms",
        cached[cached.len() / 2],
        cached[cached.len() - 1]
    );

    let mut longer = Vec::new();
    for reading in [
        "げん",
        "こう",
        "しょ",
        "かい",
        "せい",
        "きょ",
        "しん",
        "じ",
        "か",
        "し",
        "げんざ",
        "こうし",
        "せってい",
        "おーけすと",
    ] {
        let started = Instant::now();
        engine.warm_prediction(reading);
        longer.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    println!("2 字以上などの初回（ms）: {longer:.2?}");

    let inputs = [
        "genzainooーkesutoreーshonsettei",
        "kyouhaiitenkidesune",
        "watashinonamaehanakanodesu",
    ];
    // 同じ打鍵を、予測なし・あり（初回）・あり（2 回目）で比べる
    for (label, supported) in [
        ("なし", false),
        ("なし", false),
        ("あり", true),
        ("あり", true),
    ] {
        let mut times = Vec::new();
        for keys in inputs {
            engine.set_client(supported, false);
            engine.commit_text("", 0);
            for key in keys.chars() {
                let started = Instant::now();
                engine.append_text(&key.to_string());
                times.push(started.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "打鍵 {label}: 平均 {:.2}ms 中央 {:.2}ms 最大 {:.2}ms（{} 打鍵）",
            times.iter().sum::<f64>() / times.len() as f64,
            times[times.len() / 2],
            times[times.len() - 1],
            times.len()
        );
    }
}
