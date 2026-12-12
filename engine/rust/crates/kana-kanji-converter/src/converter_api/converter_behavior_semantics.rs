//! `ConverterAPI/ConverterBehaviorSemantics.swift`

/// `ConverterBehaviorSemantics.ReplacementTarget`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplacementTarget {
    Emoji,
}

/// `enum ConverterBehaviorSemantics`
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConverterBehaviorSemantics {
    /// 標準的な日本語入力のように、変換する候補を選ぶパターン
    Conversion,
    /// iOSの英語入力のように、確定は不要だが、左右の文字列の置き換え候補が出てくるパターン
    Replacement(Vec<ReplacementTarget>),
}
