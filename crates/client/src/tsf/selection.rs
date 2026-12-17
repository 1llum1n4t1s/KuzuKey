//! 再変換する、選択した文字列の読み取り。
//!
//! この DLL は全アプリに読み込まれるので、読めない・扱えないときは「選択なし」にして、キーをアプリに渡す。
//! 文字列は文書の本文なので、ログやエラーに入れない。

use std::{mem::ManuallyDrop, rc::Rc};

use windows::Win32::UI::TextServices::{
    ITfContext, ITfRange, TF_DEFAULT_SELECTION, TF_ES_READ, TF_ES_SYNC, TF_SELECTION,
    TF_TF_MOVESTART, TS_SD_READONLY, TS_SS_TRANSITORY,
};

use crate::engine::client_action::SelectedText;

use super::{edit_session::edit_session, factory::TextServiceFactory};

/// 再変換できる長さの上限（UTF-16 の単位）
const MAX_UNITS: usize = 99;

/// 再変換できる選択なら、その文字列。改行などの制御文字や埋め込みの画像、壊れた UTF-16 を含むものと、
/// 長すぎるものは対象にしない。
fn reconvertible(units: &[u16]) -> Option<SelectedText> {
    if units.is_empty() || units.len() > MAX_UNITS {
        return None;
    }
    let text = String::from_utf16(units).ok()?;
    let excluded =
        |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FFFC}' | '\u{FFFD}');
    (!text.contains(excluded)).then_some(SelectedText(text))
}

/// `range` の全体を読む。`MAX_UNITS` より長いか、1 回で読み切れなければ `None`。
///
/// # Safety
/// `cookie` は、`range` の context への読み取りロックを持つ edit session のものであること。
pub unsafe fn range_units(
    cookie: u32,
    range: &ITfRange,
) -> windows::core::Result<Option<Vec<u16>>> {
    // 上限より 1 多く読んで、長すぎることを見分ける。読んだ分だけ、複製の開始位置が進む
    let rest = range.Clone()?;
    let mut buffer = [0u16; MAX_UNITS + 1];
    let mut length = 0;
    rest.GetText(cookie, TF_TF_MOVESTART, &mut buffer, &mut length)?;
    if !rest.IsEmpty(cookie)?.as_bool() {
        return Ok(None);
    }
    Ok(buffer
        .get(..length as usize)
        .filter(|units| units.len() <= MAX_UNITS)
        .map(<[u16]>::to_vec))
}

impl TextServiceFactory {
    /// 再変換できる選択の文字列。文書は書き換えない。
    pub fn selected_text(&self, context: &ITfContext) -> Option<SelectedText> {
        let tid = self.borrow().ok()?.tid;
        let status = unsafe { context.GetStatus() }.ok()?;
        // 一時的な文書は、書き換えてもアプリの文章に反映されないことがある
        if status.dwStaticFlags & TS_SS_TRANSITORY != 0
            || status.dwDynamicFlags & TS_SD_READONLY != 0
        {
            return None;
        }

        let result = edit_session::<Option<SelectedText>>(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READ,
            Rc::new({
                let context = context.clone();
                move |cookie| unsafe {
                    let mut selections = [TF_SELECTION::default()];
                    let mut fetched = 0;
                    context.GetSelection(
                        cookie,
                        TF_DEFAULT_SELECTION,
                        &mut selections,
                        &mut fetched,
                    )?;
                    // [out] の range の参照はこちらが持つので、取り出して drop で解放する
                    let selected = ManuallyDrop::take(&mut selections[0].range);
                    let Some(range) = selected.filter(|_| fetched > 0) else {
                        return Ok(None);
                    };
                    if range.IsEmpty(cookie)?.as_bool() {
                        return Ok(None);
                    }
                    Ok(range_units(cookie, &range)?.and_then(|units| reconvertible(&units)))
                }
            }),
        );
        match result {
            Ok(selected) => selected.flatten(),
            Err(error) => {
                tracing::warn!("Failed to read the selection: {error:?}");
                None
            }
        }
    }
}
