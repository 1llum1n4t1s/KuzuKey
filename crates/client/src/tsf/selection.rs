use std::{mem::ManuallyDrop, rc::Rc};

use anyhow::Context as _;
use windows::{
    core::Interface,
    Win32::UI::{
        TextServices::{
            ITfCompartmentMgr, ITfContext, ITfRange, GUID_COMPARTMENT_KEYBOARD_DISABLED,
            TF_ANCHOR_END, TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_ES_READ, TF_ES_SYNC,
            TF_SELECTION, TF_TF_MOVESTART, TS_SD_INPUTPANEMANUALDISPLAYENABLE, TS_SD_READONLY,
            TS_SS_TRANSITORY,
        },
        WindowsAndMessaging::GetClassNameW,
    },
};

use crate::engine::client_action::SelectedText;

use super::{
    edit_session::edit_session, factory::TextServiceFactory, surrounded_text::is_private_field,
};

const MAX_UNITS: usize = 99;

const MAX_REWRITE_UNITS: usize = shared::rewrite_text::MAX_WEIGHT;

#[derive(Clone, Copy)]
enum Purpose {
    Reconvert,
    Rewrite,
}

impl Purpose {
    fn max_units(self) -> usize {
        match self {
            Self::Reconvert => MAX_UNITS,
            Self::Rewrite => MAX_REWRITE_UNITS,
        }
    }
}

fn readable(units: &[u16], purpose: Purpose) -> Option<SelectedText> {
    if units.is_empty() || units.len() > purpose.max_units() {
        return None;
    }
    let text = String::from_utf16(units).ok()?;
    let excluded =
        |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FFFC}' | '\u{FFFD}');
    let accepted = match purpose {
        Purpose::Reconvert => !text.contains(excluded),
        Purpose::Rewrite => shared::rewrite_text::is_rewritable(&text),
    };
    accepted.then_some(SelectedText(text))
}

/// # Safety
/// `cookie` は、両方の範囲の context への読み取りロックを持つ edit session か、`OnEndEdit` のものであること。
pub(super) unsafe fn same_range(cookie: u32, range: &ITfRange, other: &ITfRange) -> bool {
    range
        .IsEqualStart(cookie, other, TF_ANCHOR_START)
        .and_then(|start| {
            Ok(start.as_bool() && range.IsEqualEnd(cookie, other, TF_ANCHOR_END)?.as_bool())
        })
        .unwrap_or(false)
}

/// # Safety
/// `cookie` は、`range` の context への読み取りロックを持つ edit session のものであること。
pub unsafe fn range_units(
    cookie: u32,
    range: &ITfRange,
    max_units: usize,
) -> windows::core::Result<Option<Vec<u16>>> {
    let rest = range.Clone()?;
    let mut buffer = vec![0u16; max_units.saturating_add(1)];
    let mut length = 0;
    rest.GetText(cookie, TF_TF_MOVESTART, &mut buffer, &mut length)?;
    if !rest.IsEmpty(cookie)?.as_bool() {
        return Ok(None);
    }
    Ok(buffer
        .get(..length as usize)
        .filter(|units| units.len() <= max_units)
        .map(<[u16]>::to_vec))
}

impl TextServiceFactory {
    pub fn selected_text(&self, context: &ITfContext) -> Option<SelectedText> {
        warn_unread(self.read_selection(context, Purpose::Reconvert))
    }

    pub fn selected_text_to_rewrite(&self, context: &ITfContext) -> Option<SelectedText> {
        warn_unread(self.read_selection_to_rewrite(context))
    }

    pub fn read_selection_to_rewrite(
        &self,
        context: &ITfContext,
    ) -> anyhow::Result<Option<SelectedText>> {
        self.read_selection(context, Purpose::Rewrite)
    }

    fn read_selection(
        &self,
        context: &ITfContext,
        purpose: Purpose,
    ) -> anyhow::Result<Option<SelectedText>> {
        let tid = self.borrow()?.tid;
        if !is_writable(context)? {
            return Ok(None);
        }

        let result = edit_session::<Option<SelectedText>>(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READ,
            Rc::new({
                let context = context.clone();
                move |cookie| unsafe {
                    Ok(selection_in(&context, cookie, purpose)?.map(|(_, selected)| selected))
                }
            }),
        )?;
        result.context("The edit session did not run")
    }
}

fn warn_unread(result: anyhow::Result<Option<SelectedText>>) -> Option<SelectedText> {
    result.unwrap_or_else(|error| {
        tracing::warn!("Failed to read the selection: {error:?}");
        None
    })
}

pub(super) fn is_writable(context: &ITfContext) -> windows::core::Result<bool> {
    let status = unsafe { context.GetStatus() }?;
    Ok(status.dwDynamicFlags & TS_SD_READONLY == 0
        && (status.dwStaticFlags & TS_SS_TRANSITORY == 0 || is_chromium(context)))
}

pub(super) fn is_chromium(context: &ITfContext) -> bool {
    let direct = unsafe { context.GetStatus() }.is_ok_and(|status| {
        status.dwStaticFlags & TS_SS_TRANSITORY != 0
            && status.dwDynamicFlags & TS_SD_INPUTPANEMANUALDISPLAYENABLE != 0
    });
    if !direct {
        return false;
    }
    let Ok(window) = (unsafe { context.GetActiveView().and_then(|view| view.GetWnd()) }) else {
        return false;
    };
    let mut buffer = [0u16; 64];
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    let class = buffer.get(..length.max(0) as usize).unwrap_or_default();
    String::from_utf16_lossy(class).starts_with("Chrome_WidgetWin_")
}

/// # Safety
/// `cookie` は、`context` への読み取りロックを持つ edit session のものであること。
unsafe fn is_secret_field(context: &ITfContext, cookie: u32, range: &ITfRange) -> bool {
    is_private_field(context, cookie, range)
        && (!is_chromium(context) || disables_keyboard(context))
}

pub(super) fn disables_keyboard(owner: &impl Interface) -> bool {
    owner
        .cast::<ITfCompartmentMgr>()
        .and_then(|manager| unsafe {
            manager
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED)?
                .GetValue()
        })
        .is_ok_and(|value| i32::try_from(&value).is_ok_and(|value| value != 0))
}

fn loses_lines(context: &ITfContext, selected: &SelectedText) -> bool {
    selected
        .0
        .contains(['\r', '\n', '\u{000B}', '\u{2028}', '\u{2029}'])
        && is_chromium(context)
}

/// # Safety
/// `cookie` は、`context` への読み取りロックを持つ edit session のものであること。
unsafe fn selection_in(
    context: &ITfContext,
    cookie: u32,
    purpose: Purpose,
) -> windows::core::Result<Option<(ITfRange, SelectedText)>> {
    let Some(range) = current_selection(context, cookie)? else {
        return Ok(None);
    };
    if range.IsEmpty(cookie)?.as_bool()
        || (matches!(purpose, Purpose::Rewrite) && is_secret_field(context, cookie, &range))
    {
        return Ok(None);
    }
    Ok(range_units(cookie, &range, purpose.max_units())?
        .and_then(|units| readable(&units, purpose))
        .filter(|selected| !loses_lines(context, selected))
        .map(|selected| (range, selected)))
}

/// # Safety
/// `cookie` は、`context` への読み取りロックを持つ edit session のものであること。
pub(super) unsafe fn selection_to_rewrite(
    context: &ITfContext,
    cookie: u32,
) -> windows::core::Result<Option<(ITfRange, SelectedText)>> {
    selection_in(context, cookie, Purpose::Rewrite)
}

/// # Safety
/// `cookie` は、`context` への読み取りロックを持つ edit session か、`OnEndEdit` のものであること。
pub(super) unsafe fn current_selection(
    context: &ITfContext,
    cookie: u32,
) -> windows::core::Result<Option<ITfRange>> {
    let mut selections = [TF_SELECTION::default()];
    let mut fetched = 0;
    context.GetSelection(cookie, TF_DEFAULT_SELECTION, &mut selections, &mut fetched)?;
    let selected = ManuallyDrop::take(&mut selections[0].range);
    Ok(selected.filter(|_| fetched > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, purpose: Purpose) -> Option<String> {
        let units: Vec<u16> = text.encode_utf16().collect();
        readable(&units, purpose).map(|selected| selected.0)
    }

    #[test]
    fn only_rewriting_reads_line_breaks() {
        for text in ["一\r二", "一\n二", "一\r\n二", "一\u{000B}二"] {
            assert_eq!(read(text, Purpose::Rewrite).as_deref(), Some(text));
            assert_eq!(read(text, Purpose::Reconvert), None);
        }
        for text in ["一\u{0007}二", "一\u{FFFC}二"] {
            assert_eq!(read(text, Purpose::Rewrite), None);
            assert_eq!(read(text, Purpose::Reconvert), None);
        }
    }
}
