//! `InputManagement/InputStyle.swift`

use super::input_table_id::InputTableID;

/// `InputStyle`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputStyle {
    /// 入力された文字を直接入力するスタイル
    Direct,
    /// ローマ字日本語入力とするスタイル
    Roman2Kana,
    /// カスタムローマ字かな変換テーブルなど、任意のマッピングを管理
    Mapped(InputTableID),
}

impl InputStyle {
    /// `InputStyle.frozen`（`.mapped(id: .empty)`）
    #[must_use]
    pub const fn frozen() -> Self {
        Self::Mapped(InputTableID::Empty)
    }
}
