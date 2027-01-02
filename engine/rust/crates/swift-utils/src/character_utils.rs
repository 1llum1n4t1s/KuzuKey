use crate::character::Character;

const KOGAKI_KANA: [&str; 24] = [
    "ぁ", "ぃ", "ぅ", "ぇ", "ぉ", "ゕ", "ゖ", "っ", "ゃ", "ゅ", "ょ", "ゎ", "ァ", "ィ", "ゥ", "ェ",
    "ォ", "ヵ", "ヶ", "ッ", "ャ", "ュ", "ョ", "ヮ",
];

const DAKUTEN_KANA: [&str; 42] = [
    "ゔ", "が", "ぎ", "ぐ", "げ", "ご", "ざ", "じ", "ず", "ぜ", "ぞ", "だ", "ぢ", "づ", "で", "ど",
    "ば", "び", "ぶ", "べ", "ぼ", "ヴ", "ガ", "ギ", "グ", "ゲ", "ゴ", "ザ", "ジ", "ズ", "ゼ", "ゾ",
    "ダ", "ヂ", "ヅ", "デ", "ド", "バ", "ビ", "ブ", "ベ", "ボ",
];

const HANDAKUTEN_KANA: [&str; 10] = ["ぱ", "ぴ", "ぷ", "ぺ", "ぽ", "パ", "ピ", "プ", "ペ", "ポ"];

const KOGAKI: [(&str, &str); 24] = [
    ("あ", "ぁ"),
    ("い", "ぃ"),
    ("う", "ぅ"),
    ("え", "ぇ"),
    ("お", "ぉ"),
    ("か", "ゕ"),
    ("け", "ゖ"),
    ("つ", "っ"),
    ("や", "ゃ"),
    ("ゆ", "ゅ"),
    ("よ", "ょ"),
    ("わ", "ゎ"),
    ("ア", "ァ"),
    ("イ", "ィ"),
    ("ウ", "ゥ"),
    ("エ", "ェ"),
    ("オ", "ォ"),
    ("カ", "ヵ"),
    ("ケ", "ヶ"),
    ("ツ", "ッ"),
    ("ヤ", "ャ"),
    ("ユ", "ュ"),
    ("ヨ", "ョ"),
    ("ワ", "ヮ"),
];

const OGAKI: [(&str, &str); 24] = [
    ("ぁ", "あ"),
    ("ぃ", "い"),
    ("ぅ", "う"),
    ("ぇ", "え"),
    ("ぉ", "お"),
    ("ゕ", "か"),
    ("ゖ", "け"),
    ("っ", "つ"),
    ("ゃ", "や"),
    ("ゅ", "ゆ"),
    ("ょ", "よ"),
    ("ゎ", "わ"),
    ("ァ", "ア"),
    ("ィ", "イ"),
    ("ゥ", "ウ"),
    ("ェ", "エ"),
    ("ォ", "オ"),
    ("ヵ", "カ"),
    ("ヶ", "ケ"),
    ("ッ", "ツ"),
    ("ャ", "ヤ"),
    ("ュ", "ユ"),
    ("ョ", "ヨ"),
    ("ヮ", "ワ"),
];

const DAKUTEN: [(&str, &str); 42] = [
    ("う", "ゔ"),
    ("か", "が"),
    ("き", "ぎ"),
    ("く", "ぐ"),
    ("け", "げ"),
    ("こ", "ご"),
    ("さ", "ざ"),
    ("し", "じ"),
    ("す", "ず"),
    ("せ", "ぜ"),
    ("そ", "ぞ"),
    ("た", "だ"),
    ("ち", "ぢ"),
    ("つ", "づ"),
    ("て", "で"),
    ("と", "ど"),
    ("は", "ば"),
    ("ひ", "び"),
    ("ふ", "ぶ"),
    ("へ", "べ"),
    ("ほ", "ぼ"),
    ("ウ", "ヴ"),
    ("カ", "ガ"),
    ("キ", "ギ"),
    ("ク", "グ"),
    ("ケ", "ゲ"),
    ("コ", "ゴ"),
    ("サ", "ザ"),
    ("シ", "ジ"),
    ("ス", "ズ"),
    ("セ", "ゼ"),
    ("ソ", "ゾ"),
    ("タ", "ダ"),
    ("チ", "ヂ"),
    ("ツ", "ヅ"),
    ("テ", "デ"),
    ("ト", "ド"),
    ("ハ", "バ"),
    ("ヒ", "ビ"),
    ("フ", "ブ"),
    ("ヘ", "ベ"),
    ("ホ", "ボ"),
];

const MUDAKUTEN: [(&str, &str); 42] = [
    ("ゔ", "う"),
    ("が", "か"),
    ("ぎ", "き"),
    ("ぐ", "く"),
    ("げ", "け"),
    ("ご", "こ"),
    ("ざ", "さ"),
    ("じ", "し"),
    ("ず", "す"),
    ("ぜ", "せ"),
    ("ぞ", "そ"),
    ("だ", "た"),
    ("ぢ", "ち"),
    ("づ", "つ"),
    ("で", "て"),
    ("ど", "と"),
    ("ば", "は"),
    ("び", "ひ"),
    ("ぶ", "ふ"),
    ("べ", "へ"),
    ("ぼ", "ほ"),
    ("ヴ", "ウ"),
    ("ガ", "カ"),
    ("ギ", "キ"),
    ("グ", "ク"),
    ("ゲ", "ケ"),
    ("ゴ", "コ"),
    ("ザ", "サ"),
    ("ジ", "シ"),
    ("ズ", "ス"),
    ("ゼ", "セ"),
    ("ゾ", "ソ"),
    ("ダ", "タ"),
    ("ヂ", "チ"),
    ("ヅ", "ツ"),
    ("デ", "テ"),
    ("ド", "ト"),
    ("バ", "ハ"),
    ("ビ", "ヒ"),
    ("ブ", "フ"),
    ("ベ", "ヘ"),
    ("ボ", "ホ"),
];

const HANDAKUTEN: [(&str, &str); 10] = [
    ("は", "ぱ"),
    ("ひ", "ぴ"),
    ("ふ", "ぷ"),
    ("へ", "ぺ"),
    ("ほ", "ぽ"),
    ("ハ", "パ"),
    ("ヒ", "ピ"),
    ("フ", "プ"),
    ("ヘ", "ペ"),
    ("ホ", "ポ"),
];

const MUHANDAKUTEN: [(&str, &str); 10] = [
    ("ぱ", "は"),
    ("ぴ", "ひ"),
    ("ぷ", "ふ"),
    ("ぺ", "へ"),
    ("ぽ", "ほ"),
    ("パ", "ハ"),
    ("ピ", "ヒ"),
    ("プ", "フ"),
    ("ペ", "ヘ"),
    ("ポ", "ホ"),
];

fn contains(set: &[&str], character: &Character) -> bool {
    let key = character.nfc();
    set.iter().any(|item| *item == key)
}

fn convert(table: &[(&str, &str)], character: &Character) -> Character {
    let key = character.nfc();
    for (from, to) in table {
        if *from == key {
            return Character::new(to).unwrap_or_else(|| character.clone());
        }
    }
    character.clone()
}

pub struct CharacterUtils;

impl CharacterUtils {
    #[must_use]
    pub fn is_kogana(character: &Character) -> bool {
        contains(&KOGAKI_KANA, character)
    }

    #[must_use]
    pub fn kogaki(character: &Character) -> Character {
        convert(&KOGAKI, character)
    }

    #[must_use]
    pub fn ogaki(character: &Character) -> Character {
        convert(&OGAKI, character)
    }

    #[must_use]
    pub fn is_dakuten(character: &Character) -> bool {
        contains(&DAKUTEN_KANA, character)
    }

    #[must_use]
    pub fn dakuten(character: &Character) -> Character {
        convert(&DAKUTEN, character)
    }

    #[must_use]
    pub fn mudakuten(character: &Character) -> Character {
        convert(&MUDAKUTEN, character)
    }

    #[must_use]
    pub fn is_handakuten(character: &Character) -> bool {
        contains(&HANDAKUTEN_KANA, character)
    }

    #[must_use]
    pub fn handakuten(character: &Character) -> Character {
        convert(&HANDAKUTEN, character)
    }

    #[must_use]
    pub fn muhandakuten(character: &Character) -> Character {
        convert(&MUHANDAKUTEN, character)
    }

    #[must_use]
    pub fn request_change(character: &Character) -> String {
        if character.is_lowercase() {
            return character.uppercased();
        }
        if character.is_uppercase() {
            return character.lowercased();
        }

        if contains(&["あ", "い", "え", "お", "や", "ゆ", "よ", "わ"], character) {
            return Self::kogaki(character).into_string();
        }

        if contains(&["ぁ", "ぃ", "ぇ", "ぉ", "ゃ", "ゅ", "ょ", "ゎ"], character) {
            return Self::ogaki(character).into_string();
        }

        if contains(
            &[
                "か", "き", "く", "け", "こ", "さ", "し", "す", "せ", "そ", "た", "ち", "て", "と",
            ],
            character,
        ) {
            return Self::dakuten(character).into_string();
        }

        if contains(
            &[
                "が", "ぎ", "ぐ", "げ", "ご", "ざ", "じ", "ず", "ぜ", "ぞ", "だ", "ぢ", "で", "ど",
            ],
            character,
        ) {
            return Self::mudakuten(character).into_string();
        }

        if contains(&["つ", "う"], character) {
            return Self::kogaki(character).into_string();
        }

        if contains(&["っ", "ぅ"], character) {
            return Self::dakuten(&Self::ogaki(character)).into_string();
        }

        if contains(&["づ", "ゔ"], character) {
            return Self::mudakuten(character).into_string();
        }

        if contains(&["は", "ひ", "ふ", "へ", "ほ"], character) {
            return Self::dakuten(character).into_string();
        }

        if contains(&["ば", "び", "ぶ", "べ", "ぼ"], character) {
            return Self::handakuten(&Self::mudakuten(character)).into_string();
        }

        if contains(&["ぱ", "ぴ", "ぷ", "ぺ", "ぽ"], character) {
            return Self::muhandakuten(character).into_string();
        }

        character.as_str().to_owned()
    }
}
