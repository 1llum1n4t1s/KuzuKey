// reference to the original code:
// https://github.com/google/mozc/blob/master/src/win32/tip/tip_surrounding_text.cc

use std::{cell::Cell, mem::ManuallyDrop, rc::Rc};

use anyhow::Result;
use windows::{
    core::{IUnknown, Interface},
    Win32::{
        System::Com::CoTaskMemFree,
        UI::TextServices::{
            ITfCompartmentMgr, ITfContext, ITfDocumentMgr, ITfInputScope, ITfRange, InputScope,
            GUID_COMPARTMENT_TRANSITORYEXTENSION_PARENT, GUID_PROP_INPUTSCOPE, IS_ALPHANUMERIC_PIN,
            IS_ALPHANUMERIC_PIN_SET, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_PASSWORD, IS_PRIVATE,
            TF_ANCHOR_END, TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_ES_READ, TF_ES_SYNC,
            TF_HALTCOND, TF_HF_OBJECT, TF_SELECTION, TF_TF_MOVESTART, TS_SS_TRANSITORY,
        },
    },
};

use crate::engine::{ipc_service::is_timeout, state::IMEState};

use super::{edit_session::edit_session, factory::TextServiceFactory};

/// 入力を履歴にも学習にも残さない欄の種類
const PRIVATE_SCOPES: [InputScope; 6] = [
    IS_PASSWORD,
    IS_PRIVATE,
    IS_NUMERIC_PASSWORD,
    IS_NUMERIC_PIN,
    IS_ALPHANUMERIC_PIN,
    IS_ALPHANUMERIC_PIN_SET,
];

/// `range` の欄がパスワードなどか。欄の種類を読めなければ、普通の欄とみなす。
pub(super) unsafe fn is_private_field(context: &ITfContext, cookie: u32, range: &ITfRange) -> bool {
    let read = || -> windows::core::Result<bool> {
        let property = context.GetAppProperty(&GUID_PROP_INPUTSCOPE)?;
        let value = property.GetValue(cookie, range)?;
        let scopes = IUnknown::try_from(&value)?.cast::<ITfInputScope>()?;
        let mut list: *mut InputScope = std::ptr::null_mut();
        let mut count = 0;
        scopes.GetInputScopes(&mut list, &mut count)?;
        if list.is_null() {
            return Ok(false);
        }
        // 配列は呼び出し側が解放する
        let private = std::slice::from_raw_parts(list, count as usize)
            .iter()
            .any(|scope| PRIVATE_SCOPES.contains(scope));
        CoTaskMemFree(Some(list.cast()));
        Ok(private)
    };
    read().unwrap_or(false)
}

/// server に送る (後ろの文, 私的な欄か)。`saved` は入力中に保存してある値（入力中でなければ `None`）。
fn context_to_send(
    saved: Option<&(String, bool)>,
    read_following: String,
    read_private: bool,
) -> (String, bool) {
    match saved {
        // 途中で読み取りに失敗しても、私的な欄の印と後ろの文を失わない
        Some((following, private)) => (following.clone(), read_private || *private),
        None => (read_following, read_private),
    }
}

/// 文章の切れ端を読む。切り口で割れたサロゲートは捨てる。
fn decode_surrounding(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .filter_map(Result::ok)
        .collect()
}

impl TextServiceFactory {
    fn to_parent_document_if_exists(
        &self,
        document_manager: Option<ITfDocumentMgr>,
    ) -> Result<ITfDocumentMgr> {
        let document_manager = match document_manager {
            Some(doc_mgr) => doc_mgr,
            None => return Err(anyhow::anyhow!("Document manager is null")),
        };

        unsafe {
            // Get top context
            let context = match document_manager.GetTop() {
                Ok(ctx) => ctx,
                Err(_) => return Ok(document_manager),
            };

            // Get status
            let status = match context.GetStatus() {
                Ok(s) => s,
                Err(_) => return Ok(document_manager),
            };

            // Check if context is transitory
            if (status.dwStaticFlags & TS_SS_TRANSITORY) != TS_SS_TRANSITORY {
                return Ok(document_manager);
            }

            // Get compartment manager
            let compartment_mgr = match document_manager.cast::<ITfCompartmentMgr>() {
                Ok(mgr) => mgr,
                Err(_) => return Ok(document_manager),
            };

            // Get compartment
            let compartment = match compartment_mgr
                .GetCompartment(&GUID_COMPARTMENT_TRANSITORYEXTENSION_PARENT)
            {
                Ok(comp) => comp,
                Err(_) => return Ok(document_manager),
            };

            // Get value
            let variant = match compartment.GetValue() {
                Ok(var) => var,
                Err(_) => return Ok(document_manager),
            };

            // Use a cloned IUnknown from VARIANT to avoid invalid reference-count handling.
            // If this is not VT_UNKNOWN (or null), treat it as "parent not available".
            let variant_unk = match IUnknown::try_from(&variant) {
                Ok(unk) => unk,
                Err(_) => return Ok(document_manager),
            };

            match variant_unk.cast::<ITfDocumentMgr>() {
                Ok(parent_doc_mgr) => Ok(parent_doc_mgr),
                Err(_) => Ok(document_manager),
            }
        }
    }

    fn to_parent_context_if_exists(&self, context: Option<ITfContext>) -> Result<ITfContext> {
        let context = match context {
            Some(ctx) => ctx,
            None => return Err(anyhow::anyhow!("Context is null")),
        };

        unsafe {
            // Get document manager
            let document_mgr = match context.GetDocumentMgr() {
                Ok(doc_mgr) => doc_mgr,
                Err(_) => return Ok(context),
            };

            // Get parent document
            let parent_doc_mgr = self.to_parent_document_if_exists(Some(document_mgr))?;

            // Get top context from parent document
            let parent_context = match parent_doc_mgr.GetTop() {
                Ok(ctx) => ctx,
                Err(_) => return Ok(context),
            };

            Ok(parent_context)
        }
    }

    pub fn update_context(&self) -> Result<()> {
        let result: Result<()> = (|| unsafe {
            let text_service = self.borrow()?;

            let context = text_service.context::<ITfContext>()?;
            let parent_context = self.to_parent_context_if_exists(Some(context))?;
            let private_input = Rc::new(Cell::new(false));

            let surrounding = edit_session::<(String, String)>(
                text_service.tid,
                parent_context.clone(),
                TF_ES_SYNC | TF_ES_READ,
                Rc::new({
                    let composition = text_service.borrow_composition()?;
                    // 入力中は選択が入力中の文字列の中にあるので、後ろの文は読まない
                    let composing = composition.tip_composition.is_some();
                    let preview_count = if composing { composition.caret } else { 0 };
                    drop(composition);

                    // 文章を読めない欄でも分かるように、欄の種類は別に受け取る
                    let private_input = Rc::clone(&private_input);
                    move |cookie| {
                        // 2. Get the selection from the parent context.
                        let mut pselection: [TF_SELECTION; 1] = [TF_SELECTION::default()];
                        let mut pfetched = 0;
                        parent_context.GetSelection(
                            cookie,
                            TF_DEFAULT_SELECTION,
                            &mut pselection,
                            &mut pfetched,
                        )?;

                        // [out] の range の参照はこちらが持つので、取り出して drop で解放する
                        let selected = ManuallyDrop::take(&mut pselection[0].range);

                        if pfetched == 0 {
                            return Ok(Default::default());
                        }

                        let range = match selected {
                            Some(range) => range.Clone()?,
                            None => return Ok(Default::default()),
                        };

                        private_input.set(is_private_field(&parent_context, cookie, &range));

                        let following = if composing {
                            String::new()
                        } else {
                            // 読めないアプリでも、前の文は使う
                            (|| -> windows::core::Result<String> {
                                let following_range = range.Clone()?;
                                following_range.Collapse(cookie, TF_ANCHOR_END)?;
                                let mut shifted = 0;
                                following_range.ShiftEnd(
                                    cookie,
                                    30,
                                    &mut shifted,
                                    &TF_HALTCOND {
                                        pHaltRange: ManuallyDrop::new(None),
                                        aHaltPos: TF_ANCHOR_START,
                                        dwFlags: TF_HF_OBJECT,
                                    },
                                )?;
                                let mut text = [0u16; 64];
                                let mut length = 0;
                                following_range.GetText(
                                    cookie,
                                    TF_TF_MOVESTART,
                                    &mut text,
                                    &mut length,
                                )?;
                                Ok(decode_surrounding(
                                    text.get(..length as usize).unwrap_or(&text),
                                ))
                            })()
                            .unwrap_or_default()
                        };

                        let mut preceding_range_shifted = 0;

                        let halt_cond = TF_HALTCOND {
                            pHaltRange: ManuallyDrop::new(None),
                            aHaltPos: TF_ANCHOR_START,
                            dwFlags: TF_HF_OBJECT,
                        };

                        let preceding_range = range.Clone()?;
                        preceding_range.Collapse(cookie, TF_ANCHOR_START)?;
                        // 先に終端を入力の先頭へ畳む（始端も一緒に動く）。後で畳むと、入力の分だけ短くなる
                        preceding_range.ShiftEnd(
                            cookie,
                            -preview_count,
                            &mut preceding_range_shifted,
                            &halt_cond,
                        )?;

                        preceding_range.ShiftStart(
                            cookie,
                            -30,
                            &mut preceding_range_shifted,
                            &halt_cond,
                        )?;

                        let mut pchtext = [0u16; 64];
                        let mut pcch = 0;
                        preceding_range.GetText(
                            cookie,
                            TF_TF_MOVESTART,
                            &mut pchtext,
                            &mut pcch,
                        )?;

                        let preceding =
                            decode_surrounding(pchtext.get(..pcch as usize).unwrap_or(&pchtext));
                        Ok((preceding, following))
                    }
                }),
            );
            // 読めないときも空で送る。送らないと、server は前に読んだ別の場所の文章を使い続ける
            let (preceding_text, following_text) = match surrounding {
                Ok(surrounding) => surrounding.unwrap_or_default(),
                Err(error) => {
                    tracing::warn!("Failed to read the surrounding text: {error:?}");
                    Default::default()
                }
            };
            let (following_text, private_input) = {
                let mut composition = text_service.borrow_mut_composition()?;
                let saved = composition
                    .tip_composition
                    .is_some()
                    .then(|| (composition.following.clone(), composition.private_input));
                let (following, private) =
                    context_to_send(saved.as_ref(), following_text, private_input.get());
                composition.following = following.clone();
                composition.private_input = private;
                (following, private)
            };

            let Some(mut ipc_service) = IMEState::get()?.ipc_service.clone() else {
                return Ok(());
            };

            ipc_service.set_context(preceding_text, following_text, private_input)?;

            Ok(())
        })();

        if let Err(error) = result {
            // 期限切れは呼び出し元の後始末に回す。続けて server を呼ぶと、待ちが重なる
            if is_timeout(&error) {
                return Err(error);
            }
            tracing::warn!("Failed to update surrounded text context: {error:?}");
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_field_kind_and_the_following_text_during_an_input() {
        let text = |value: &str| value.to_string();
        // 入力中は、後ろの文を書き換えず、読めなくなっても私的な欄の印を落とさない
        let saved = (text("後ろ"), true);
        assert_eq!(
            context_to_send(Some(&saved), String::new(), false),
            (text("後ろ"), true)
        );
        let saved = (text("後ろ"), false);
        assert_eq!(
            context_to_send(Some(&saved), String::new(), true),
            (text("後ろ"), true)
        );
        // 入力中でなければ、読めた値で置き換える
        assert_eq!(
            context_to_send(None, text("次"), false),
            (text("次"), false)
        );
    }

    #[test]
    fn drops_surrogates_split_at_the_cut() {
        let units: Vec<u16> = "𠮷a𠮷".encode_utf16().collect();
        assert_eq!(decode_surrounding(&units), "𠮷a𠮷");
        // 先頭の下位だけ、末尾の上位だけ
        assert_eq!(
            decode_surrounding(units.get(1..).unwrap_or_default()),
            "a𠮷"
        );
        assert_eq!(
            decode_surrounding(units.get(..4).unwrap_or_default()),
            "𠮷a"
        );
        assert_eq!(decode_surrounding(&[]), "");
    }
}
