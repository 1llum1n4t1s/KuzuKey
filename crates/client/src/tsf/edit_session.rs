use macros::anyhow;
use windows::{
    core::{implement, ComObject, IUnknown, Interface as _, GUID},
    Win32::{
        Foundation::{E_FAIL, RECT},
        System::Variant::VARIANT,
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::GetFocus,
            TextServices::{
                ITfComposition, ITfCompositionSink, ITfContext, ITfContextComposition,
                ITfContextView, ITfEditSession, ITfEditSession_Impl, ITfInsertAtSelection,
                ITfRange, GUID_PROP_ATTRIBUTE, TF_AE_NONE, TF_ANCHOR_END, TF_ANCHOR_START,
                TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_DEFAULT_SELECTION, TF_ES_ASYNCDONTCARE,
                TF_ES_READ, TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION,
                TF_SELECTIONSTYLE, TF_S_ASYNC,
            },
            WindowsAndMessaging::GetWindowRect,
        },
    },
};

use std::{cell::Cell, mem::ManuallyDrop, rc::Rc, time::Instant};

use anyhow::{Context as _, Result};
use shared::rewrite_text::is_break;

use crate::{
    engine::{
        client_action::ClientAction,
        composition::{warn_on_error, CompositionState},
        state::IMEState,
    },
    extension::StringExt as _,
    globals::{
        GUID_DISPLAY_ATTRIBUTE, GUID_DISPLAY_ATTRIBUTE_CONVERTED, GUID_DISPLAY_ATTRIBUTE_TARGET,
    },
};

use super::{
    factory::TextServiceFactory,
    selection::{current_selection, is_chromium, range_units, same_range},
    thread_bound::ThreadBound,
};

#[implement(ITfEditSession, Agile = false)]
struct EditSession<T: 'static> {
    state: ThreadBound<EditState<T>>,
}

struct EditState<T> {
    callback: Rc<dyn Fn(u32) -> anyhow::Result<T>>,
    result: Cell<Option<T>>,
}

pub fn edit_session<T: 'static>(
    client_id: u32,
    context: ITfContext,
    flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    callback: Rc<dyn Fn(u32) -> anyhow::Result<T>>,
) -> Result<Option<T>> {
    let object = ComObject::new(EditSession {
        state: ThreadBound::new(EditState {
            callback,
            result: Cell::new(None),
        }),
    });
    let session: ITfEditSession = object.to_interface();

    let session_result = unsafe { context.RequestEditSession(client_id, &session, flags) }?;
    if session_result == TF_S_ASYNC {
        tracing::debug!("Edit session was queued");
    } else if session_result.is_err() {
        tracing::warn!("Edit session failed: {session_result:?}");
    }

    Ok(object.state.get()?.result.take())
}

/// # Safety
/// `cookie` は、`context` への書き込みロックを持つ edit session のものであること。
unsafe fn set_selection(
    context: &ITfContext,
    cookie: u32,
    range: ITfRange,
) -> windows::core::Result<()> {
    let mut selection = TF_SELECTION {
        range: ManuallyDrop::new(Some(range)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            fInterimChar: false.into(),
        },
    };
    let result = context.SetSelection(cookie, std::slice::from_ref(&selection));
    ManuallyDrop::drop(&mut selection.range);
    result
}

/// 書き換える前に選択されているはずのもの。
struct Replacing<'a> {
    original: &'a str,
    /// `original` の末尾から、置き換えずに残す長さ（UTF-16）
    keep: usize,
    /// 選択がこの範囲のままであること
    target: Option<ITfRange>,
}

/// 末尾に続く改行。段落記号を守り、全選択で空の段落が増えないように、置き換えの範囲から外す。
fn trailing_breaks(text: &str) -> &str {
    let body = text.trim_end_matches(is_break);
    text.get(body.len()..).unwrap_or_default()
}

/// `original` を `text` に置き換えるときに書く文字列と、残す長さ（UTF-16）。末尾の改行が違えば `None`。
fn body_to_write<'a>(original: &str, text: &'a str) -> Option<(&'a str, usize)> {
    let tail = trailing_breaks(original);
    (trailing_breaks(text) == tail)
        .then(|| text.strip_suffix(tail))
        .flatten()
        .map(|body| (body, tail.encode_utf16().count()))
}

/// 入力中の文字列を書き（`write`）、確定分を composition から外し（`detach`）、表示属性・カーソル・選択を
/// 整える（`decorate`）。戻り値が `true` なら、呼び出し側は入力を終える。
///
/// 確定分が無ければ、`write` の失敗だけを返す。整える失敗を返すと、composition を始める書き込みでは
/// 文字が文書に残ったままアプリが同じキーを処理して、二重になる。
/// 確定分（`has_committed`）を外せないまま入力を続けると、次の書き込みが確定分を消すので、入力を終える。
fn write_stages(
    has_committed: bool,
    write: impl FnOnce() -> windows::core::Result<()>,
    detach: impl FnOnce() -> windows::core::Result<()>,
    decorate: impl FnOnce() -> windows::core::Result<()>,
) -> windows::core::Result<bool> {
    let written = write();
    if has_committed {
        if let Err(error) = written.and_then(|()| detach()) {
            tracing::warn!("Failed to take the committed text out: {error:?}");
            return Ok(true);
        }
    } else {
        written?;
    }
    warn_on_error("decorate the composition", decorate());
    Ok(false)
}

/// `shift_start` の段を順に行う。戻り値が `true` なら、呼び出し側は入力を終える。
///
/// 確定分を外せなければ（`detach`）、打った文字が消えないように全体を書いて（`write_all`）終える。
/// 外せたら残りを書き（`write_rest`）、整える（`decorate`）。
fn shift_stages(
    detach: impl FnOnce() -> windows::core::Result<()>,
    write_rest: impl FnOnce() -> windows::core::Result<()>,
    write_all: impl FnOnce() -> windows::core::Result<()>,
    decorate: impl FnOnce() -> windows::core::Result<()>,
) -> windows::core::Result<bool> {
    if let Err(error) = detach() {
        tracing::warn!("Failed to take the committed text out: {error:?}");
        warn_on_error("write the composition", write_all());
        return Ok(true);
    }
    write_rest()?;
    warn_on_error("decorate the composition", decorate());
    Ok(false)
}

/// composition の先頭から `length`（UTF-16 の単位）を外す。文書の文字には触れない。
///
/// # Safety
/// `cookie` は、`composition` の context への書き込みロックを持つ edit session のものであること。
unsafe fn shift_composition_start(
    cookie: u32,
    composition: &ITfComposition,
    length: i32,
) -> windows::core::Result<()> {
    let start = composition.GetRange()?;
    start.Collapse(cookie, TF_ANCHOR_START)?;
    let mut shifted: i32 = 0;
    start.ShiftStart(cookie, length, &mut shifted, std::ptr::null())?;
    if shifted != length {
        return Err(E_FAIL.into());
    }
    composition.ShiftStart(cookie, &start)
}

/// 確定分を外せなかった composition を、文書の文字に触れずに終える。
///
/// `deferred`（呼び出し元へ戻った後の実行）なら、`OnCompositionTerminated` と同じく入力も終える。
/// そうでなければ、呼び出し元の `run_actions` が終わりで終える。
///
/// # Safety
/// `cookie` は、`context` への書き込みロックを持つ edit session のものであること。
unsafe fn finish_composition(
    this: &ITfCompositionSink,
    context: &ITfContext,
    cookie: u32,
    composition: &ITfComposition,
    deferred: bool,
) -> Result<()> {
    let factory = this.cast_object::<TextServiceFactory>()?;
    let ours = factory.drop_terminated_composition(cookie, Some(composition));
    if matches!(ours, Ok(true)) {
        let caret_to_end = composition.GetRange().and_then(|range| {
            range.Collapse(cookie, TF_ANCHOR_END)?;
            set_selection(context, cookie, range)
        });
        warn_on_error("move the caret", caret_to_end);
    }
    warn_on_error("end the composition", composition.EndComposition(cookie));
    if ours? && deferred {
        factory.handle_action(&[ClientAction::EndComposition], CompositionState::None)?;
    }
    Ok(())
}

/// `range` の画面上の位置。取れなければ、始点に畳んだ範囲で取り直す。
///
/// # Safety
/// `text_rect` と同じ。
pub(super) unsafe fn target_rect(
    view: &ITfContextView,
    cookie: u32,
    range: &ITfRange,
) -> windows::core::Result<RECT> {
    text_rect(view, cookie, range).or_else(|_| {
        let start = range.Clone()?;
        start.Collapse(cookie, TF_ANCHOR_START)?;
        text_rect(view, cookie, &start)
    })
}

/// `range` の画面上の位置を物理 px で返す。
///
/// DPI に非対応のアプリ（Unreal Engine のゲームなど）は拡大前の座標を返すが、ui は物理 px で窓を置くので、
/// そのまま渡すと左上にずれて入力中の文字に重なる。
///
/// # Safety
/// `cookie` は、`view` の context への読み取りロックを持つ edit session のものであること。
pub(super) unsafe fn text_rect(
    view: &ITfContextView,
    cookie: u32,
    range: &ITfRange,
) -> windows::core::Result<RECT> {
    let mut rect = RECT::default();
    let mut clipped = false.into();
    view.GetTextExt(cookie, range, &mut rect, &mut clipped)?;

    let window = match view.GetWnd() {
        Ok(window) if !window.0.is_null() => window,
        _ => GetFocus(),
    };
    let mut logical = RECT::default();
    if GetWindowRect(window, &mut logical).is_err() {
        return Ok(rect);
    }
    let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    if previous.0.is_null() {
        return Ok(rect);
    }
    let mut physical = RECT::default();
    let measured = GetWindowRect(window, &mut physical);
    SetThreadDpiAwarenessContext(previous);

    Ok(match measured {
        Ok(()) => map_rect(rect, logical, physical),
        Err(_) => rect,
    })
}

/// `from` の中の位置を、`to` の対応する位置へ移す。
fn map_rect(rect: RECT, from: RECT, to: RECT) -> RECT {
    let map = |value: i32, from_start: i32, from_end: i32, to_start: i32, to_end: i32| {
        let length = i64::from(from_end) - i64::from(from_start);
        if length <= 0 {
            return value;
        }
        let offset = i64::from(value) - i64::from(from_start);
        let scaled = offset * (i64::from(to_end) - i64::from(to_start)) / length;
        (i64::from(to_start) + scaled) as i32
    };
    let x = |value| map(value, from.left, from.right, to.left, to.right);
    let y = |value| map(value, from.top, from.bottom, to.top, to.bottom);

    RECT {
        left: x(rect.left),
        top: y(rect.top),
        right: x(rect.right),
        bottom: y(rect.bottom),
    }
}

impl<T: 'static> ITfEditSession_Impl for EditSession_Impl<T> {
    #[anyhow]
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        let state = self.state.get()?;
        let result = (state.callback)(cookie)?;
        state.result.set(Some(result));
        Ok(())
    }
}

impl TextServiceFactory {
    /// 次の書き込み（`write_composition`）で composition を始める。
    ///
    /// ここでは文書に触れない。文字列を選んだまま composition だけを先に始めると、Chromium は選んだ
    /// 文字列を入力中の文字列として扱い、選択を自分で消すエディターでは、後ろの文字を置き換えてしまう。
    /// 開始と最初の文字列を 1 回の書き換えで行えば、選択の置き換えとして扱われる。
    #[tracing::instrument(skip(self))]
    pub fn start_composition(&self) -> Result<()> {
        self.close_rewrite_bar();
        let tip_exists = self
            .borrow()?
            .borrow_composition()?
            .tip_composition
            .is_some();
        if tip_exists {
            self.end_composition()?;
        }
        self.borrow()?.borrow_mut_composition()?.starting = true;
        Ok(())
    }

    #[tracing::instrument(skip(self))]
    pub fn end_composition(&self) -> Result<()> {
        tracing::debug!("end_composition");
        let text_service = self.borrow()?;

        if let Some(composition) = text_service.borrow_composition()?.tip_composition.clone() {
            edit_session(
                text_service.tid,
                text_service.context()?,
                TF_ES_READWRITE,
                Rc::new({
                    let context = text_service.context::<ITfContext>()?;

                    move |cookie| unsafe {
                        let tidy = || -> windows::core::Result<()> {
                            let range = composition.GetRange()?;
                            let prop = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
                            prop.Clear(cookie, &range)?;
                            range.Collapse(cookie, TF_ANCHOR_END)?;
                            set_selection(&context, cookie, range)
                        };
                        if let Err(error) = tidy() {
                            tracing::warn!("Failed to tidy up the composition: {error:?}");
                        }
                        composition.EndComposition(cookie)?;
                        Ok(())
                    }
                }),
            )?;
        } else {
            tracing::debug!("Composition is not started");
        }

        let mut current = text_service.borrow_mut_composition()?;
        current.tip_composition = None;
        current.starting = false;
        current.list_above = false;
        current.rewrite = Default::default();
        current.rewrite_target = None;
        current.following.clear();
        current.private_input = false;
        current.reconversion = None;

        Ok(())
    }

    #[tracing::instrument(skip(self))]
    pub fn set_text(&self, text: &str, subtext: &str) -> Result<()> {
        self.write_composition(
            &[(text, Some(GUID_DISPLAY_ATTRIBUTE)), (subtext, None)],
            None,
            "",
            None,
        )
    }

    /// 再変換を取り消して元の文字列に書き戻す。
    /// 文書の本文なので、記録（`instrument`）しない
    pub fn restore_text(&self, original: &str) -> Result<()> {
        self.write_composition(&[(original, Some(GUID_DISPLAY_ATTRIBUTE))], None, "", None)
    }

    /// `committed` の分を確定して、残りを `text` と `subtext` にする。`set_clauses_after` と同じく
    /// 1 回の書き換えで行う。
    #[tracing::instrument(skip(self))]
    pub fn set_text_after(&self, committed: &str, text: &str, subtext: &str) -> Result<()> {
        self.write_composition(
            &[(text, Some(GUID_DISPLAY_ATTRIBUTE)), (subtext, None)],
            None,
            committed,
            None,
        )
    }

    /// 読みを表示し、カーソルを先頭から `caret`（UTF-16 の単位）の位置に置く。
    #[tracing::instrument(skip(self))]
    pub fn set_reading(&self, text: &str, caret: i32) -> Result<()> {
        self.write_composition(
            &[(text, Some(GUID_DISPLAY_ATTRIBUTE))],
            Some(caret),
            "",
            None,
        )
    }

    /// 文節を並べて表示する。注目文節は太い下線にし、カーソルはその終わりに置く。
    /// `decided` が true の文節は下線を付けない。
    /// `committed` は、今の文字列の先頭から確定して外す分（無ければ空）。同じキーの中で開始位置を
    /// ずらした後にもう一度書き換えると、確定した文字列が消えるアプリがある（RichEdit）ので、
    /// 1 回の書き換えで行う。
    #[tracing::instrument(skip(self))]
    pub fn set_clauses(
        &self,
        clauses: &[String],
        decided: &[bool],
        focus: usize,
        highlight: bool,
        committed: &str,
    ) -> Result<()> {
        self.write_clauses(clauses, decided, focus, highlight, committed, None)
    }

    /// 選択している `original` の上で composition を始めて、文節を並べる。選択が `original` で
    /// なくなっていれば、文書に触れずに失敗する。文書の本文なので、記録（`instrument`）しない
    pub fn start_clauses_over(
        &self,
        original: &str,
        clauses: &[String],
        focus: usize,
    ) -> Result<()> {
        self.start_composition()?;
        let replacing = Replacing {
            original,
            keep: 0,
            target: None,
        };
        self.write_clauses(clauses, &[], focus, true, "", Some(replacing))
    }

    /// 言い換えの対象を `text` に置き換えて確定する。開始と書き込みは 1 回の edit session で行う。
    /// 選択か文章が変わっていれば、文書に触れずに失敗する。文書の本文なので、記録（`instrument`）しない
    pub fn replace_selection(&self, original: &str, text: &str) -> Result<()> {
        if original == text {
            return Ok(());
        }
        let target = self
            .borrow()?
            .borrow_composition()?
            .rewrite_target
            .as_ref()
            .map(|target| target.range.clone())
            .context("no target")?;
        let (body, keep) =
            body_to_write(original, text).context("The trailing line breaks differ")?;
        self.start_composition()?;
        let replacing = Replacing {
            original,
            keep,
            target: Some(target),
        };
        self.write_composition(&[(body, None)], None, "", Some(replacing))?;
        self.end_composition()
    }

    /// 選択を末尾に畳む。畳めたことを確かめられれば `true`。
    pub fn collapse_selection(&self) -> Result<bool> {
        let (tid, context) = {
            let text_service = self.borrow()?;
            (text_service.tid, text_service.context::<ITfContext>()?)
        };
        // Chromium は、IME が変えた選択を画面に反映しないのに、読み直すと畳めたと答える
        if is_chromium(&context) {
            return Ok(false);
        }
        edit_session(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READWRITE,
            Rc::new({
                let context = context.clone();
                move |cookie| unsafe {
                    let selected = current_selection(&context, cookie)?.context("no selection")?;
                    let range = selected.Clone()?;
                    range.Collapse(cookie, TF_ANCHOR_END)?;
                    set_selection(&context, cookie, range)?;
                    Ok(())
                }
            }),
        )?;
        let collapsed = edit_session::<bool>(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READ,
            Rc::new(move |cookie| unsafe {
                let selected = current_selection(&context, cookie)?.context("no selection")?;
                Ok(selected.IsEmpty(cookie)?.as_bool())
            }),
        )?;
        Ok(collapsed == Some(true))
    }

    fn write_clauses(
        &self,
        clauses: &[String],
        decided: &[bool],
        focus: usize,
        highlight: bool,
        committed: &str,
        replacing: Option<Replacing>,
    ) -> Result<()> {
        let spans: Vec<(&str, Option<GUID>)> = clauses
            .iter()
            .enumerate()
            .map(|(index, clause)| {
                let attribute = if decided.get(index) == Some(&true) {
                    None
                } else if highlight && index == focus {
                    Some(GUID_DISPLAY_ATTRIBUTE_TARGET)
                } else {
                    Some(GUID_DISPLAY_ATTRIBUTE_CONVERTED)
                };
                (clause.as_str(), attribute)
            })
            .collect();
        let caret = clauses
            .iter()
            .take(focus + 1)
            .map(|clause| clause.encode_utf16().count() as i32)
            .sum();
        self.write_composition(&spans, Some(caret), committed, replacing)
    }

    /// 入力中の文字列を書き換える。`spans` は (文字列, 表示属性)。`caret` が無ければ末尾に置く。
    /// `replacing` は、composition を始めるときに選択されているはずのもの。
    fn write_composition(
        &self,
        spans: &[(&str, Option<GUID>)],
        caret: Option<i32>,
        committed: &str,
        replacing: Option<Replacing>,
    ) -> Result<()> {
        let text_service = self.borrow()?;

        let (tip, starting) = {
            let composition = text_service.borrow_composition()?;
            (composition.tip_composition.clone(), composition.starting)
        };
        if tip.is_some() || starting {
            let start = if tip.is_none() {
                Some((
                    text_service.context::<ITfInsertAtSelection>()?,
                    text_service.context::<ITfContextComposition>()?,
                    text_service.this::<ITfCompositionSink>()?,
                ))
            } else {
                None
            };
            let this = text_service.this::<ITfCompositionSink>()?;
            let returned = Rc::new(Cell::new(false));
            let flags = if start.is_some() {
                TF_ES_SYNC | TF_ES_READWRITE
            } else {
                TF_ES_READWRITE
            };
            let written = edit_session::<ITfComposition>(
                text_service.tid,
                text_service.context()?,
                flags,
                Rc::new({
                    let mut end = 0;
                    let attributes: Vec<(i32, i32, u32)> = spans
                        .iter()
                        .filter_map(|(span, attribute)| {
                            let start = end;
                            end += span.encode_utf16().count() as i32;
                            let atom = text_service.display_attribute_atom.get(&(*attribute)?)?;
                            (end > start).then_some((start, end, *atom))
                        })
                        .collect();
                    let text: String = spans.iter().map(|(span, _)| *span).collect();
                    let committed_len = committed.encode_utf16().count() as i32;
                    let text = format!("{committed}{text}");

                    let text = text.as_str().to_wide_16_unpadded();
                    let context = text_service.context::<ITfContext>()?;
                    let selection_context = context.clone();
                    let returned = returned.clone();
                    let replacing = replacing.map(|replacing| {
                        let original: Vec<u16> = replacing.original.encode_utf16().collect();
                        (original, replacing.keep, replacing.target)
                    });

                    let write = move |cookie: u32, composition: &ITfComposition| -> Result<()> {
                        unsafe {
                            let whole = composition.GetRange();
                            let write_text = || whole.clone()?.SetText(cookie, 0, &text);
                            let detach =
                                || shift_composition_start(cookie, composition, committed_len);
                            let decorate = || -> windows::core::Result<()> {
                                let prop = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
                                if !text.is_empty() {
                                    prop.Clear(cookie, &whole.clone()?)?;
                                }
                                let range = composition.GetRange()?;
                                for &(start, end, atom) in &attributes {
                                    let span = range.Clone()?;
                                    span.Collapse(cookie, TF_ANCHOR_START)?;
                                    let mut shifted: i32 = 0;
                                    span.ShiftEnd(cookie, end, &mut shifted, std::ptr::null())?;
                                    span.ShiftStart(cookie, start, &mut shifted, std::ptr::null())?;
                                    let pvar = VARIANT::from(atom as i32);
                                    prop.SetValue(cookie, &span, &pvar)?;
                                }

                                match caret {
                                    Some(caret) => {
                                        range.Collapse(cookie, TF_ANCHOR_START)?;
                                        let mut moved: i32 = 0;
                                        range.ShiftEnd(
                                            cookie,
                                            caret,
                                            &mut moved,
                                            std::ptr::null(),
                                        )?;
                                        range.Collapse(cookie, TF_ANCHOR_END)?;
                                    }
                                    None => range.Collapse(cookie, TF_ANCHOR_END)?,
                                }
                                set_selection(&context, cookie, range)
                            };
                            if write_stages(committed_len > 0, write_text, detach, decorate)? {
                                finish_composition(
                                    &this,
                                    &context,
                                    cookie,
                                    composition,
                                    returned.get(),
                                )?;
                            }
                            Ok(())
                        }
                    };

                    move |cookie| unsafe {
                        if let Some(composition) = &tip {
                            write(cookie, composition)?;
                            return Ok(composition.clone());
                        }
                        let (insert, context, sink) = start.as_ref().context("no composition")?;
                        let range = insert.InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, &[])?;
                        if let Some((original, keep, target)) = &replacing {
                            anyhow::ensure!(
                                range_units(cookie, &range, original.len())?.as_ref()
                                    == Some(original),
                                "The selection changed"
                            );
                            if let Some(target) = target {
                                let selected = current_selection(&selection_context, cookie)?;
                                anyhow::ensure!(
                                    selected.is_some_and(|selected| same_range(
                                        cookie, &selected, target
                                    )),
                                    "The selection moved"
                                );
                            }
                            if *keep > 0 {
                                let mut shifted: i32 = 0;
                                range.ShiftEnd(
                                    cookie,
                                    -(*keep as i32),
                                    &mut shifted,
                                    std::ptr::null(),
                                )?;
                                let rest = original.get(..original.len().saturating_sub(*keep));
                                anyhow::ensure!(
                                    range_units(cookie, &range, original.len())?.as_deref() == rest,
                                    "Cannot keep the trailing line breaks"
                                );
                            }
                        }
                        let composition = context.StartComposition(cookie, &range, sink)?;
                        if let Err(error) = write(cookie, &composition) {
                            composition.EndComposition(cookie)?;
                            return Err(error);
                        }
                        Ok(composition)
                    }
                }),
            );
            returned.set(true);
            if starting {
                let mut current = text_service.borrow_mut_composition()?;
                let alive = std::mem::take(&mut current.starting);
                let composition = written?.context("Failed to start a composition")?;
                if alive {
                    current.tip_composition = Some(composition);
                }
            } else {
                written?;
            }
            let length = || {
                spans
                    .iter()
                    .map(|(span, _)| span.encode_utf16().count() as i32)
                    .sum()
            };
            text_service.borrow_mut_composition()?.caret = caret.unwrap_or_else(length);
        } else {
            tracing::warn!("Composition is not started");
        }

        Ok(())
    }

    /// `committed` の分を入力中の文字列から外して確定し、残りを `text` と `subtext` に書き換える。
    #[tracing::instrument(skip_all)]
    pub fn shift_start(&self, committed: &str, text: &str, subtext: &str) -> Result<()> {
        let text_service = self.borrow()?;

        let tip = text_service.borrow_composition()?.tip_composition.clone();
        if let Some(composition) = tip {
            let this = text_service.this::<ITfCompositionSink>()?;
            let returned = Rc::new(Cell::new(false));
            edit_session(
                text_service.tid,
                text_service.context()?,
                TF_ES_READWRITE,
                Rc::new({
                    let committed_len = committed.encode_utf16().count() as i32;
                    let text_len = text.encode_utf16().count() as i32;
                    let shown = format!("{text}{subtext}").as_str().to_wide_16_unpadded();
                    let all = format!("{committed}{text}{subtext}")
                        .as_str()
                        .to_wide_16_unpadded();
                    let context = text_service.context::<ITfContext>()?;
                    let display_attribute_atom = text_service.display_attribute_atom.clone();
                    let returned = returned.clone();

                    move |cookie| unsafe {
                        let cleared = composition.GetRange().and_then(|range| {
                            context
                                .GetProperty(&GUID_PROP_ATTRIBUTE)?
                                .Clear(cookie, &range)
                        });
                        warn_on_error("clear the display attribute", cleared);

                        let detach =
                            || shift_composition_start(cookie, &composition, committed_len);
                        let write_rest = || composition.GetRange()?.SetText(cookie, 0, &shown);
                        let write_all = || composition.GetRange()?.SetText(cookie, 0, &all);
                        let decorate = || -> windows::core::Result<()> {
                            let range = composition.GetRange()?;
                            let display_attribute =
                                display_attribute_atom.get(&GUID_DISPLAY_ATTRIBUTE);
                            if let Some(display_attribute) =
                                display_attribute.filter(|_| text_len > 0)
                            {
                                let span = range.Clone()?;
                                span.Collapse(cookie, TF_ANCHOR_START)?;
                                let mut shifted: i32 = 0;
                                span.ShiftEnd(cookie, text_len, &mut shifted, std::ptr::null())?;
                                let pvar = VARIANT::from(*display_attribute as i32);
                                let prop = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
                                prop.SetValue(cookie, &span, &pvar)?;
                            }

                            range.Collapse(cookie, TF_ANCHOR_END)?;
                            set_selection(&context, cookie, range)
                        };
                        if shift_stages(detach, write_rest, write_all, decorate)? {
                            finish_composition(
                                &this,
                                &context,
                                cookie,
                                &composition,
                                returned.get(),
                            )?;
                        }
                        Ok(())
                    }
                }),
            )?;
            returned.set(true);
            text_service.borrow_mut_composition()?.caret =
                (text.encode_utf16().count() + subtext.encode_utf16().count()) as i32;
        } else {
            tracing::warn!("Composition is not started");
        }

        Ok(())
    }

    /// アプリが composition を終わらせたとき（と `finish_composition`）の後始末。文書の文字列には触れない。
    ///
    /// 自分のものでなければ何もせず `false` を返す。
    pub fn drop_terminated_composition(
        &self,
        cookie: u32,
        terminated: Option<&ITfComposition>,
    ) -> Result<bool> {
        let text_service = self.borrow()?;
        let tip = {
            let mut composition = text_service.borrow_mut_composition()?;
            if composition.tip_composition.is_none() {
                composition.starting = false;
            }
            composition.tip_composition.clone()
        };
        let (Some(tip), Some(terminated)) = (tip, terminated) else {
            return Ok(false);
        };
        if tip.cast::<IUnknown>()? != terminated.cast::<IUnknown>()? {
            return Ok(false);
        }

        let context = text_service.context::<ITfContext>()?;
        let cleared = unsafe {
            tip.GetRange().and_then(|range| {
                context
                    .GetProperty(&GUID_PROP_ATTRIBUTE)?
                    .Clear(cookie, &range)
            })
        };
        if let Err(error) = cleared {
            tracing::debug!("Failed to clear the display attribute: {error:?}");
        }
        {
            let mut composition = text_service.borrow_mut_composition()?;
            composition.tip_composition = None;
            composition.reconversion = None;
            composition.list_above = false;
            composition.rewrite = Default::default();
            composition.rewrite_target = None;
        }

        Ok(true)
    }

    /// composition を作らずに、`context` の選択範囲の位置を ui に伝える（入力モードの表示に使う）。
    pub fn update_pos_at_selection(&self, context: ITfContext) -> Result<()> {
        let tid = self.borrow()?.tid;

        edit_session(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READ,
            Rc::new(move |cookie| unsafe {
                let mut selections = [TF_SELECTION::default()];
                let mut fetched = 0;
                context.GetSelection(
                    cookie,
                    TF_DEFAULT_SELECTION,
                    &mut selections,
                    &mut fetched,
                )?;
                let selected = ManuallyDrop::take(&mut selections[0].range);
                let Some(range) = selected.filter(|_| fetched > 0) else {
                    return Ok(());
                };
                let Some(mut ipc_service) = IMEState::get()?.ipc_service.clone() else {
                    return Ok(());
                };

                let rect = text_rect(&context.GetActiveView()?, cookie, &range)?;
                ipc_service.set_window_position(
                    rect.top,
                    rect.left,
                    rect.bottom,
                    rect.right,
                    false,
                )?;

                Ok(())
            }),
        )?;

        Ok(())
    }

    #[tracing::instrument(skip(self))]
    pub fn update_pos(&self) -> Result<()> {
        if self.borrow().is_ok_and(|text_service| {
            text_service.borrow_composition().is_ok_and(|composition| {
                composition.tip_composition.is_none() && composition.rewrite_target.is_none()
            })
        }) {
            return Ok(());
        }
        {
            let mut text_service = match self.borrow_mut() {
                Ok(text_service) => text_service,
                Err(error) => {
                    tracing::warn!("Skip update_pos due to borrow conflict: {error:?}");
                    return Ok(());
                }
            };

            if !text_service
                .update_pos_state
                .try_begin_update(Instant::now())
            {
                tracing::debug!("Skip re-entrant update_pos call");
                return Ok(());
            }
        }

        let result: Result<()> = (|| {
            let (tid, context, tip_composition, target, above) = {
                let text_service = self.borrow()?;
                let composition = text_service.borrow_composition()?;
                (
                    text_service.tid,
                    text_service.context::<ITfContext>()?,
                    composition.tip_composition.clone(),
                    composition
                        .rewrite_target
                        .as_ref()
                        .map(|target| target.range.clone()),
                    composition.list_above,
                )
            };

            let flags = if tip_composition.is_some() {
                TF_ES_READWRITE
            } else {
                TF_ES_ASYNCDONTCARE | TF_ES_READ
            };
            if tip_composition.is_some() || target.is_some() {
                edit_session(
                    tid,
                    context.clone(),
                    flags,
                    Rc::new({
                        let context = context.clone();

                        move |cookie| unsafe {
                            let view = context.GetActiveView()?;
                            let range = match (&tip_composition, &target) {
                                (Some(tip_composition), _) => tip_composition.GetRange()?,
                                (None, Some(target)) => target.clone(),
                                (None, None) => return Ok(()),
                            };

                            let Some(mut ipc_service) = IMEState::get()?.ipc_service.clone() else {
                                return Ok(());
                            };

                            let rect = target_rect(&view, cookie, &range)?;

                            ipc_service.set_window_position(
                                rect.top,
                                rect.left,
                                rect.bottom,
                                rect.right,
                                above,
                            )?;

                            Ok(())
                        }
                    }),
                )?;
            }

            Ok(())
        })();

        match self.borrow_mut() {
            Ok(mut text_service) => {
                text_service.update_pos_state.finish_update(Instant::now());
            }
            Err(error) => {
                tracing::warn!("Failed to reset update_pos guard: {error:?}");
            }
        }

        if let Err(error) = result {
            tracing::warn!("Failed to update composition window position: {error:?}");
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};

    fn ok() -> windows::core::Result<()> {
        Ok(())
    }

    fn fails() -> windows::core::Result<()> {
        Err(E_FAIL.into())
    }

    #[test]
    fn succeeds_once_the_text_is_written() {
        for has_committed in [false, true] {
            assert_eq!(write_stages(has_committed, ok, ok, fails), Ok(false));
        }

        let mut later = false;
        let failed = write_stages(
            false,
            || Err(E_ACCESSDENIED.into()),
            ok,
            || {
                later = true;
                Ok(())
            },
        );
        assert_eq!(failed.map_err(|error| error.code()), Err(E_ACCESSDENIED));
        assert!(!later);
    }

    #[test]
    fn ends_the_input_when_the_committed_text_stays_in_the_composition() {
        assert_eq!(write_stages(true, ok, fails, ok), Ok(true));
        assert_eq!(write_stages(true, fails, ok, ok), Ok(true));
    }

    #[test]
    fn detaches_the_committed_text_even_if_the_attributes_fail() {
        let mut detached = false;
        let detach = || {
            detached = true;
            Ok(())
        };
        assert_eq!(write_stages(true, ok, detach, fails), Ok(false));
        assert!(detached);
    }

    #[test]
    fn writes_everything_before_ending_when_the_start_does_not_shift() {
        for write_all_fails in [false, true] {
            let (mut rest, mut all) = (false, false);
            let finish = shift_stages(
                fails,
                || {
                    rest = true;
                    Ok(())
                },
                || {
                    all = true;
                    if write_all_fails {
                        fails()
                    } else {
                        Ok(())
                    }
                },
                ok,
            );
            assert_eq!(finish, Ok(true));
            assert!(all && !rest);
        }
        assert_eq!(shift_stages(ok, ok, fails, fails), Ok(false));
        let failed = shift_stages(ok, fails, ok, ok);
        assert_eq!(failed.map_err(|error| error.code()), Err(E_FAIL));
    }

    #[test]
    fn keeps_the_trailing_breaks_out_of_the_write() {
        for (original, text, body, keep) in [
            ("一", "二", "二", 0),
            ("一\r", "二\r", "二", 1),
            ("一\r\n", "二\r\n", "二", 2),
            ("一\n\n", "二\n\n", "二", 2),
            ("一\r二", "三\r四", "三\r四", 0),
        ] {
            assert_eq!(body_to_write(original, text), Some((body, keep)));
        }
        for (original, text) in [("一\r", "二"), ("一", "二\r"), ("一\r", "二\r\r")] {
            assert_eq!(body_to_write(original, text), None);
        }
    }
}
