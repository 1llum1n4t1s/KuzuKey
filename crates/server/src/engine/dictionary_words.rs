//! 辞書が 1 語としている読みを、Zenzai が 2 語以上に分けた表記を先頭にしない（ADR-048）。
//! 「みしてい」は「未指定」で「見四手井」にせず、文の中の「ふたいほ」も「不逮捕」にする。
//! 辞書の点数で大きく劣る区切り方のうち、人名などや、助詞まで 1 語にしたものも、辞書の区切りに戻す（ADR-065）。
//! 「ばんの」は「版の」で「番野」に、「ですくとっぷ」は「デスクトップ」で「でスクトップ」にしない。

use kana_kanji_converter::converter_api::candidate::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

use super::*;

/// これより短い読みは、助詞などの分け方を Zenzai に任せる。
const MIN_READING: usize = 3;

/// 語の点数の和が、辞書の区切りよりこれだけ低い区切りは、Zenzai が選んでも使わない（ADR-065）。
const UNLIKELY_SPLIT: f32 = 5.0;

/// 左に文章があるとき、入力の先頭を助詞に切った区切りが、辞書の区切りよりこれだけ低ければ使わない（ADR-067）。
const UNLIKELY_PARTICLE: f32 = 4.0;

impl Engine {
    /// 先頭の候補のうち、辞書だけの変換（`dictionary`。`reading` の先頭からの読み）が 1 語にしている
    /// 部分を、その語に置き換えた候補を先頭にする。元の候補は次に残す。
    pub(super) fn keep_dictionary_words(
        &mut self,
        reading: &str,
        dictionary: &Candidate,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !self.uses_zenzai() {
            return;
        }
        let starts_text = self.left_text().is_empty();
        let Some((_, wire, top)) = self.last_candidates.first() else {
            return;
        };
        let wire = *wire;
        if !reads_as(top, reading) {
            return;
        }
        let converter = &mut self.converter;
        let is_word = |element: &DicdataElement| {
            !element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
                || element
                    .metadata
                    .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
                || converter
                    .standard_words(&element.ruby)
                    .iter()
                    .any(|word| word.word == element.word)
        };
        let Some(spliced) = splice(top, dictionary, starts_text, is_word) else {
            return;
        };
        let Some(spliced) = self.usable(vec![spliced]).pop() else {
            return;
        };
        let text = construct_candidate_string(&spliced, &characters(reading));
        if let Some(index) = suggestions.iter().position(|s| s.text == text) {
            if let Some(front) = suggestions.get_mut(..=index) {
                front.rotate_right(1);
            }
            if let Some(front) = self.last_candidates.get_mut(..=index) {
                front.rotate_right(1);
            }
        } else {
            suggestions.insert(
                0,
                proto::Suggestion {
                    text: text.clone(),
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: learned(&spliced),
                    reading: reading.to_string(),
                    note: String::new(),
                },
            );
            self.last_candidates.insert(0, (text, wire, spliced));
        }
        self.reordered = true;
    }
}

/// 読みの切れ目がそろう区間ごとに比べ、`dictionary` が漢字を含む 1 語（`is_word`）で `top` が 2 語以上の
/// 区間と、`top` の区切りが不自然な（`is_unlikely`・`is_stray_particle`）区間を、`dictionary` の語に置き換える。
/// `dictionary` が `top` の途中までなら、後ろは `top` のまま。置き換える区間が無ければ None。
/// `starts_text` は、左に文章が無いか。
fn splice(
    top: &Candidate,
    dictionary: &Candidate,
    starts_text: bool,
    mut is_word: impl FnMut(&DicdataElement) -> bool,
) -> Option<Candidate> {
    let length = |element: &DicdataElement| element.ruby.chars().count();
    let (mut ours, mut theirs) = (top.data.as_slice(), dictionary.data.as_slice());
    let mut data = Vec::new();
    let mut replaced = false;
    let mut replaced_end = false;
    'spans: while let (Some(our), Some(their)) = (ours.first(), theirs.first()) {
        let (mut mine, mut its) = (1, 1);
        let (mut a, mut b) = (length(our), length(their));
        while a != b {
            if a < b {
                let Some(next) = ours.get(mine) else {
                    break 'spans;
                };
                a += length(next);
                mine += 1;
            } else {
                let Some(next) = theirs.get(its) else {
                    break 'spans;
                };
                b += length(next);
                its += 1;
            }
        }
        let (span, rest) = ours.split_at(mine);
        let words = theirs.get(..its)?;
        let whole_word = its == 1
            && mine >= 2
            && a >= MIN_READING
            && their.word.chars().any(is_kanji)
            && !(is_case_particle(our) && score(span) > score(words));
        let stray = data.is_empty() && is_stray_particle(span, words, starts_text);
        replaced_end = (whole_word || stray || is_unlikely(span, words, rest.first()))
            && spelling(span) != spelling(words)
            && (stray || words.iter().all(&mut is_word));
        if replaced_end {
            data.extend_from_slice(words);
            replaced = true;
        } else {
            data.extend_from_slice(span);
        }
        ours = rest;
        theirs = theirs.get(its..)?;
    }
    replaced_end &= ours.is_empty();
    data.extend_from_slice(ours);
    if !replaced {
        return None;
    }
    let mut spliced = top.clone();
    spliced.text = data.iter().map(|element| element.word.as_str()).collect();
    spliced.data = data;
    if replaced_end {
        spliced.last_mid = dictionary.last_mid;
    }
    Some(spliced)
}

fn spelling(words: &[DicdataElement]) -> String {
    words.iter().map(|e| e.word.as_str()).collect()
}

fn score(words: &[DicdataElement]) -> f32 {
    words.iter().map(DicdataElement::value).sum()
}

/// 学習した語か、ユーザー辞書の語か。
fn is_chosen(element: &DicdataElement) -> bool {
    element
        .metadata
        .contains(DicdataElementMetadata::IS_LEARNED)
        || element
            .metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
}

/// 入力の先頭の `span` が、辞書では普通の語の始まりになる読みを、助詞に切っているか
/// （「文字削除」の「も自作所」）。左に文章があるときは助詞の続きもありうるので、点数も大きく劣る
/// ときだけにする。
fn is_stray_particle(span: &[DicdataElement], words: &[DicdataElement], starts_text: bool) -> bool {
    let (Some(particle), Some(word)) = (span.first(), words.first()) else {
        return false;
    };
    is_case_particle(particle)
        && matches!(particle.word.as_str(), "も" | "は" | "が" | "を")
        && word.word.chars().any(is_kanji)
        && word.ruby != particle.ruby
        && !span.iter().any(is_chosen)
        && (starts_text || score(words) - score(span) > UNLIKELY_PARTICLE)
}

/// `span` の区切りが、同じ読みの辞書の区切り `words` より点数で大きく劣り、次のどれかに当たるか。
/// `next` は `span` のすぐ後の語。
/// - 辞書が普通の語にしている所を、人名などにしている（「総点検して」の「総点検志手」）
/// - 名詞と助詞を、助詞まで含む 1 語にしている（「以外が」の「イガイガ」）
/// - 片仮名の 1 語を分けている（「デスクトップ」の「でスクトップ」）
/// - 片仮名 1 字の語を切り出している（「アーカイブ済み」の「アーカイブズ」と「ミ」）
fn is_unlikely(
    span: &[DicdataElement],
    words: &[DicdataElement],
    next: Option<&DicdataElement>,
) -> bool {
    if (span.len() == 1 && words.len() == 1)
        || span.iter().any(is_chosen)
        || words
            .iter()
            .any(|w| w.word.contains(|c: char| c.is_ascii_alphabetic()))
        || score(words) - score(span) <= UNLIKELY_SPLIT
    {
        return false;
    }
    let katakana = match words {
        [word] => is_katakana(&word.word),
        _ => false,
    };
    if katakana {
        return words.iter().all(|w| w.ruby.chars().count() >= MIN_READING);
    }
    let is_fragment = |e: &DicdataElement| e.word.chars().count() == 1 && is_katakana(&e.word);
    if span.iter().any(is_fragment) && !words.iter().any(is_fragment) {
        return true;
    }
    let has_name = span.iter().any(is_name);
    if has_name && next.is_some_and(|next| next.lcid == NAME_SUFFIX) {
        return false;
    }
    let named = has_name && !words.iter().any(is_name);
    let swallowed = match (span, words) {
        ([word], [_, .., last]) => is_case_particle(last) && !word.word.ends_with(&last.word),
        _ => false,
    };
    named || swallowed
}

/// 固有名詞のうち、人名・地名・組織名などの品詞 ID か。
fn is_name(element: &DicdataElement) -> bool {
    (1288..=1293).contains(&element.lcid)
}

/// 「さん」など、人名に付く接尾の品詞 ID。
const NAME_SUFFIX: i64 = 1302;

/// 名詞に付く助詞（「が」「の」「は」など）か。
fn is_case_particle(element: &DicdataElement) -> bool {
    (147..=380).contains(&element.lcid)
        && matches!(
            element.word.as_str(),
            "が" | "を" | "に" | "で" | "の" | "は" | "も" | "と" | "へ" | "から" | "まで"
        )
}

fn is_katakana(word: &str) -> bool {
    word.chars().all(|c| matches!(c, 'ァ'..='ヶ' | 'ー'))
}

pub(super) fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::input_management::ComposingCount;

    use super::*;

    /// (表記, 読み) の並びの候補。
    fn candidate(last_mid: i64, words: &[(&str, &str)]) -> Candidate {
        let data = words
            .iter()
            .map(|(word, ruby)| {
                DicdataElement::new(
                    word.to_string(),
                    ruby.to_string(),
                    0,
                    0,
                    0,
                    0.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                )
            })
            .collect();
        Candidate::new(
            "",
            0.0,
            ComposingCount::InputCount(0),
            last_mid,
            data,
            false,
            false,
        )
    }

    fn spliced(top: &[(&str, &str)], dictionary: &[(&str, &str)]) -> Option<(String, i64)> {
        splice(&candidate(1, top), &candidate(2, dictionary), true, |_| {
            true
        })
        .map(|c| (c.text, c.last_mid))
    }

    #[test]
    fn a_split_word_is_replaced_only_in_its_span() {
        let top = [("は", "ハ"), ("高い", "ダカイ"), ("っ", "ッ"), ("た", "タ")];
        let dictionary = [("裸", "ハダカ"), ("行っ", "イッ"), ("た", "タ")];
        assert_eq!(spliced(&top, &dictionary), None);
        let top = [("見", "ミ"), ("四手井", "シテイ"), ("だ", "ダ")];
        let dictionary = [("未指定", "ミシテイ"), ("だ", "ダ")];
        assert_eq!(
            spliced(&top, &dictionary),
            Some(("未指定だ".to_string(), 1))
        );
    }

    #[test]
    fn a_replaced_end_takes_the_dictionary_last_mid() {
        let top = [("見", "ミ"), ("四手井", "シテイ")];
        assert_eq!(
            spliced(&top, &[("未指定", "ミシテイ")]),
            Some(("未指定".to_string(), 2))
        );
    }

    #[test]
    fn letters_still_being_typed_are_kept() {
        let top = [("見", "ミ"), ("四手井", "シテイ"), ("k", "k")];
        assert_eq!(
            spliced(&top, &[("未指定", "ミシテイ")]),
            Some(("未指定k".to_string(), 1))
        );
    }

    #[test]
    fn short_kana_and_same_spellings_are_left_to_zenzai() {
        assert_eq!(
            spliced(&[("荷", "ニ"), ("歯", "ハ")], &[("庭", "ニハ")]),
            None
        );
        let top = [("わか", "ワカ"), ("った", "ッタ")];
        assert_eq!(spliced(&top, &[("わかった", "ワカッタ")]), None);
        let top = [("未", "ミ"), ("指定", "シテイ")];
        assert_eq!(spliced(&top, &[("未指定", "ミシテイ")]), None);
    }

    /// (表記, 読み, 左の品詞 ID, 点数) の並びの候補。
    fn scored(words: &[(&str, &str, i64, f32)], metadata: DicdataElementMetadata) -> Candidate {
        let mut scored = candidate(1, &[]);
        scored.data = words
            .iter()
            .map(|&(word, ruby, id, value)| {
                DicdataElement::new(
                    word.to_string(),
                    ruby.to_string(),
                    id,
                    id,
                    0,
                    value,
                    0.0,
                    metadata,
                )
            })
            .collect();
        scored
    }

    #[test]
    fn an_unlikely_split_returns_to_the_dictionary() {
        const NONE: DicdataElementMetadata = DicdataElementMetadata::EMPTY;
        const LEARNED: DicdataElementMetadata = DicdataElementMetadata::IS_LEARNED;
        let edition = [("版", "バン", 1298, -5.0), ("の", "ノ", 368, -0.3)];
        let except = [("以外", "イガイ", 1285, -6.6), ("が", "ガ", 148, -0.3)];
        let desktop = [("デスクトップ", "デスクトップ", 1285, -10.3)];
        let name = ("番野", "バンノ", 1290, -15.1);
        for (top, metadata, dictionary, expected) in [
            (vec![name], NONE, &edition[..], Some("版の")),
            (
                vec![("イガイガ", "イガイガ", 1283, -12.5)],
                NONE,
                &except[..],
                Some("以外が"),
            ),
            (
                vec![
                    ("で", "デ", 458, -0.3),
                    ("スク", "スク", 1285, -12.3),
                    ("トップ", "トップ", 1285, -7.9),
                ],
                NONE,
                &desktop[..],
                Some("デスクトップ"),
            ),
            (
                vec![name, ("さん", "サン", NAME_SUFFIX, -1.0)],
                NONE,
                &edition[..],
                None,
            ),
            (vec![name], LEARNED, &edition[..], None),
            (
                vec![
                    ("AT", "エーティー", 1288, -12.2),
                    ("M", "エム", 1288, -16.0),
                ],
                NONE,
                &[("atm", "エーティーエム", 1285, -16.7)][..],
                None,
            ),
            (
                vec![("番野", "バンノ", 1290, -10.0)],
                NONE,
                &edition[..],
                None,
            ),
            (
                vec![("意外が", "イガイガ", 1285, -12.5)],
                NONE,
                &except[..],
                None,
            ),
        ] {
            let result = splice(
                &scored(&top, metadata),
                &scored(dictionary, NONE),
                false,
                |_| true,
            )
            .map(|c| c.text);
            assert_eq!(result.as_deref(), expected, "{top:?}");
        }
    }

    #[test]
    fn a_leading_particle_is_kept_only_when_it_fits() {
        const NONE: DicdataElementMetadata = DicdataElementMetadata::EMPTY;
        const LEARNED: DicdataElementMetadata = DicdataElementMetadata::IS_LEARNED;
        let deletion = [
            ("文字", "モジ", 1285, -7.7),
            ("削除", "サクジョ", 1283, -7.2),
        ];
        let place = [
            ("も", "モ", 262, -0.3),
            ("自作", "ジサク", 1283, -9.1),
            ("所", "ジョ", 1298, -10.1),
        ];
        let removal = [
            ("も", "モ", 262, -0.3),
            ("自作", "ジサク", 1283, -9.1),
            ("除", "ジョ", 1283, -10.7),
        ];
        let made = [
            ("も", "モ", 262, -0.3),
            ("自作", "ジサク", 1283, -9.1),
            ("者", "シャ", 1298, -5.0),
        ];
        let author = [
            ("文字", "モジ", 1285, -7.7),
            ("作者", "サクシャ", 1285, -8.0),
        ];
        let became = [("に", "ニ", 151, -0.3), ("なっ", "ナッ", 1739, -0.7)];
        let archived = [
            ("アーカイブ", "アーカイブ", 1283, -9.0),
            ("済み", "ズミ", 1298, -6.2),
        ];
        let archives = [
            ("アーカイブズ", "アーカイブズ", 1285, -13.9),
            ("ミ", "ミ", 1285, -10.1),
        ];
        for (top, metadata, dictionary, starts_text, expected) in [
            (&place[..], NONE, &deletion[..], true, Some("文字削除")),
            (&place, NONE, &deletion, false, Some("文字削除")),
            (&made, NONE, &author, false, None),
            (&removal, NONE, &deletion, false, Some("文字削除")),
            (&removal, LEARNED, &deletion, true, None),
            (&became, NONE, &[("担っ", "ニナッ", 829, -5.7)], true, None),
            (&archives, NONE, &archived, true, Some("アーカイブ済み")),
        ] {
            let result = splice(
                &scored(top, metadata),
                &scored(dictionary, NONE),
                starts_text,
                |_| true,
            )
            .map(|c| c.text);
            assert_eq!(result.as_deref(), expected, "{top:?}");
        }
    }

    #[test]
    fn a_word_no_dictionary_has_is_not_used() {
        let top = candidate(1, &[("見", "ミ"), ("四手井", "シテイ")]);
        let dictionary = candidate(2, &[("見シテイ", "ミシテイ")]);
        assert!(splice(&top, &dictionary, true, |_| false).is_none());
    }
}
