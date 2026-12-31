//! 配布するものと同じ辞書（`scripts/Build-Dictionary.ps1`）で、文章から言葉を拾う。

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};

use document_words::{Finder, FoundWord};

/// 辞書を読むのは遅いので、全部のテストで 1 つを使う
static FINDER: LazyLock<Mutex<Finder>> = LazyLock::new(|| {
    let dictionary =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/dictionary/Dictionary");
    let finder = Finder::load(&dictionary)
        .expect("変換辞書がありません。先に scripts/Build-Dictionary.ps1 を実行してください");
    Mutex::new(finder)
});

fn find(text: &str) -> Vec<FoundWord> {
    FINDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .find(text, 10, |word| word != "用益権")
}

fn readings(text: &str) -> Vec<(String, String)> {
    find(text)
        .into_iter()
        .map(|f| (f.word, f.reading))
        .collect()
}

fn pair(word: &str, reading: &str) -> (String, String) {
    (word.into(), reading.into())
}

#[test]
fn finds_compounds_in_order_of_frequency_and_skips_what_already_converts() {
    let found = find(
        "戸主権と断行派の話。断行派は、戸主権を残した。\n断行派と用益権は、東京都の会議で使う。",
    );
    assert_eq!(
        found,
        [("断行派", "だんこうは", 3), ("戸主権", "こしゅけん", 2)].map(|(word, reading, count)| {
            FoundWord {
                word: word.into(),
                reading: reading.into(),
                count,
                uncertain: false,
            }
        })
    );
}

#[test]
fn marks_readings_that_have_rivals() {
    let found = find("中腎の発生");
    assert_eq!(found.len(), 1);
    assert!(found[0].uncertain);
}

#[test]
fn unknown_katakana_is_one_word() {
    assert_eq!(
        readings("新しいクベルネテスを使う"),
        [pair("クベルネテス", "くべるねてす")]
    );
}

#[test]
fn written_readings_win_over_guesses() {
    assert_eq!(
        readings("名物の久寿餅（くすもち）を買う"),
        [pair("久寿餅", "くすもち")]
    );
    assert_eq!(
        readings("これは Job Controller（ジョブコントローラー）です"),
        [pair("Job Controller", "じょぶこんとろーらー")]
    );
}

#[test]
fn english_words_count_every_use_and_sentences_are_not_words() {
    let found =
        find("Job Controller（ジョブコントローラー）は Job Controller と Job Controller だ");
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].count, found[0].uncertain), (3, false));
    assert_eq!(
        readings("The control plane is the Job Controller（ジョブコントローラー）"),
        []
    );
}

#[test]
fn written_readings_far_from_the_guess_need_a_check() {
    let found = find("中腎（かっこ）");
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].reading.as_str(), found[0].uncertain),
        ("かっこ", true)
    );
    assert_eq!(readings("人気（とても）がある"), []);
}

#[test]
fn unusable_or_huge_readings_are_dropped() {
    assert_eq!(readings("ヺルガノンを弾く"), []);
    let long = format!("{}（{}）", "ア".repeat(400_000), "イ".repeat(400_000));
    assert_eq!(readings(&long), []);
}

#[test]
fn explanations_in_brackets_are_not_readings() {
    assert_eq!(readings("顧客（ターゲット）に話す"), []);
    assert_eq!(readings("サーバー（パソコン）に送る"), []);
    assert_eq!(readings("会議（かい"), []);
}

#[test]
fn nouns_with_particles_and_numbers_split_words() {
    assert_eq!(readings("その両方を提供する"), []);
    assert_eq!(readings("200万個を出荷"), []);
    assert_eq!(readings(""), []);
}

#[test]
fn csv_and_markdown_marks_do_not_join_words() {
    let csv = find("戸主権,断行派,\"戸主権\"\r\n断行派,42,戸主権\r\n");
    let markdown = find("# 戸主権\n\n- **断行派**\n- [戸主権](https://example.com)\n\n| 戸主権 | 断行派 |\n|---|---|\n```\n断行派\n```\n");
    for found in [csv, markdown] {
        let words: Vec<&str> = found
            .iter()
            .map(|f| f.word.as_str())
            .filter(|word| !word.is_ascii())
            .collect();
        assert_eq!(words.len(), 2, "{found:?}");
        assert!(
            words.contains(&"戸主権") && words.contains(&"断行派"),
            "{found:?}"
        );
    }
}
