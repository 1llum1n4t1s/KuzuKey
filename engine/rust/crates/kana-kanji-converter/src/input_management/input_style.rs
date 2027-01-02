use super::input_table_id::InputTableID;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputStyle {
    Direct,
    Roman2Kana,
    Mapped(InputTableID),
}

impl InputStyle {
    #[must_use]
    pub const fn frozen() -> Self {
        Self::Mapped(InputTableID::Empty)
    }
}
