//! 単語どうしの相性の表（ADR-036・ADR-037・ADR-039）。

use std::fs;

use kana_kanji_converter::dictionary_management::affinity::{
    Affinity, LeftWords, Role, ScoreTable, Weights, key, tables_from_bytes, tables_to_bytes,
};

const WEIGHTS: Weights = Weights {
    content: 1.0,
    content_cap: 5.0,
    neighbor: 0.5,
    far: 0.5,
    far_cap: 2.5,
};

/// 単語が並んだ後の、左の内容語
fn after(roles: &[Role]) -> LeftWords {
    roles
        .iter()
        .copied()
        .fold(LeftWords::EMPTY, LeftWords::followed_by)
}

fn is_near(left: f32, right: f32) -> bool {
    (left - right).abs() < 0.04
}

#[test]
fn scores_are_given_only_to_recorded_pairs() {
    let pairs: Vec<(u32, u32, f32)> = (1..=200)
        .map(|left| (left, left + 1000, 2.0))
        .chain([(key("傘"), key("無くなっ"), 3.0), (5, 6, 9.0)])
        .collect();
    let neighbors = [(1, 2, 3.0), (2, 1, -3.0)];
    let path = std::env::temp_dir().join(format!("kuzukey-affinity-{}", std::process::id()));
    let far = [(1, 9, -2.0), (2, 9, -1.0), (3, 9, -5.0)];
    let bytes = tables_to_bytes(&[
        ScoreTable::build(&pairs),
        ScoreTable::build(&neighbors),
        ScoreTable::build(&far),
    ]);
    fs::write(&path, &bytes).expect("write");
    let affinity = Affinity::load(&path, WEIGHTS).expect("load");

    // 送り仮名の違う形も同じ語として引ける
    assert!(is_near(
        affinity.bonus(
            &after(&[Role::Content(key("傘"))]),
            Role::Content(key("無い"))
        ),
        3.0
    ));
    // ハッシュがぶつかって隣の枠に入った組も見つかる
    for left in 1..=200 {
        assert!(is_near(
            affinity.bonus(&after(&[Role::Content(left)]), Role::Content(left + 1000)),
            2.0
        ));
    }
    // 上限
    assert_eq!(
        affinity.bonus(&after(&[Role::Content(5)]), Role::Content(6)),
        5.0
    );
    // 表に無い組・左の語が無いとき・内容語でないとき
    assert_eq!(
        affinity.bonus(
            &after(&[Role::Content(key("神"))]),
            Role::Content(key("心"))
        ),
        0.0
    );
    assert_eq!(
        affinity.bonus(&LeftWords::EMPTY, Role::Content(key("無い"))),
        0.0
    );
    assert_eq!(
        affinity.bonus(&after(&[Role::Content(1)]), Role::Function(1001)),
        0.0
    );

    // 隣り合う組は減点にもなる。内容語どうし・助詞どうしの組は見ない
    assert!(is_near(
        affinity.neighbor(Role::Content(1), Role::Function(2)),
        1.5
    ));
    assert!(is_near(
        affinity.neighbor(Role::Function(2), Role::Content(1)),
        -1.5
    ));
    assert_eq!(affinity.neighbor(Role::Content(1), Role::Content(2)), 0.0);
    assert_eq!(affinity.neighbor(Role::Function(1), Role::Function(2)), 0.0);
    assert_eq!(affinity.neighbor(Role::Content(1), Role::Break), 0.0);

    // 形式の違うもの、途中で切れたもの、表の数が違うもの、空きの無いものは読まない
    let full = [&bytes[..8], &[1, 0, 0, 0], &[1; 4]].concat();
    // 余ったバイトがあるものと、長さが残りより大きいものも読まない
    let extra = [&bytes[..], &[0]].concat();
    let too_long = [&bytes[..8], &[0xff; 4]].concat();
    for broken in [&bytes[1..], &bytes[..bytes.len() - 1], &extra, &too_long] {
        fs::write(&path, broken).expect("write");
        assert!(Affinity::load(&path, WEIGHTS).is_none());
    }
    fs::remove_file(&path).expect("remove");
    assert!(tables_from_bytes::<1>(&bytes).is_none());
    assert!(tables_from_bytes::<4>(&bytes).is_none());
    assert!(tables_from_bytes::<1>(&full).is_none());
    assert_eq!(
        Affinity::default().bonus(&after(&[Role::Content(1)]), Role::Content(1001)),
        0.0
    );
}
