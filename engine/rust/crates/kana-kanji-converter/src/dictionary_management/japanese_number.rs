//! `DictionaryManagement/JapaneseNumber.swift`: 読み（カタカナ）から漢数字・算用数字を作る。

use swift_utils::characters;

use super::dicdata_store::DicdataStore;
use super::entry::{CIDData, DicdataElement, DicdataElementMetadata, MIDData};

/// `private enum JapaneseNumber`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JapaneseNumber {
    Ichi,
    Ni,
    San,
    Yon,
    Go,
    Roku,
    Nana,
    Hachi,
    Kyuu,
    Rei,
    Juu,
    Hyaku,
    Sen,
    Man,
    Oku,
    Chou,
    Owari,
    Error,
}

impl JapaneseNumber {
    fn is_number(self) -> bool {
        matches!(
            self,
            Self::Ichi
                | Self::Ni
                | Self::San
                | Self::Yon
                | Self::Go
                | Self::Roku
                | Self::Nana
                | Self::Hachi
                | Self::Kyuu
                | Self::Rei
                | Self::Owari
        )
    }

    fn is_not_number(self) -> bool {
        matches!(
            self,
            Self::Juu
                | Self::Hyaku
                | Self::Sen
                | Self::Man
                | Self::Oku
                | Self::Chou
                | Self::Error
                | Self::Owari
        )
    }

    fn to_roman(self) -> &'static str {
        match self {
            Self::Ichi => "1",
            Self::Ni => "2",
            Self::San => "3",
            Self::Yon => "4",
            Self::Go => "5",
            Self::Roku => "6",
            Self::Nana => "7",
            Self::Hachi => "8",
            Self::Kyuu => "9",
            Self::Rei => "0",
            _ => "",
        }
    }

    fn max_digit(self) -> Option<usize> {
        match self {
            Self::Owari => Some(1),
            Self::Man => Some(2),
            Self::Oku => Some(3),
            Self::Chou => Some(4),
            _ => None,
        }
    }

    fn to_kanji(self) -> &'static str {
        match self {
            Self::Ichi => "一",
            Self::Ni => "二",
            Self::San => "三",
            Self::Yon => "四",
            Self::Go => "五",
            Self::Roku => "六",
            Self::Nana => "七",
            Self::Hachi => "八",
            Self::Kyuu => "九",
            Self::Rei => "〇",
            Self::Juu => "十",
            Self::Hyaku => "百",
            Self::Sen => "千",
            Self::Man => "万",
            Self::Oku => "億",
            Self::Chou => "兆",
            Self::Owari | Self::Error => "",
        }
    }
}

/// `private enum Number`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number {
    Zero,
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
}

impl Number {
    fn character(self) -> char {
        match self {
            Self::Zero => '0',
            Self::One => '1',
            Self::Two => '2',
            Self::Three => '3',
            Self::Four => '4',
            Self::Five => '5',
            Self::Six => '6',
            Self::Seven => '7',
            Self::Eight => '8',
            Self::Nine => '9',
        }
    }
}

type Stack = (Number, Number, Number, Number);

const ZERO_STACK: Stack = (Number::Zero, Number::Zero, Number::Zero, Number::Zero);

/// スカラー値を 1 つずつ読む（`lookahead` つき）。
struct Scalars {
    items: Vec<char>,
    position: usize,
}

impl Scalars {
    fn lookahead(&self) -> Option<char> {
        self.items.get(self.position).copied()
    }

    fn next(&mut self) -> Option<char> {
        let value = self.lookahead();
        if value.is_some() {
            self.position += 1;
        }
        value
    }
}

/// `parseLiteral(input:)`
fn parse_literal(input: &str) -> Vec<JapaneseNumber> {
    use JapaneseNumber as J;
    let mut scalars = Scalars {
        items: input.chars().collect(),
        position: 0,
    };
    let mut tokens: Vec<J> = Vec::new();
    while let Some(u0) = scalars.next() {
        match u0 {
            'イ' => match scalars.next() {
                Some('チ' | 'ッ') => tokens.push(J::Ichi),
                _ => {
                    tokens.push(J::Error);
                    return tokens;
                }
            },
            'オ' => {
                if scalars.next() == Some('ク') {
                    tokens.push(J::Oku);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'キ' => {
                if scalars.next() == Some('ュ') && scalars.next() == Some('ウ') {
                    tokens.push(J::Kyuu);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'ク' => tokens.push(J::Kyuu),
            'ゴ' => tokens.push(J::Go),
            'サ' => {
                if scalars.next() == Some('ン') {
                    tokens.push(J::San);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'シ' => {
                if scalars.lookahead() == Some('チ') {
                    let _ = scalars.next();
                    tokens.push(J::Nana);
                } else {
                    // 「シ」だけで四。後続文字は次のループで処理する。
                    tokens.push(J::Yon);
                }
            }
            'ジ' => {
                if scalars.next() == Some('ュ') && matches!(scalars.next(), Some('ウ' | 'ッ')) {
                    tokens.push(J::Juu);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'セ' => {
                if scalars.next() == Some('ン') {
                    tokens.push(J::Sen);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'ゼ' => match scalars.next() {
                Some('ロ') => tokens.push(J::Rei),
                Some('ン') => tokens.push(J::Sen),
                _ => {
                    tokens.push(J::Error);
                    return tokens;
                }
            },
            'チ' => {
                if scalars.next() == Some('ョ') && scalars.next() == Some('ウ') {
                    tokens.push(J::Chou);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'ナ' => {
                if scalars.next() == Some('ナ') {
                    tokens.push(J::Nana);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'ニ' => tokens.push(J::Ni),
            'ハ' => match scalars.next() {
                Some('チ' | 'ッ') => tokens.push(J::Hachi),
                _ => {
                    tokens.push(J::Error);
                    return tokens;
                }
            },
            'ヒ' | 'ビ' | 'ピ' => {
                if scalars.next() == Some('ャ') && scalars.next() == Some('ク') {
                    tokens.push(J::Hyaku);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'マ' => match scalars.next() {
                Some('ン') => tokens.push(J::Man),
                Some('ル') => tokens.push(J::Rei),
                _ => {
                    tokens.push(J::Error);
                    return tokens;
                }
            },
            'ヨ' => {
                if scalars.next() == Some('ン') {
                    tokens.push(J::Yon);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'レ' => {
                if scalars.next() == Some('イ') {
                    tokens.push(J::Rei);
                } else {
                    tokens.push(J::Error);
                    return tokens;
                }
            }
            'ロ' => match scalars.next() {
                Some('ク' | 'ッ') => tokens.push(J::Roku),
                _ => {
                    tokens.push(J::Error);
                    return tokens;
                }
            },
            _ => {
                tokens.push(J::Error);
                return tokens;
            }
        }
    }
    tokens.push(J::Owari);
    tokens
}

/// `parseTokens(tokens:)`
fn parse_tokens(tokens: &[JapaneseNumber]) -> Vec<Stack> {
    use JapaneseNumber as J;
    let mut max_digits: Option<usize> = None;
    let mut result: Vec<Stack> = Vec::new();
    let mut stack: Stack = ZERO_STACK;
    let mut curnum: Option<Number> = None;
    for &token in tokens {
        match token {
            J::Ichi
            | J::Ni
            | J::San
            | J::Yon
            | J::Go
            | J::Roku
            | J::Nana
            | J::Hachi
            | J::Kyuu
            | J::Rei => {
                if curnum.is_some() {
                    return Vec::new();
                }
                curnum = Some(match token {
                    J::Ichi => Number::One,
                    J::Ni => Number::Two,
                    J::San => Number::Three,
                    J::Yon => Number::Four,
                    J::Go => Number::Five,
                    J::Roku => Number::Six,
                    J::Nana => Number::Seven,
                    J::Hachi => Number::Eight,
                    J::Kyuu => Number::Nine,
                    _ => Number::Zero,
                });
            }
            J::Juu => {
                stack.2 = curnum.unwrap_or(Number::One);
                curnum = None;
            }
            J::Hyaku => {
                stack.1 = curnum.unwrap_or(Number::One);
                curnum = None;
            }
            J::Sen => {
                stack.0 = curnum.unwrap_or(Number::One);
                curnum = None;
            }
            J::Owari | J::Man | J::Oku | J::Chou => {
                stack.3 = curnum.unwrap_or(Number::Zero);
                // `.おわり`・`.まん`・`.おく`・`.ちょう` は必ず `maxDigit` を持つ。
                let token_digit = token.max_digit().unwrap_or(0);
                if let Some(max_digit) = max_digits {
                    if max_digit <= token_digit {
                        return Vec::new();
                    }
                    if let Some(slot) = result.get_mut(max_digit - token_digit) {
                        *slot = stack;
                    }
                } else {
                    max_digits = Some(token_digit);
                    result = vec![ZERO_STACK; token_digit];
                    if let Some(first) = result.first_mut() {
                        *first = stack;
                    }
                }
                curnum = None;
                stack = ZERO_STACK;
            }
            J::Error => {}
        }
    }
    result
}

impl DicdataStore {
    /// `getJapaneseNumberDicdata(head:)`
    #[must_use]
    pub fn get_japanese_number_dicdata(&self, head: &str) -> Vec<DicdataElement> {
        let tokens = parse_literal(head);

        if !tokens.iter().all(|&token| token != JapaneseNumber::Error) {
            return Vec::new();
        }
        let kanji: String = tokens.iter().map(|token| token.to_kanji()).collect();

        let roman: String = if tokens.iter().all(|token| token.is_number()) {
            tokens.iter().map(|token| token.to_roman()).collect()
        } else if tokens.iter().all(|token| token.is_not_number()) {
            return Vec::new();
        } else {
            let result = parse_tokens(&tokens);
            if result.is_empty() {
                return Vec::new();
            }
            let mut chars: Vec<char> = Vec::new();
            for stack in result {
                if chars.is_empty() {
                    if stack.0 != Number::Zero {
                        chars.extend([
                            stack.0.character(),
                            stack.1.character(),
                            stack.2.character(),
                            stack.3.character(),
                        ]);
                    } else if stack.1 != Number::Zero {
                        chars.extend([
                            stack.1.character(),
                            stack.2.character(),
                            stack.3.character(),
                        ]);
                    } else if stack.2 != Number::Zero {
                        chars.extend([stack.2.character(), stack.3.character()]);
                    } else if stack.3 != Number::Zero {
                        chars.push(stack.3.character());
                    } else {
                        return Vec::new();
                    }
                } else {
                    chars.extend([
                        stack.0.character(),
                        stack.1.character(),
                        stack.2.character(),
                        stack.3.character(),
                    ]);
                }
            }
            chars.into_iter().collect()
        };
        let head_count = characters(head).len();
        let roman_count = characters(&roman).len();
        // `-17 + PValue(head.count) / 3` と `-16 + 4 / PValue(roman.count)`（PValue は f32）
        let (head_value, roman_value) = (
            -17.0_f32 + head_count as f32 / 3.0,
            -16.0_f32 + 4.0 / roman_count as f32,
        );
        vec![
            DicdataElement::with_cid(
                kanji,
                head,
                CIDData::数.cid(),
                MIDData::数.mid(),
                head_value,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
            DicdataElement::with_cid(
                roman,
                head,
                CIDData::数.cid(),
                MIDData::数.mid(),
                roman_value,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
        ]
    }
}
