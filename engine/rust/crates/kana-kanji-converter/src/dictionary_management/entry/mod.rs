//! `DictionaryManagement/Entry/`: 辞書項目（`DicdataElement`）と、よく使う品詞・意味 ID。

mod cid_data;
mod dicdata_element;
mod mid_data;
mod mozc_cids;

pub use cid_data::CIDData;
pub use dicdata_element::{DicdataElement, DicdataElementMetadata};
pub use mid_data::MIDData;
