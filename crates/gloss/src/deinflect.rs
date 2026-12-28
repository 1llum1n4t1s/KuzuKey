//! 活用した形・助詞のついた形（`言った`・`書きました`・`問題が`）から、辞書の見出しの形（`言う`・`書く`・`問題`）を探す。
//!
//! 候補の表記を、漢字を含む前の部分（語幹）と、かなだけの後ろの部分（語尾）に分け、語尾が活用・助詞として自然なときだけ、
//! 見出しの形を返す。形態素解析ではなく、よくある形を並べた表（辞書に載っているか・品詞が合うかは、引く側が確かめる）。

use crate::is_kanji;

/// 見出しの形の種類。品詞の確認に使う。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Verb,
    Adjective,
    /// 名詞（助詞・「する」・「です」が付いた形）。
    Noun,
}

impl Kind {
    /// 辞書の値の語義の品詞が、この種類に合うか。
    pub fn accepts(self, value: &str) -> bool {
        let wanted = match self {
            Kind::Verb => "動詞",
            Kind::Adjective => "形容詞",
            Kind::Noun => return true,
        };
        value
            .lines()
            .filter_map(|line| line.split('\t').nth(1))
            .any(|pos| pos.split('・').any(|part| part == wanted))
    }
}

/// 見出しの形の候補。
#[derive(Debug, PartialEq, Eq)]
pub struct Lemma {
    /// 見出しの形（`言う`）。
    pub text: String,
    /// 表記から取り除いた後ろの部分（`った`）。
    pub tail: String,
    /// 見出しの形で、取り除いた部分の代わりに付く語尾（`う`）。
    pub ending: &'static str,
    pub kind: Kind,
}

impl Lemma {
    /// 候補の読み（ひらがな）から、見出しの形の読みを作る。読みが表記の語尾で終わらないときは空（不明）。
    pub fn reading(&self, reading: &str) -> String {
        let Some(head) = reading
            .strip_suffix(self.tail.as_str())
            .filter(|head| !head.is_empty())
        else {
            return String::new();
        };
        // 来る（き・こ・く）は、語幹の読みを「く」にそろえる
        if self.text.ends_with("来る") && !self.text.ends_with("出来る") {
            let base = head.strip_suffix(['き', 'こ', 'く']).unwrap_or(head);
            return format!("{base}くる");
        }
        format!("{head}{}", self.ending)
    }
}

/// 語尾の長さの上限（文字数）。
const MAX_TAIL: usize = 12;

struct Godan {
    /// 辞書形の語尾。
    ending: &'static str,
    a: &'static str,
    i: &'static str,
    e: &'static str,
    o: &'static str,
    te: &'static str,
    ta: &'static str,
}

const GODAN: [Godan; 9] = [
    Godan {
        ending: "う",
        a: "わ",
        i: "い",
        e: "え",
        o: "お",
        te: "って",
        ta: "った",
    },
    Godan {
        ending: "く",
        a: "か",
        i: "き",
        e: "け",
        o: "こ",
        te: "いて",
        ta: "いた",
    },
    Godan {
        ending: "ぐ",
        a: "が",
        i: "ぎ",
        e: "げ",
        o: "ご",
        te: "いで",
        ta: "いだ",
    },
    Godan {
        ending: "す",
        a: "さ",
        i: "し",
        e: "せ",
        o: "そ",
        te: "して",
        ta: "した",
    },
    Godan {
        ending: "つ",
        a: "た",
        i: "ち",
        e: "て",
        o: "と",
        te: "って",
        ta: "った",
    },
    Godan {
        ending: "ぬ",
        a: "な",
        i: "に",
        e: "ね",
        o: "の",
        te: "んで",
        ta: "んだ",
    },
    Godan {
        ending: "ぶ",
        a: "ば",
        i: "び",
        e: "べ",
        o: "ぼ",
        te: "んで",
        ta: "んだ",
    },
    Godan {
        ending: "む",
        a: "ま",
        i: "み",
        e: "め",
        o: "も",
        te: "んで",
        ta: "んだ",
    },
    Godan {
        ending: "る",
        a: "ら",
        i: "り",
        e: "れ",
        o: "ろ",
        te: "って",
        ta: "った",
    },
];

/// 「行く」だけは、「行って」「行った」と促音便になる。
const IKU: Godan = Godan {
    ending: "く",
    a: "か",
    i: "き",
    e: "け",
    o: "こ",
    te: "って",
    ta: "った",
};

const A_RESTS: &[&str] = &[
    "ない",
    "なかった",
    "なく",
    "なくて",
    "なければ",
    "なきゃ",
    "ず",
    "ずに",
];
const I_RESTS: &[&str] = &[
    "",
    "ます",
    "ました",
    "ません",
    "ませんでした",
    "ましょう",
    "まして",
    "ませ",
    "たい",
    "たく",
    "たくて",
    "たくない",
    "たかった",
    "ながら",
    "そう",
    "つつ",
    "やすい",
    "にくい",
    "すぎる",
    "すぎ",
    "すぎた",
    "に",
    "な",
    "なさい",
    "はじめる",
    "はじめた",
];
const E_RESTS: &[&str] = &[
    "",
    "ば",
    "る",
    "た",
    "て",
    "ない",
    "なかった",
    "ます",
    "ました",
    "ません",
    "ず",
    "なくて",
];
const TE_RESTS: &[&str] = &[
    "",
    "も",
    "は",
    "から",
    "いる",
    "いた",
    "いて",
    "いない",
    "います",
    "いました",
    "いません",
    "いれば",
    "る",
    "た",
    "ない",
    "ます",
    "ください",
    "くれ",
    "くれる",
    "くれた",
    "しまう",
    "しまった",
    "しまって",
    "おく",
    "おいた",
    "みる",
    "みた",
    "みて",
    "ある",
    "あった",
    "もいい",
    "いい",
    "ほしい",
    "あげる",
    "もらう",
    "もらった",
];
const TA_RESTS: &[&str] = &[
    "",
    "ら",
    "り",
    "らば",
    "ろう",
    "ことがある",
    "ことが",
    "ばかり",
];
/// 一段動詞の語幹（`食べ`）のあとに続く語尾。
const ICHIDAN_RESTS: &[&str] = &[
    "ない",
    "なかった",
    "なく",
    "なくて",
    "なければ",
    "なきゃ",
    "ず",
    "ずに",
    "ます",
    "ました",
    "ません",
    "ませんでした",
    "ましょう",
    "まして",
    "たい",
    "たく",
    "たくて",
    "たかった",
    "たくない",
    "て",
    "た",
    "ても",
    "たら",
    "たり",
    "てる",
    "てた",
    "ている",
    "ていた",
    "ていない",
    "ています",
    "ていました",
    "てください",
    "てしまう",
    "てしまった",
    "れば",
    "よう",
    "ろ",
    "よ",
    "ちゃう",
    "ちゃった",
    "れ",
    "そう",
    "ながら",
    "すぎる",
    "すぎ",
    "に",
    "な",
];
/// い形容詞の語幹（`美し`）のあとに続く語尾。
const ADJECTIVE_TAILS: &[&str] = &[
    "く",
    "くて",
    "くない",
    "くなかった",
    "かった",
    "かろう",
    "ければ",
    "くなる",
    "くなった",
    "くなって",
    "さ",
    "そう",
    "すぎる",
    "すぎ",
    "み",
    "かっ",
    "けれ",
    "し",
    "くありません",
    "くありませんでした",
    "かったです",
    "くないです",
    "くなかったです",
];
/// 辞書形（`書く`・`食べる`・`美しい`）のあとに続く語尾。
const PLAIN_RESTS: &[&str] = &[
    "",
    "です",
    "でしょう",
    "だろう",
    "の",
    "ので",
    "のに",
    "のが",
    "のは",
    "のを",
    "のも",
    "から",
    "が",
    "けど",
    "けれど",
    "と",
    "よ",
    "ね",
    "な",
    "か",
    "より",
    "だけ",
    "ため",
    "こと",
    "ことが",
    "ことは",
    "ことを",
    "ほど",
    "まで",
    "らしい",
    "みたい",
    "ようだ",
    "ように",
    "ような",
    "はず",
    "つもり",
    "ですか",
    "ですよ",
];
/// 名詞のあとに続く助詞・「です」・「する」。
const NOUN_TAILS: &[&str] = &[
    "が",
    "を",
    "に",
    "は",
    "も",
    "の",
    "で",
    "と",
    "へ",
    "や",
    "か",
    "から",
    "まで",
    "より",
    "など",
    "でも",
    "には",
    "とは",
    "では",
    "への",
    "との",
    "での",
    "からの",
    "までの",
    "として",
    "による",
    "について",
    "です",
    "だ",
    "でした",
    "だった",
    "である",
    "ではない",
    "じゃない",
    "でしょう",
    "だろう",
    "ですが",
    "だが",
    "な",
    "なら",
    "する",
    "した",
    "して",
    "します",
    "しました",
    "しません",
    "しない",
    "しなかった",
    "している",
    "していた",
    "していて",
    "しています",
    "していました",
    "せず",
    "しよう",
    "しろ",
    "すれば",
    "すると",
    "しながら",
    "し",
    "したい",
    "しては",
    "したり",
    "しても",
    "したら",
    "すること",
    "したこと",
];

fn is_hiragana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | 'ー')
}

fn follows(tail: &str, head: &str, rests: &[&str]) -> bool {
    tail.strip_prefix(head)
        .is_some_and(|rest| rests.contains(&rest))
}

/// 一段動詞の語幹のあとの語尾として自然か。
fn ichidan_matches(tail: &str) -> bool {
    ICHIDAN_RESTS.contains(&tail)
        || follows(tail, "る", PLAIN_RESTS)
        || voice_matches(tail, "られ", "させ")
}

/// 受け身・使役の語尾か。「られる」「させる」は、それ自体が一段動詞と同じに活用する（`られ`+`ます`・`せ`+`られた`）。
/// 変換が文節の途中で区切る、語幹だけの形（`食べられ`+`まし`）も含む。
fn voice_matches(tail: &str, passive: &str, causative: &str) -> bool {
    [passive, causative].into_iter().any(|voice| {
        tail.strip_prefix(voice)
            .is_some_and(|rest| rest.is_empty() || ichidan_matches(rest))
    })
}

fn godan_matches(tail: &str, row: &Godan) -> bool {
    // 変換が文節の途中で区切る、語尾だけの形（`言っ`+`た`・`言わ`+`ない`・`思お`+`う`）
    tail == row.a
        || tail == row.o
        || tail == row.te.trim_end_matches(['て', 'で'])
        || follows(tail, row.a, A_RESTS)
        || tail
            .strip_prefix(row.a)
            .is_some_and(|rest| voice_matches(rest, "れ", "せ"))
        || follows(tail, row.i, I_RESTS)
        || follows(tail, row.e, E_RESTS)
        || follows(tail, row.te, TE_RESTS)
        || follows(tail, row.ta, TA_RESTS)
        || follows(tail, row.o, &["う"])
        || follows(tail, row.ending, PLAIN_RESTS)
}

/// `surface`（候補の表記）の見出しの形の候補。語幹の長い順（同じ語幹では、動詞・形容詞・名詞の順）。
/// 表記そのものは含めない。
pub fn lemmas(surface: &str) -> Vec<Lemma> {
    let chars: Vec<char> = surface.chars().collect();
    let mut found = Vec::new();
    for split in (1..chars.len()).rev() {
        let (stem, tail) = chars.split_at(split);
        if tail.len() > MAX_TAIL
            || !tail.iter().copied().all(is_hiragana)
            || !stem.iter().copied().any(is_kanji)
        {
            continue;
        }
        let stem: String = stem.iter().collect();
        let tail: String = tail.iter().collect();
        let mut push = |ending: &'static str, kind: Kind| {
            found.push(Lemma {
                text: format!("{stem}{ending}"),
                tail: tail.clone(),
                ending,
                kind,
            });
        };
        for row in &GODAN {
            if godan_matches(&tail, row) {
                push(row.ending, Kind::Verb);
            }
        }
        if stem.ends_with('行') && godan_matches(&tail, &IKU) && !godan_matches(&tail, &GODAN[1]) {
            push(IKU.ending, Kind::Verb);
        }
        if ichidan_matches(&tail) {
            push("る", Kind::Verb);
        }
        if ADJECTIVE_TAILS.contains(&tail.as_str()) || follows(&tail, "い", PLAIN_RESTS) {
            push("い", Kind::Adjective);
        }
        if NOUN_TAILS.contains(&tail.as_str()) || voice_matches(&tail, "され", "させ") {
            push("", Kind::Noun);
        }
    }
    found.retain(|lemma| lemma.text != surface);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(surface: &str) -> Vec<String> {
        lemmas(surface)
            .into_iter()
            .map(|lemma| lemma.text)
            .collect()
    }

    #[test]
    fn verbs_go_back_to_the_dictionary_form() {
        assert!(texts("言った").contains(&"言う".to_string()));
        assert!(texts("書きました").contains(&"書く".to_string()));
        assert!(texts("書いて").contains(&"書く".to_string()));
        assert!(texts("読んだ").contains(&"読む".to_string()));
        assert!(texts("話さない").contains(&"話す".to_string()));
        assert!(texts("思え").contains(&"思う".to_string()));
        assert!(texts("食べて").contains(&"食べる".to_string()));
        assert!(texts("来た").contains(&"来る".to_string()));
        assert!(texts("見ている").contains(&"見る".to_string()));
    }

    #[test]
    fn passives_and_causatives_inflect_like_verbs() {
        for (surface, lemma) in [
            ("食べられる", "食べる"),
            ("食べられます", "食べる"),
            ("食べられませんでした", "食べる"),
            ("食べさせられました", "食べる"),
            ("見られ", "見る"),
            ("書かれます", "書く"),
            ("書かれています", "書く"),
            ("読ませています", "読む"),
            ("行かせられた", "行く"),
            ("勉強させます", "勉強"),
            ("利用されています", "利用"),
        ] {
            assert!(texts(surface).contains(&lemma.to_string()), "{surface}");
        }
        assert!(!texts("書られます").contains(&"書く".to_string()));
    }

    #[test]
    fn stems_that_the_converter_cuts_off_are_deinflected() {
        assert!(texts("言っ").contains(&"言う".to_string()));
        assert!(texts("書い").contains(&"書く".to_string()));
        assert!(texts("読ん").contains(&"読む".to_string()));
        assert!(texts("言わ").contains(&"言う".to_string()));
        assert!(texts("思お").contains(&"思う".to_string()));
        assert!(texts("来れ").contains(&"来る".to_string()));
        assert!(texts("良かっ").contains(&"良い".to_string()));
        assert!(texts("欲しけれ").contains(&"欲しい".to_string()));
        assert!(texts("終わっ").contains(&"終わる".to_string()));
    }

    #[test]
    fn iku_is_the_exception_to_the_sound_change() {
        let found = texts("行った");
        assert!(found.contains(&"行く".to_string()));
        assert!(found.contains(&"行う".to_string()));
        assert!(!texts("書った").contains(&"書く".to_string()));
    }

    #[test]
    fn adjectives_and_nouns() {
        assert!(texts("美しく").contains(&"美しい".to_string()));
        assert!(texts("高かった").contains(&"高い".to_string()));
        assert!(texts("美しいです").contains(&"美しい".to_string()));
        assert!(texts("問題が").contains(&"問題".to_string()));
        assert!(texts("勉強している").contains(&"勉強".to_string()));
        assert!(texts("日本語を").contains(&"日本語".to_string()));
    }

    #[test]
    fn unnatural_tails_are_not_deinflected() {
        assert!(lemmas("問題").is_empty());
        assert!(lemmas("ひらがな").is_empty());
        assert!(!texts("書けば").contains(&"書う".to_string()));
        assert!(!texts("私たち").contains(&"私つ".to_string()));
    }

    #[test]
    fn reading_follows_the_same_split() {
        let lemma = lemmas("言った")
            .into_iter()
            .find(|lemma| lemma.text == "言う")
            .expect("found");
        assert_eq!(lemma.reading("いった"), "いう");
        assert_eq!(lemma.reading(""), "");
        assert_eq!(lemma.reading("ゆった"), "ゆう");
        // 読みが表記の語尾で終わらないときは不明
        assert_eq!(lemma.reading("いっ"), "");
        // 語尾だけの読みは不明
        assert_eq!(lemma.reading("った"), "");
    }

    #[test]
    fn kuru_reading_is_normalized() {
        let find = |surface: &str, text: &str| {
            lemmas(surface)
                .into_iter()
                .find(|lemma| lemma.text == text)
                .expect("found")
        };
        assert_eq!(find("来た", "来る").reading("きた"), "くる");
        assert_eq!(find("来ない", "来る").reading("こない"), "くる");
        assert_eq!(
            find("持って来た", "持って来る").reading("もってきた"),
            "もってくる"
        );
        // 出来る（でき）は、くると読まない
        assert_eq!(find("出来た", "出来る").reading("できた"), "できる");
        assert_eq!(find("出来ます", "出来る").reading("できます"), "できる");
        assert_eq!(find("出来ない", "出来る").reading("できない"), "できる");
    }

    #[test]
    fn extension_kanji_are_stems_too() {
        for surface in ["𠮟られた", "𠮟った", "𠮟ります"] {
            assert!(texts(surface).contains(&"𠮟る".to_string()), "{surface}");
        }
    }
}
