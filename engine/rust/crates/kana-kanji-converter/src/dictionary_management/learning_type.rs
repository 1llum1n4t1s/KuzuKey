#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LearningType {
    InputAndOutput,
    OnlyOutput,
    Nothing,
}

impl LearningType {
    #[must_use]
    pub fn need_update_memory(self) -> bool {
        self == Self::InputAndOutput
    }

    #[must_use]
    pub fn need_using_memory(self) -> bool {
        self != Self::Nothing
    }
}
