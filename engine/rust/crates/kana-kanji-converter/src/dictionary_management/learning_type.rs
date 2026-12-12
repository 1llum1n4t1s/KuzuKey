//! `DictionaryManagement/LearningType.swift`

/// `enum LearningType`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LearningType {
    /// 学習情報は変換結果(output)に反映され、学習情報は更新(input)されます
    InputAndOutput,
    /// 学習情報は変換結果(output)に反映されるのみで、学習情報は更新されません
    OnlyOutput,
    /// 学習情報は一切用いません
    Nothing,
}

impl LearningType {
    /// `needUpdateMemory`
    #[must_use]
    pub fn need_update_memory(self) -> bool {
        self == Self::InputAndOutput
    }

    /// `needUsingMemory`
    #[must_use]
    pub fn need_using_memory(self) -> bool {
        self != Self::Nothing
    }
}
