//! `Sources/KanaKanjiConverterModule/InputManagement/`

pub mod composing_text;
pub mod input_piece;
pub mod input_style;
pub mod input_style_manager;
pub mod input_table;
pub mod input_table_id;
pub mod input_tables;

pub use composing_text::{ComposingCount, ComposingText, InputElement};
pub use input_piece::{InputPiece, Modifier};
pub use input_style::InputStyle;
pub use input_style_manager::InputStyleManager;
pub use input_table::{InputTable, KeyElement, ValueElement};
pub use input_table_id::InputTableID;
