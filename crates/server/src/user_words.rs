use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use shared::user_dictionary::{UserDictionary, UserWord};
use swift_utils::StringUtils;

const VALUE: f32 = -5.0;

fn element(word: &UserWord, cid: CIDData, mid: MIDData) -> DicdataElement {
    DicdataElement::with_cid(
        word.word.clone(),
        word.reading.to_katakana(),
        cid.cid(),
        mid.mid(),
        VALUE,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

pub fn elements(dictionary: &UserDictionary) -> (Vec<DicdataElement>, Vec<DicdataElement>) {
    let mut words = Vec::new();
    let mut shortcuts = Vec::new();
    for word in &dictionary.entries {
        match word.pos.as_str() {
            "short-reading" => shortcuts.push(element(word, CIDData::固有名詞, MIDData::一般)),
            "proper-noun" => words.push(element(word, CIDData::固有名詞, MIDData::一般)),
            "person" => words.push(element(word, CIDData::人名一般, MIDData::一般)),
            "surname" => words.push(element(word, CIDData::人名姓, MIDData::人名姓)),
            "given-name" => words.push(element(word, CIDData::人名名, MIDData::人名名)),
            "place" => words.push(element(word, CIDData::地名一般, MIDData::一般)),
            "organization" => words.push(element(word, CIDData::固有名詞組織, MIDData::組織)),
            _ => words.push(element(word, CIDData::一般名詞, MIDData::一般)),
        }
    }
    (words, shortcuts)
}
