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

fn commit(engine: &mut Engine, keys: &str, text: &str) {
    let suggestions = type_keys(engine, keys);
    let index = suggestions.iter().position(|s| s.text == text);
    let index = index.unwrap_or_else(|| panic!("{text}: {:?}", texts(&suggestions)));
    engine.commit_text(text, index as i32);
}

fn continue_with(engine: &mut Engine, context: &str, keys: &str) -> Vec<Suggestion> {
    engine.set_context(context, "");
    let suggestions = type_keys(engine, keys);
    engine.clear_text();
    suggestions
}

const CASES: [(&str, &str, &str, &str); 4] = [
    ("ryokouni", "旅行に", "ikou", "行こう"),
    (
        "kanojohawatasiwousotukidato",
        "彼女は私を嘘つきだと",
        "hinannsita",
        "非難した",
    ),
    ("o", "お", "matisiteorimasu", "待ちしております"),
    ("mousi", "申し", "wakenaiga", "訳ないが"),
];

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
                assert_eq!(found[0].corresponding_count as usize, keys.len());
            } else {
                assert_eq!(texts(&found), texts(&alone), "{context:?}");
            }
        }
    }
}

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

#[test]
fn continues_the_learned_text() {
    let home = common::Home::new("left", r#"{"learning":{"enable":true,"threshold":1}}"#);
    let mut engine = home.engine();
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
    for (keys, text) in [("kanji", "幹事"), ("kouen", "公演")] {
        engine.set_context("", "");
        commit(&mut engine, keys, text);
        let found = continue_with(&mut engine, text, keys);
        assert_eq!(found[0].text, text, "{:?}", texts(&found));
    }
}

#[test]
fn still_corrects_typos() {
    let mut engine = engine();
    commit(&mut engine, "ryokouni", "旅行に");
    let found = continue_with(&mut engine, "旅行に", "kyouhaitenkidsune");
    assert!(found[0].text.ends_with("天気ですね"), "{:?}", texts(&found));
}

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
    engine.set_context("", "");
    type_keys(&mut engine, "k");
    let moved = engine.remove_text().suggestions;
    assert_eq!(texts(&moved), texts(&alone));
}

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

#[test]
fn continues_when_typing_commits_the_text() {
    let (left_keys, left, keys, expected) = CASES[0];
    let mut engine = engine();
    engine.set_context("前の文。", "");
    commit(&mut engine, left_keys, left);
    let found = type_keys(&mut engine, keys);
    assert_eq!(found[0].text, expected, "{:?}", texts(&found));
}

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

    let found = continue_with(&mut engine, &context, "konosaikennka");
    assert_eq!(found[0].text, "この債権化", "{:?}", texts(&found));
}

#[test]
fn keeps_the_spelling_of_repeated_words() {
    let mut engine = engine();
    let found = type_keys(
        &mut engine,
        "kennsinnnokekkawomitetuginokennsinnnoyoyakuwosuru",
    );
    assert_eq!(found[0].text, "検診の結果を見て次の検診の予約をする");
}
