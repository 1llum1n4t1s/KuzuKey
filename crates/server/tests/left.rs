//! 確定した文の続きの変換（ADR-038）。

use kuzukey_server::engine::Engine;
use shared::proto::Suggestion;

mod common;

fn engine() -> Engine {
    Engine::new(common::paths("", None)).unwrap()
}

fn type_keys(engine: &mut Engine, keys: &str) -> Vec<Suggestion> {
    keys.chars()
        .map(|key| engine.append_text(&key.to_string()).suggestions)
        .last()
        .unwrap()
}

fn texts(suggestions: &[Suggestion]) -> Vec<&str> {
    suggestions.iter().map(|s| s.text.as_str()).collect()
}

/// 候補から選んで確定する。
fn commit(engine: &mut Engine, keys: &str, text: &str) {
    let suggestions = type_keys(engine, keys);
    let index = suggestions.iter().position(|s| s.text == text);
    let index = index.unwrap_or_else(|| panic!("{text}: {:?}", texts(&suggestions)));
    engine.commit_text(text, index as i32);
}

/// 左の文章が `context` のアプリで入力を始めて、変換した候補を返す。
fn continue_with(engine: &mut Engine, context: &str, keys: &str) -> Vec<Suggestion> {
    engine.set_context(context, "");
    let suggestions = type_keys(engine, keys);
    engine.clear_text();
    suggestions
}

const CASES: [(&str, &str, &str, &str); 4] = [
    // 助詞の後の語
    ("ryokouni", "旅行に", "ikou", "行こう"),
    (
        "kanojohawatasiwousotukidato",
        "彼女は私を嘘つきだと",
        "hinannsita",
        "非難した",
    ),
    // 左からまたがる語（「お待ち」「訳」の前の「申し訳」）
    ("o", "お", "matisiteorimasu", "待ちしております"),
    ("mousi", "申し", "wakenaiga", "訳ないが"),
];

/// 左の単語とつながる語が先頭になる。アプリの文章と合わなければ、文頭から打ったときと同じ。
#[test]
fn continues_the_committed_text() {
    let mut fresh = engine();
    for (left_keys, left, keys, expected) in CASES {
        let alone = continue_with(&mut fresh, "", keys);
        assert_ne!(alone[0].text, expected, "{left}");
        for (context, continued) in [
            (left.to_string(), true),
            (format!("別の文。{left}"), true),
            (format!("{left}\r"), false),
            ("別の場所の文".to_string(), false),
            (String::new(), false),
        ] {
            fresh.set_context("", "");
            commit(&mut fresh, left_keys, left);
            let found = continue_with(&mut fresh, &context, keys);
            if continued {
                assert_eq!(found[0].text, expected, "{context}: {:?}", texts(&found));
                // 読み全体を確定する候補として返す
                assert_eq!(found[0].corresponding_count as usize, keys.len());
            } else {
                assert_eq!(texts(&found), texts(&alone), "{context:?}");
            }
        }
    }
}

/// client は入力を始めるたびに、左の文章を送ってから空の確定を送る。左の単語は残る。
#[test]
fn keeps_the_left_across_an_empty_commit() {
    let mut engine = engine();
    for (left_keys, left, keys, expected) in CASES {
        engine.set_context("", "");
        commit(&mut engine, left_keys, left);
        engine.set_context(left, "");
        engine.commit_text("", 0);
        let found = type_keys(&mut engine, keys);
        assert_eq!(found[0].text, expected, "{:?}", texts(&found));
        engine.clear_text();
    }
}

/// 確定した文をまとめて 1 語で覚えていても、辞書の単語の並びとして続ける。
#[test]
fn continues_the_learned_text() {
    let directory = std::env::temp_dir().join(format!("kuzukey-left-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"learning":{"enable":true,"threshold":1}}"#).unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();
    engine.load_config();
    let cases = [("kini", "気に", "itta", "入った")];
    for (left_keys, left, keys, expected) in cases.into_iter().chain(CASES) {
        for count in 1..=3 {
            engine.set_context("", "");
            commit(&mut engine, left_keys, left);
            let found = continue_with(&mut engine, left, keys);
            assert_eq!(found[0].text, expected, "{count}: {:?}", texts(&found));
        }
    }
    // 確定してすぐ打ち直しても、確定した語の続きではなく、覚えた候補が先頭に出る
    for (keys, text) in [("kanji", "幹事"), ("kouen", "公演")] {
        engine.set_context("", "");
        commit(&mut engine, keys, text);
        let found = continue_with(&mut engine, text, keys);
        assert_eq!(found[0].text, text, "{:?}", texts(&found));
    }
    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// 打ち間違いの補正は、左の文があっても消えない。
#[test]
fn still_corrects_typos() {
    let mut engine = engine();
    commit(&mut engine, "ryokouni", "旅行に");
    let found = continue_with(&mut engine, "旅行に", "kyouhaitenkidsune");
    assert!(found[0].text.ends_with("天気ですね"), "{:?}", texts(&found));
}

/// 候補に無い文字列を確定した後は、その前の単語の続きにしない。
#[test]
fn forgets_the_left_after_an_unknown_text() {
    let (left_keys, left, keys, expected) = CASES[0];
    let mut engine = engine();
    commit(&mut engine, left_keys, left);
    type_keys(&mut engine, "toukyou");
    engine.forget_left();
    engine.commit_text("", 0);
    assert_ne!(type_keys(&mut engine, keys)[0].text, expected);
}

/// 打ち直しても、別の左の文の計算を使い回さない。
#[test]
fn does_not_reuse_work_for_another_left() {
    let (left_keys, left, keys, _) = CASES[0];
    let mut fresh = engine();
    let alone = continue_with(&mut fresh, "", keys);
    commit(&mut fresh, left_keys, left);
    let continued = continue_with(&mut fresh, left, keys);

    let mut engine = engine();
    commit(&mut engine, left_keys, left);
    engine.set_context(left, "");
    type_keys(&mut engine, &format!("{keys}ka"));
    let after_edit = engine.remove_text().suggestions;
    assert_eq!(texts(&after_edit)[0], texts(&continued)[0]);
    // 同じ入力のまま左の文だけが変わる
    engine.set_context("", "");
    type_keys(&mut engine, "k");
    let moved = engine.remove_text().suggestions;
    assert_eq!(texts(&moved), texts(&alone));
}

/// 先頭だけを確定した後の残りも、確定した部分の続きとして変換する。
#[test]
fn continues_after_a_partial_commit() {
    let (left_keys, left, keys, expected) = CASES[0];
    let mut engine = engine();
    let suggestions = type_keys(&mut engine, &format!("{left_keys}{keys}"));
    let index = suggestions.iter().position(|s| s.text == left);
    let index = index.unwrap_or_else(|| panic!("{:?}", texts(&suggestions)));
    let offset = suggestions[index].corresponding_count;
    let rest = engine.shrink_text(offset, left, index as i32).suggestions;
    assert_eq!(rest[0].text, expected, "{:?}", texts(&rest));
}

/// 変換中に続きを打つと、client は文章を送ってから確定し、そのまま次の入力を始める。
#[test]
fn continues_when_typing_commits_the_text() {
    let (left_keys, left, keys, expected) = CASES[0];
    let mut engine = engine();
    engine.set_context("前の文。", "");
    commit(&mut engine, left_keys, left);
    let found = type_keys(&mut engine, keys);
    assert_eq!(found[0].text, expected, "{:?}", texts(&found));
}

/// 同音の名詞は、離れた前の語に合うほうを選ぶ。前の語を先に確定していても同じ。
#[test]
fn chooses_homophones_by_distant_words() {
    let before = [
        ("saimushanoshinnyougakaizenshi", "債務者の信用が改善し"),
        ("kaishuumikomigatakamattatame", "回収見込みが高まったため"),
    ];
    let (keys, expected) = ("saikenkatigajoushoushita", "債権価値が上昇した");

    let mut engine = engine();
    let whole: String = before.iter().map(|(keys, _)| *keys).collect();
    let found = type_keys(&mut engine, &(whole + keys));
    assert!(found[0].text.ends_with(expected), "{:?}", texts(&found));
    engine.clear_text();

    let alone = continue_with(&mut engine, "", keys);
    assert_ne!(alone[0].text, expected);
    let mut context = String::new();
    for (keys, text) in before {
        engine.set_context(&context, "");
        commit(&mut engine, keys, text);
        context.push_str(text);
    }
    let found = continue_with(&mut engine, &context, keys);
    assert_eq!(found[0].text, expected, "{:?}", texts(&found));

    // いちばん合う「債権」は下がらないので、ほかの区切り（この際喧嘩）に負けない
    let found = continue_with(&mut engine, &context, "konosaikennka");
    assert_eq!(found[0].text, "この債権化", "{:?}", texts(&found));
}

/// 同じ語を繰り返す文では、2 回目も同じ表記になる。
#[test]
fn keeps_the_spelling_of_repeated_words() {
    let mut engine = engine();
    let found = type_keys(
        &mut engine,
        "kennsinnnokekkawomitetuginokennsinnnoyoyakuwosuru",
    );
    assert_eq!(found[0].text, "検診の結果を見て次の検診の予約をする");
}
