#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplacementTarget {
    Emoji,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConverterBehaviorSemantics {
    Conversion,
    Replacement(Vec<ReplacementTarget>),
}
