//! 校正支援。候補の表記から、ら抜き言葉・れ足す言葉・さ入れ言葉・二重敬語・助詞の重なりを見つけて、
//! 直した表記を作る。
//!
//! 直したものは候補として足すだけで、打ったとおりの候補は変えない。単語を並べずに、辞書の
//! 品詞・活用・使われやすさと、文章での続き方だけで見分ける。どちらとも読める形は、正しいものとして何もしない。

use kana_kanji_converter::dictionary_management::entry::{CIDData, DicdataElement};

/// 指摘の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    RaNuki,
    ReTasu,
    SaIre,
    DoubleHonorific,
    RepeatedParticle,
}

impl Kind {
    /// 候補ウィンドウで、直した候補に添える短い説明。
    pub fn label(self) -> &'static str {
        match self {
            Kind::RaNuki => "ら抜きの訂正",
            Kind::ReTasu => "れ足すの訂正",
            Kind::SaIre => "さ入れの訂正",
            Kind::DoubleHonorific => "二重敬語の訂正",
            Kind::RepeatedParticle => "助詞の重なりの訂正",
        }
    }
}

/// 直した表記と、最初に見つけた指摘の種類。
#[derive(Debug, PartialEq, Eq)]
pub struct Fix {
    pub text: String,
    pub kind: Kind,
}

/// 見分けるのに使う辞書。
pub trait Dictionary {
    /// 読み（カタカナ）が同じ語を、標準の辞書から探す。
    fn words(&mut self, ruby: &str) -> Vec<DicdataElement>;
    /// すぐ隣り合う 2 語の点数。文章で見込みより多く続く組は正、少ない組は負、分からない組は 0。
    fn neighbor(&self, left: &DicdataElement, right: &DicdataElement) -> f32;
}

type Lookup<'a> = &'a mut dyn Dictionary;

/// `text`（候補の表記）を直す。`data` は候補の語（先頭から順に `text` を作るもの。分からなければ空）。
/// 直すところが無ければ None。
pub fn fix(text: &str, data: &[DicdataElement], lookup: Lookup) -> Option<Fix> {
    fix_grammar(text, data, lookup)
        .filter(|(fixed, _)| fixed != text)
        .map(|(text, kind)| Fix { text, kind })
}

// ---- 文法の誤り ----

type Cids = std::ops::RangeInclusive<i64>;

/// 品詞 ID（`CIDData::base`）の範囲。動詞の活用の種類ごとに並んでいる。
const ICHIDAN: Cids = 617..=625;
const GODAN: Cids = 675..=834;
const KAHEN: Cids = 571..=580;
/// サ変の「する」。「させていただく」も、辞書では 1 語のサ変
const SAHEN: Cids = 598..=611;
/// 名詞・サ変接続（「利用」）
const SAHEN_NOUN: Cids = 1283..=1283;
/// 名詞・動詞非自立的（「ご覧」）
const VERBAL_NOUN: Cids = 1308..=1308;
/// 五段・ラ行特殊（「おっしゃる」「いらっしゃる」「なさる」「くださる」）。どれも敬語
const HONORIFIC: Cids = 790..=799;
/// 動詞に付く「れる・られる・せる・させる」
const VERB_SUFFIX: Cids = 868..=876;

/// 1 字の格助詞（「が」「を」「に」など）と係助詞（「は」「も」）
const PARTICLES: [Cids; 2] = [147..=156, 261..=262];

/// 数と、数の後に付く「時間」「人」など
const NUMBER: i64 = 1295;
const COUNTER: i64 = 1300;

const A_ROW: &str = "アカガサタナバマラワ";
const I_ROW: &str = "イキギシチニビミリイ";
const U_ROW: &str = "ウクグスツヌブムルウ";
const E_ROW: &str = "エケゲセテネベメレエ";

/// 「れる」までで 1 つの動詞とはみなさない、「る」の形との使われやすさの差（約 10 倍）
const POTENTIAL_GAP: f32 = 2.3;

/// 可能の動詞（「書ける」）は、文章で「られる」がほとんど続かない。「続ける」のような 1 つの動詞と分ける点数
const POTENTIAL_NEIGHBOR: f32 = -1.3;

/// 五段動詞（「開く」）と対になる 1 つの動詞（「開ける」）とみなす、五段動詞との使われやすさの差の上限
const PAIRED_VERB_GAP: f32 = 0.6;

/// 使役を縮めた形とみなす、元の動詞との使われやすさの差（約 400 倍）
const SHORT_CAUSATIVE_GAP: f32 = 6.0;

/// 敬語の動詞の後の「れ…」を除いたときの、ラ行五段の活用。3 番目はラ行特殊の形。
const WITHOUT_RERU: [(&str, &str, &str); 9] = [
    ("れたい", "りたい", "りたい"),
    ("れたく", "りたく", "りたく"),
    ("れたかっ", "りたかっ", "りたかっ"),
    ("れなが", "りなが", "りなが"),
    ("れる", "る", "る"),
    ("れた", "った", "った"),
    ("れて", "って", "って"),
    ("れま", "りま", "いま"),
    ("れな", "らな", "らな"),
];

fn is_kanji(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
}

fn to_hiragana(c: char) -> char {
    match c {
        'ァ'..='ヶ' => char::from_u32(u32::from(c) - 0x60).unwrap_or(c),
        _ => c,
    }
}

/// カタカナの読みを、ひらがなの表記にする。
pub fn kana(ruby: &str) -> String {
    ruby.chars().map(to_hiragana).collect()
}

/// 表記と読みの組。
#[derive(Clone, Copy)]
struct Form<'a> {
    word: &'a str,
    ruby: &'a str,
}

impl<'a> Form<'a> {
    fn of(element: &'a DicdataElement) -> Self {
        Self {
            word: &element.word,
            ruby: &element.ruby,
        }
    }

    /// 末尾が `from` の段の字なら、同じ行の `to` の段の字に替える（「書け」→「書く」）。
    fn shifted(self, from: &str, to: &str) -> Option<(String, String)> {
        let last = self.ruby.chars().last()?;
        let next = from.chars().zip(to.chars()).find(|(c, _)| *c == last)?.1;
        let ruby = self.ruby.strip_suffix(last)?;
        let word = self.word.strip_suffix(to_hiragana(last))?;
        Some((
            format!("{word}{}", to_hiragana(next)),
            format!("{ruby}{next}"),
        ))
    }

    /// この表記と読みの語が、`classes` のどれかの活用で辞書にあるか。「流れに乗る」のように
    /// 1 語で載っている句は、最後の語の活用で見る。
    fn is_in(self, classes: &[Cids], lookup: Lookup) -> bool {
        lookup.words(self.ruby).iter().any(|element| {
            element.word == self.word
                && classes
                    .iter()
                    .any(|class| class.contains(&CIDData::base(element.rcid)))
        })
    }

    /// `class` の活用の語としての、辞書での使われやすさ（対数の確率）。辞書に無い語は負の無限大。
    fn value(self, class: &Cids, lookup: Lookup) -> f32 {
        lookup
            .words(self.ruby)
            .iter()
            .filter(|element| {
                element.word == self.word && class.contains(&CIDData::base(element.rcid))
            })
            .map(DicdataElement::value)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    /// 五段動詞の使役を縮めた形（「休まさ」は「休む」の「休ます」）か。「動かす」のような 1 つの動詞は、元の動詞と
    /// 同じくらい使われるので、使われやすさの差で分ける。
    fn is_short_causative(self, lookup: Lookup) -> bool {
        let Some(short) = self.shifted("サ", "ス") else {
            return false;
        };
        let stem = self
            .word
            .strip_suffix('さ')
            .zip(self.ruby.strip_suffix('サ'));
        let Some((word, ruby)) =
            stem.and_then(|(word, ruby)| Form { word, ruby }.shifted(A_ROW, U_ROW))
        else {
            return false;
        };
        let base = Form {
            word: &word,
            ruby: &ruby,
        };
        base.is_in(&[GODAN], lookup)
            && base.value(&GODAN, lookup)
                - Form {
                    word: &short.0,
                    ruby: &short.1,
                }
                .value(&GODAN, lookup)
                >= SHORT_CAUSATIVE_GAP
    }

    /// 一段動詞の語幹の後ろに、文章で「られる」が続く度合い。
    fn rareru_score(self, lookup: Lookup) -> f32 {
        let Some(stem) = lookup.words(self.ruby).into_iter().find(|element| {
            element.word == self.word && ICHIDAN.contains(&CIDData::base(element.rcid))
        }) else {
            return 0.0;
        };
        let mut score = 0.0;
        for (word, ruby) in [("られる", "ラレル"), ("られ", "ラレ")] {
            score += lookup
                .words(ruby)
                .iter()
                .filter(|suffix| suffix.word == word && is_suffix(suffix, "ら"))
                .map(|suffix| lookup.neighbor(&stem, suffix))
                .reduce(f32::max)
                .unwrap_or(0.0);
        }
        score
    }

    /// 五段動詞の可能の形の語幹（「書け」は「書く」）か。
    fn is_potential(self, lookup: Lookup) -> bool {
        self.godan_lead(lookup) > PAIRED_VERB_GAP
            && self.rareru_score(lookup) <= POTENTIAL_NEIGHBOR
            && (self.word.chars().any(is_kanji) || self.is_only_potential_reading(lookup))
    }

    /// かなの語幹（「いけ」）の読みが、可能の形（「行け」）のほかには、ほとんど使われない動詞（「生け」）にしか
    /// ならないか。「かけ」は「書け」とも「掛け」とも読めるので当てはまらない。
    fn is_only_potential_reading(self, lookup: Lookup) -> bool {
        let Some((_, base)) = self.shifted(E_ROW, U_ROW) else {
            return false;
        };
        let godan = best_value(&lookup.words(&base), &GODAN);
        lookup
            .words(&format!("{}ル", self.ruby))
            .iter()
            .filter(|element| ICHIDAN.contains(&CIDData::base(element.rcid)))
            .all(|element| {
                godan - element.value() >= POTENTIAL_GAP
                    || element.word.strip_suffix('る').is_none_or(|word| {
                        !word.chars().any(is_kanji)
                            || Form {
                                word,
                                ruby: self.ruby,
                            }
                            .is_potential(lookup)
                    })
            })
    }

    /// 「け」を「く」に替えた五段動詞（「書け」に対する「書く」）の使われやすさ。無ければ None。
    fn godan_base(self, lookup: Lookup) -> Option<f32> {
        let (word, ruby) = self.shifted(E_ROW, U_ROW)?;
        let value = Form {
            word: &word,
            ruby: &ruby,
        }
        .value(&GODAN, lookup);
        value.is_finite().then_some(value)
    }

    /// 五段動詞（「書く」）が、「る」を付けた一段動詞（「書ける」）より、どれだけ使われるか。
    fn godan_lead(self, lookup: Lookup) -> f32 {
        let Some(godan) = self.godan_base(lookup) else {
            return f32::NEG_INFINITY;
        };
        let ichidan = Form {
            word: &format!("{}る", self.word),
            ruby: &format!("{}ル", self.ruby),
        }
        .value(&ICHIDAN, lookup);
        godan - ichidan
    }

    /// 「る」を付けた一段動詞と五段動詞がどちらもある語幹のうち、可能の形ではない 1 つの動詞（「開け」「育て」）か。
    /// サ行とラ行は、同じ漢字の別の動詞（「起こせ」と「起き」）と見分けられないので含めない。
    fn is_paired_verb(self, lookup: Lookup) -> bool {
        if self.ruby.ends_with(['セ', 'レ']) {
            return false;
        }
        self.godan_base(lookup).is_some()
            && self.godan_lead(lookup) <= PAIRED_VERB_GAP
            && self.rareru_score(lookup) > 0.0
    }

    /// かなだけの語幹（「たべ」）に「られる」を付けるか。「られる」を付けない読み方（「ねれ」なら「練れ」）が、
    /// ほとんど使われないときだけ。
    fn kana_takes_rareru(self, lookup: Lookup) -> bool {
        let mut value = |ruby: &str, class| best_value(&lookup.words(ruby), class);
        let base = format!("{}ル", self.ruby);
        let potential = self.shifted(E_ROW, U_ROW).map(|(_, ruby)| ruby);
        let verb = value(&base, &ICHIDAN);
        let with_reru = value(&format!("{}レル", self.ruby), &ICHIDAN);
        let godan = value(&base, &GODAN);
        let potential = potential.map_or(f32::NEG_INFINITY, |ruby| value(&ruby, &GODAN));
        // 「きれる」は、「着る」の「着れる」より、「切る」と同じくらい使われる「切れる」のことが多い
        let is_other_verb = godan.is_finite() && godan - with_reru < POTENTIAL_GAP;
        !is_other_verb
            && [with_reru, godan, potential]
                .iter()
                .all(|other| verb - other >= POTENTIAL_GAP)
    }

    /// 「られる」を付ける語幹（「見」「食べ」「来」）で、ほかの読み方が無いか。「る」を付けた形が五段動詞でも
    /// あるもの（「混じ」は「混じる」）と、五段動詞の可能の形かもしれないもの（「書け」は「書く」）は含めない。
    /// 「る」を付けた形（「見る」）が「れる」を付けた形（「見れる」）と同じくらいしか使われないときは、「れる」までで
    /// 1 つの動詞（「現る」に対する「現れる」）とみなす。
    fn takes_rareru(self, lookup: Lookup) -> bool {
        if !self.word.chars().any(is_kanji) {
            return self.kana_takes_rareru(lookup);
        }
        let (word, potential) = (format!("{}る", self.word), format!("{}れる", self.word));
        let potential = Form {
            word: &potential,
            ruby: &format!("{}レル", self.ruby),
        }
        .value(&ICHIDAN, lookup);
        // カ変の未然形は「コ」、終止形は「クル」
        if let Some(head) = self.ruby.strip_suffix('コ') {
            let ruby = format!("{head}クル");
            let come = Form {
                word: &word,
                ruby: &ruby,
            }
            .value(&KAHEN, lookup);
            if come - potential >= POTENTIAL_GAP {
                return true;
            }
        }
        let ruby = format!("{}ル", self.ruby);
        let base = Form {
            word: &word,
            ruby: &ruby,
        };
        base.is_in(&[ICHIDAN], lookup)
            && base.value(&ICHIDAN, lookup) - potential >= POTENTIAL_GAP
            && !base.is_in(&[GODAN], lookup)
            && (self.godan_base(lookup).is_none() || self.is_paired_verb(lookup))
    }

    /// 動詞の連用形か（「読み」は「読む」、「出かけ」は「出かける」）。
    fn is_continuative(self, lookup: Lookup) -> bool {
        let (word, ruby) = (format!("{}る", self.word), format!("{}ル", self.ruby));
        Form {
            word: &word,
            ruby: &ruby,
        }
        .is_in(&[ICHIDAN], lookup)
            || self.shifted(I_ROW, U_ROW).is_some_and(|(word, ruby)| {
                Form {
                    word: &word,
                    ruby: &ruby,
                }
                .is_in(&[GODAN], lookup)
            })
    }

    /// 尊敬の「お」「ご」を除いた残り。
    fn without_honorific_prefix(self) -> Option<Self> {
        let word = ["お", "ご", "御"]
            .iter()
            .find_map(|prefix| self.word.strip_prefix(prefix))?;
        let ruby = self
            .ruby
            .strip_prefix('オ')
            .or_else(|| self.ruby.strip_prefix('ゴ'))?;
        (!word.is_empty()).then_some(Self { word, ruby })
    }
}

/// `class` の活用の語のうち、最も使われるものの使われやすさ。1 つも無ければ負の無限大。
fn best_value(words: &[DicdataElement], class: &Cids) -> f32 {
    words
        .iter()
        .filter(|element| class.contains(&CIDData::base(element.rcid)))
        .map(DicdataElement::value)
        .fold(f32::NEG_INFINITY, f32::max)
}

/// 直す場所（表記のバイトの範囲）と、入れる文字列。
type Edit = (std::ops::Range<usize>, String, Kind);

/// 語の品詞と活用から、文法の誤りを直す。種類は最初に見つけたもの。
fn fix_grammar(text: &str, data: &[DicdataElement], lookup: Lookup) -> Option<(String, Kind)> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut offset = 0;
    for (index, element) in data.iter().enumerate() {
        if !text.get(offset..)?.starts_with(element.word.as_str()) {
            return None;
        }
        let rest = data.get(index + 1..).unwrap_or_default();
        let found = ra_nuki(element, rest, offset, lookup)
            .or_else(|| re_tasu(element, rest, offset, lookup))
            .or_else(|| repeated_particle(element, rest, offset, lookup))
            .or_else(|| sa_ire(element, rest, offset, lookup))
            .or_else(|| double_honorific(data.get(..index)?, element, rest, text, offset, lookup));
        edits.extend(found);
        offset += element.word.len();
    }
    let kind = edits.first()?.2;
    let mut fixed = text.to_string();
    for (range, replacement, _) in edits.into_iter().rev() {
        fixed.replace_range(range, &replacement);
    }
    Some((fixed, kind))
}

fn is_suffix(element: &DicdataElement, head: &str) -> bool {
    VERB_SUFFIX.contains(&CIDData::base(element.lcid)) && element.word.starts_with(head)
}

/// ら抜き言葉（「見れる」「食べれない」）に「ら」を入れる。
fn ra_nuki(
    element: &DicdataElement,
    rest: &[DicdataElement],
    offset: usize,
    lookup: Lookup,
) -> Option<Edit> {
    let class = CIDData::base(element.lcid);
    if !ICHIDAN.contains(&class) && !KAHEN.contains(&class) {
        return None;
    }
    let insert = |at: usize| Some((at..at, "ら".to_string(), Kind::RaNuki));
    // 1 語になっているもの（「見れる」「寝れない」）。「見れば」は仮定形なので含めない
    for (at, _) in element.word.match_indices('れ') {
        let (word, tail) = element.word.split_at(at);
        let conjugated = tail.len() > 'れ'.len_utf8() || !rest.is_empty();
        let conditional =
            tail.contains('ば') || rest.first().is_some_and(|n| n.word.starts_with('ば'));
        let ending: String = tail.chars().map(to_katakana).collect();
        let Some(ruby) = element.ruby.strip_suffix(&ending) else {
            continue;
        };
        let stem = Form { word, ruby };
        if conjugated && !conditional && stem.takes_rareru(lookup) {
            return insert(offset + at);
        }
    }
    // 「食べ」＋「れる」
    let joined = rest.first().is_some_and(|next| is_suffix(next, "れ"));
    (joined && Form::of(element).takes_rareru(lookup))
        .then(|| insert(offset + element.word.len()))
        .flatten()
}

/// れ足す言葉（「書けれる」「行けれない」）の「れ」を除く。可能の形に、可能の「れる」は続かない。
fn re_tasu(
    element: &DicdataElement,
    rest: &[DicdataElement],
    offset: usize,
    lookup: Lookup,
) -> Option<Edit> {
    let next = rest.first()?;
    if !is_suffix(next, "れ") || !Form::of(element).is_potential(lookup) {
        return None;
    }
    let at = offset + element.word.len();
    Some((at..at + 'れ'.len_utf8(), String::new(), Kind::ReTasu))
}

/// 続けて打った同じ助詞（「本をを」）の片方を除く。「の」は「私のの」のように続くこともあるので含めない。
fn repeated_particle(
    element: &DicdataElement,
    rest: &[DicdataElement],
    offset: usize,
    lookup: Lookup,
) -> Option<Edit> {
    // 打っている途中の「この際はは」は「この際母」かもしれないので、次の語が続いたときだけ見る
    let [next, after, ..] = rest else {
        return None;
    };
    // 「学校に二時間」の「二」のように、助詞と同じ読みの数かもしれない
    let is_number = lookup
        .words(&next.ruby)
        .iter()
        .any(|element| CIDData::base(element.lcid) == NUMBER);
    let is_counted = lookup.words(&after.ruby).iter().any(|element| {
        element.word == after.word && matches!(CIDData::base(element.lcid), NUMBER | COUNTER)
    });
    if is_number && is_counted {
        return None;
    }
    let (left, right) = (CIDData::base(element.rcid), CIDData::base(next.lcid));
    let repeated = left == right
        && PARTICLES.iter().any(|particles| particles.contains(&left))
        && next.word.chars().count() == 1
        && next.word != "の"
        // 「友達と」のように、前の語に助詞まで入っていることもある
        && element.word.ends_with(&next.word);
    let at = offset + element.word.len();
    repeated.then(|| {
        (
            at..at + next.word.len(),
            String::new(),
            Kind::RepeatedParticle,
        )
    })
}

/// さ入れ言葉（「読まさせて」）の「さ」を除く。五段動詞の未然形に付くのは「せる」なので、「読ま」＋「させて」も、
/// 使役を縮めた形にもう一度使役が付く「休まさ」＋「せて」も誤り。「動かさせて」のような他動詞の使役は正しい。
fn sa_ire(
    element: &DicdataElement,
    rest: &[DicdataElement],
    offset: usize,
    lookup: Lookup,
) -> Option<Edit> {
    let next = rest.first()?;
    if !GODAN.contains(&CIDData::base(element.rcid))
        // かなだけの動詞は、どの動詞か決まらない（「わか」は「沸か」かもしれない）
        || !element.word.chars().any(is_kanji)
    {
        return None;
    }
    let end = offset + element.word.len();
    // 未然形に「する」は続かないので、サ変の「させ」も使役とみなす
    let extra_sa = is_suffix(next, "させ")
        || SAHEN.contains(&CIDData::base(next.lcid)) && next.word.starts_with("させ");
    let with_sa = Form {
        word: &format!("{}さ", element.word),
        ruby: &format!("{}サ", element.ruby),
    };
    let at = if extra_sa && with_sa.is_short_causative(lookup) {
        end
    } else if is_suffix(next, "せ") && Form::of(element).is_short_causative(lookup) {
        end - 'さ'.len_utf8()
    } else {
        return None;
    };
    Some((at..at + 'さ'.len_utf8(), String::new(), Kind::SaIre))
}

/// 二重敬語（「お読みになられる」「おっしゃられる」）の「れる」を除く。尊敬の「なられる」が正しい言い方
/// （「社長になられる」「お元気になられる」）もあるので、「お」「ご」の後が動詞のときだけ直す。
fn double_honorific(
    before: &[DicdataElement],
    element: &DicdataElement,
    rest: &[DicdataElement],
    text: &str,
    offset: usize,
    lookup: Lookup,
) -> Option<Edit> {
    if !rest.first().is_some_and(|next| is_suffix(next, "れ")) {
        return None;
    }
    let stem = element.word.strip_suffix('ら')?;
    let (word, ruby) = (
        format!("{stem}る"),
        format!("{}ル", element.ruby.strip_suffix('ラ')?),
    );
    let verb = Form {
        word: &word,
        ruby: &ruby,
    };
    let special = verb.is_in(&[HONORIFIC], lookup);
    if !special && !(element.word == "なら" && after_honorific_verb(before, lookup)) {
        return None;
    }
    let end = offset + element.word.len();
    let tail = text.get(end..)?;
    let (removed, plain, honorific) = WITHOUT_RERU
        .iter()
        .find(|(reru, _, _)| tail.starts_with(reru))?;
    let ending = if special { honorific } else { plain };
    Some((
        offset + stem.len()..end + removed.len(),
        (*ending).to_string(),
        Kind::DoubleHonorific,
    ))
}

/// `before` が「お＋動詞の連用形＋に」「ご＋サ変名詞＋に」「ご覧に」で終わるか。「お世話になられる」のような
/// 「お＋名詞」は、「世話になる」の尊敬で正しいこともあるので含めない。
fn after_honorific_verb(before: &[DicdataElement], lookup: Lookup) -> bool {
    let Some((particle, before)) = before.split_last() else {
        return false;
    };
    let Some((last, before)) = before.split_last() else {
        return false;
    };
    if particle.word != "に" {
        return false;
    }
    // 「お」が別の語になっていることもある
    let mut forms = vec![(last.word.clone(), last.ruby.clone())];
    if let Some(prefix) = before.last() {
        forms.push((
            format!("{}{}", prefix.word, last.word),
            format!("{}{}", prefix.ruby, last.ruby),
        ));
    }
    forms.iter().any(|(word, ruby)| {
        let whole = Form { word, ruby };
        whole.is_in(&[VERBAL_NOUN], lookup)
            || whole.without_honorific_prefix().is_some_and(|rest| {
                rest.is_continuative(lookup)
                    || ruby.starts_with('ゴ') && rest.is_in(&[SAHEN_NOUN], lookup)
            })
    })
}

fn to_katakana(c: char) -> char {
    match c {
        'ぁ'..='ゖ' => char::from_u32(u32::from(c) + 0x60).unwrap_or(c),
        _ => c,
    }
}
