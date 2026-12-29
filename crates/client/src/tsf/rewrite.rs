//! 選択した文章の言い換えの、TSF 側の操作（開始・案の取り込み・対象の見張り・後片付け）と、
//! 選択の上の「言い換え」ボタン。
//!
//! ボタンの状態（`rewrite_bar`）は `text_service` と別に借りる。窓の操作と TSF の呼び出しは、
//! 再び呼び戻されることがあるので、借りを返してから行う。

use std::{cell::Cell, rc::Rc, sync::atomic::Ordering};

use shared::proto::{CandidateChoice, RewriteStyle};
use windows::{
    core::{IUnknown, Interface as _},
    Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetFocus, VK_LBUTTON, VK_RBUTTON, VK_SHIFT,
            },
            TextServices::{
                ITfCompartmentMgr, ITfContext, ITfRange, ITfTextInputProcessor, ITfThreadMgr,
                ITfThreadMgrEx, GUID_COMPARTMENT_KEYBOARD_DISABLED, TF_ES_ASYNCDONTCARE,
                TF_ES_READ, TF_ES_READWRITE, TF_ES_SYNC, TF_TMF_SECUREMODE,
                TF_TMF_UIELEMENTENABLEDONLY, TS_E_NOLAYOUT,
            },
            WindowsAndMessaging::GetWindowThreadProcessId,
        },
    },
};

use shared::rewrite_text::{has_japanese, is_prose};

use crate::engine::{
    client_action::{ClientAction, SelectedText, SetSelectionType},
    composition::{warn_on_error, CompositionState, Reconversion},
    ipc_service::{close_candidate_window, Candidates, IPCService},
    keymap,
    rewrite::{self, accepted_forget, Click, Job, Session, Target},
    rewrite_bar::{Change, Delayed, Selected, Watched, DEFER_MILLIS, DELAY_MILLIS, WATCH_MILLIS},
    settings,
    state::IMEState,
};

use super::{
    edit_session::{edit_session, target_rect, text_rect},
    factory::TextServiceFactory,
    rewrite_bar::{Anchor, Bar, BarWindow, Look},
    rewrite_label::Font,
    rewrite_window::{
        choose_message, kill_timer, post, set_timer, RewriteWindow, TIMER_DELAY, TIMER_REWRITE,
        TIMER_WATCH, WM_BAR_CLICK, WM_BAR_READY, WM_REWRITE_LEAVE,
    },
    selection::{current_selection, is_writable, range_units, same_range, selection_to_rewrite},
};

/// 言い換えの対象を見張る間隔
const REWRITE_WATCH_MILLIS: u32 = 250;

/// 見張りと確定に使う、言い換えの対象。
struct Watching {
    range: ITfRange,
    focus: HWND,
    /// 文書の本文なので、ログに出さない
    original: Vec<u16>,
}

/// 選択が対象の範囲のままで、文章も変わっていないか。
///
/// # Safety
/// `cookie` は、`context` への読み取りロックを持つ edit session か、`OnEndEdit` のものであること。
unsafe fn target_intact(context: &ITfContext, cookie: u32, watching: &Watching) -> bool {
    let selected = current_selection(context, cookie).ok().flatten();
    selected.is_some_and(|selected| {
        selected.IsEmpty(cookie).is_ok_and(|empty| !empty.as_bool())
            && same_range(cookie, &selected, &watching.range)
            && range_units(cookie, &selected, watching.original.len())
                .is_ok_and(|units| units.as_ref() == Some(&watching.original))
    })
}

/// 取り込みを待たせる区間。
pub struct Busy<'a>(Option<&'a Cell<u32>>);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        if let Some(count) = self.0 {
            count.set(count.get().saturating_sub(1));
        }
    }
}

impl TextServiceFactory {
    /// 返した値を持つ間は、案を取り込まない。状態の写しを書き戻す処理が、足した案を消さないように。
    pub fn busy(&self) -> Busy<'_> {
        let count = self.rewrite_busy.get().ok();
        if let Some(count) = count {
            count.set(count.get().saturating_add(1));
        }
        Busy(count)
    }

    fn is_busy(&self) -> bool {
        self.rewrite_busy.get().is_ok_and(|count| count.get() > 0)
    }

    /// 通知の窓。無ければ作る。
    fn ensure_rewrite_window(&self) -> anyhow::Result<HWND> {
        let existing = self
            .borrow()?
            .rewrite_window
            .as_ref()
            .map(RewriteWindow::hwnd);
        if let Some(hwnd) = existing {
            return Ok(hwnd);
        }
        let mut text_service = self.borrow_mut()?;
        let window = RewriteWindow::new(text_service.this()?)?;
        let hwnd = window.hwnd();
        text_service.rewrite_window = Some(window);
        Ok(hwnd)
    }

    fn next_rewrite_generation(&self) -> anyhow::Result<u64> {
        let generation = &self.borrow()?.rewrite_generation;
        Ok(generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1))
    }

    /// 選択している `original` の言い換えを始める。文書には触れず、composition も作らない。
    pub fn begin_rewriting(
        &self,
        original: &str,
        translate_to: RewriteStyle,
    ) -> anyhow::Result<()> {
        // 対象の見張りに使うので、窓が作れなければ始めない
        let notify = self.ensure_rewrite_window()?;
        let (tid, context, watched) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.context::<ITfContext>()?,
                text_service
                    .edit_sink
                    .as_ref()
                    .map(|(context, _)| context.clone()),
            )
        };
        let identity = context.cast::<IUnknown>()?;
        if watched.and_then(|watched| watched.cast::<IUnknown>().ok()) != Some(identity) {
            let doc_mgr = unsafe { context.GetDocumentMgr() }?;
            self.borrow_mut()?.advise_text_edit_sink(doc_mgr)?;
        }

        let units: Vec<u16> = original.encode_utf16().collect();
        let range = edit_session::<ITfRange>(
            tid,
            context.clone(),
            TF_ES_SYNC | TF_ES_READ,
            Rc::new({
                let context = context.clone();
                move |cookie| unsafe {
                    let selected = current_selection(&context, cookie)?;
                    let Some(range) = selected else {
                        anyhow::bail!("no selection");
                    };
                    anyhow::ensure!(
                        range_units(cookie, &range, units.len())?.as_ref() == Some(&units),
                        "The selection changed"
                    );
                    Ok(range)
                }
            }),
        )?
        .ok_or_else(|| anyhow::anyhow!("Failed to read the target"))?;

        // 一覧に付けて渡すのは、世代の下位 32 ビット
        let list = self.next_rewrite_generation()? as u32;
        let focus = unsafe { GetFocus() };
        {
            let text_service = self.borrow()?;
            let mut composition = text_service.borrow_mut_composition()?;
            composition.list_above = true;
            composition.rewrite = Session::new(list, original, translate_to);
            composition.rewrite_target = Some(Target {
                range,
                focus,
                rect: None,
            });
        }
        set_timer(notify, TIMER_REWRITE, REWRITE_WATCH_MILLIS);
        Ok(())
    }

    /// 言い換えを選んでいる最中か。借りられなければ、違うとする。
    pub fn is_rewriting(&self) -> bool {
        self.borrow()
            .and_then(|text_service| {
                let composition = text_service.borrow_composition()?;
                Ok(composition.state == CompositionState::Rewriting)
            })
            .unwrap_or(false)
    }

    /// 言い換え中なら、その対象。
    fn watching(&self) -> Option<Watching> {
        let text_service = self.borrow().ok()?;
        let composition = text_service.borrow_composition().ok()?;
        if composition.state != CompositionState::Rewriting {
            return None;
        }
        let target = composition.rewrite_target.as_ref()?;
        let Some(Reconversion::Whole(original)) = &composition.reconversion else {
            return None;
        };
        Some(Watching {
            range: target.range.clone(),
            focus: target.focus,
            original: original.0.encode_utf16().collect(),
        })
    }

    /// `context` が、言い換えの対象のものと違うか。
    pub fn is_outside_rewrite(&self, context: &ITfContext) -> bool {
        self.watching()
            .is_some_and(|watching| !in_context(&watching.range, context))
    }

    /// 言い換えをやめる。文書には何も書いていないので、server は待たない。
    pub fn leave_rewrite(&self) {
        if !self.is_rewriting() {
            return;
        }
        let _busy = self.busy();
        let mut ipc_service = IMEState::get()
            .ok()
            .and_then(|state| state.ipc_service.clone());
        self.abandon_input(ipc_service.as_mut());
        // ui に残る一覧と箱を消す。ロックを取れないときは、接続の有無が分からないので送らない
        if IMEState::get().is_ok_and(|state| state.ipc_service.is_none()) {
            warn_on_error("close the candidate window", close_candidate_window());
        }
        self.drop_finished_rewrite();
        let notify = self.borrow().ok().and_then(|text_service| {
            text_service
                .rewrite_window
                .as_ref()
                .map(RewriteWindow::hwnd)
        });
        if let Some(notify) = notify {
            kill_timer(notify, TIMER_REWRITE);
        }
    }

    /// 言い換えをやめるよう、通知の窓へ送る。アプリがロックを持つ間は、IPC や UIElement を呼ばない。
    pub fn post_rewrite_leave(&self) {
        let target = self.borrow().ok().and_then(|text_service| {
            let composition = text_service.borrow_composition().ok()?;
            let window = text_service.rewrite_window.as_ref()?.hwnd();
            (composition.state == CompositionState::Rewriting)
                .then_some((window, composition.rewrite.list))
        });
        if let Some((window, list)) = target {
            post(window, WM_REWRITE_LEAVE, list as usize);
        }
    }

    /// `OnEndEdit` で、選択か対象の文章が変わっていれば、言い換えをやめる。
    pub fn check_rewrite_target(&self, context: &ITfContext, cookie: u32) {
        let Some(watching) = self.watching() else {
            return;
        };
        if in_context(&watching.range, context)
            && !unsafe { target_intact(context, cookie, &watching) }
        {
            self.post_rewrite_leave();
        }
    }

    /// 対象が変わったと知らされた。
    pub fn on_rewrite_leave(&self, generation: u32) {
        // 取り込み中のものは、次のタイマーが拾う
        let accepted = !self.is_busy()
            && self
                .borrow()
                .and_then(|text_service| {
                    let composition = text_service.borrow_composition()?;
                    Ok(rewrite::accepts_leave(&composition, generation))
                })
                .unwrap_or(false);
        if accepted {
            self.leave_and_watch_selection();
        }
    }

    /// やめた後、新しい選択にボタンを出せるようにする。
    fn leave_and_watch_selection(&self) {
        let context = self
            .watching()
            .and_then(|watching| unsafe { watching.range.GetContext() }.ok());
        self.leave_rewrite();
        if let Some(context) = context {
            warn_on_error(
                "watch the selection",
                self.request_read(context, |factory, context, cookie| {
                    factory.watch_selection(context, cookie);
                }),
            );
        }
    }

    /// 読み取りの session を求めて、その中で `read` を行う。後で実行されることもある。
    fn request_read(
        &self,
        context: ITfContext,
        read: impl Fn(&TextServiceFactory, &ITfContext, u32) + 'static,
    ) -> anyhow::Result<()> {
        let (tid, this) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.this::<ITfTextInputProcessor>()?,
            )
        };
        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READ,
            Rc::new(move |cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                read(&factory, &context, cookie);
                Ok(())
            }),
        )?;
        Ok(())
    }

    /// 言い換え中の見張り。通知の来ないアプリでの変化と、スクロールに追従する。
    pub fn on_rewrite_watch(&self, notify: HWND) {
        if self.is_busy() {
            return;
        }
        if !self.is_rewriting() {
            kill_timer(notify, TIMER_REWRITE);
            return;
        }
        let Some(watching) = self.watching() else {
            self.leave_rewrite();
            return;
        };
        let context = unsafe { watching.range.GetContext() };
        let thread_mgr = self
            .borrow()
            .and_then(|text_service| text_service.thread_mgr());
        let (Ok(context), Ok(thread_mgr)) = (context, thread_mgr) else {
            self.leave_rewrite();
            return;
        };
        let moved = !watching.focus.0.is_null() && unsafe { GetFocus() } != watching.focus;
        if moved || keyboard_disabled(&thread_mgr, &context) || !self.is_focused_context(&context) {
            self.leave_and_watch_selection();
            return;
        }
        warn_on_error(
            "watch the rewrite",
            self.request_read(context, |factory, context, cookie| {
                factory.follow_rewrite_target(context, cookie);
            }),
        );
    }

    /// 読み取りの session の中で、対象を確かめ、位置が変わっていれば一覧を移す。
    fn follow_rewrite_target(&self, context: &ITfContext, cookie: u32) {
        let Some(watching) = self.watching() else {
            return;
        };
        if !unsafe { target_intact(context, cookie, &watching) } {
            self.post_rewrite_leave();
            return;
        }
        // 読めなければ、前の場所のままにする
        let rect = unsafe {
            context
                .GetActiveView()
                .and_then(|view| target_rect(&view, cookie, &watching.range))
        };
        let Ok(rect) = rect else {
            return;
        };
        let changed = self.borrow().and_then(|text_service| {
            let mut composition = text_service.borrow_mut_composition()?;
            Ok(composition
                .rewrite_target
                .as_mut()
                .is_some_and(|target| target.rect.replace(rect) != Some(rect)))
        });
        if !matches!(changed, Ok(true)) {
            return;
        }
        let ipc_service = IMEState::get()
            .ok()
            .and_then(|state| state.ipc_service.clone());
        if let Some(mut ipc_service) = ipc_service {
            warn_on_error(
                "locate the list",
                ipc_service.set_window_position(rect.top, rect.left, rect.bottom, rect.right, true),
            );
        }
    }

    /// `original` を `index` の言い換え方で頼む。前の分は中断する。できているか、待っていれば頼まない。
    pub fn start_rewrite(
        &self,
        ipc_service: &IPCService,
        original: &str,
        index: i32,
    ) -> anyhow::Result<()> {
        let style = {
            let text_service = self.borrow()?;
            let mut composition = text_service.borrow_mut_composition()?;
            composition.rewrite.request(index)
        };
        let Some(style) = style else {
            return Ok(());
        };
        let generation = self.next_rewrite_generation()?;
        let previous = {
            let mut text_service = self.borrow_mut()?;
            let notify = text_service
                .rewrite_window
                .as_ref()
                .map(RewriteWindow::notifier);
            let abort = ipc_service.rewrite(
                original.to_string(),
                style,
                text_service.rewrite_inbox.clone(),
                generation,
                move || {
                    if let Some(notify) = &notify {
                        notify();
                    }
                },
            );
            text_service.rewrite_job.replace(Job { generation, abort })
        };
        drop(previous);
        Ok(())
    }

    /// 言い換え方の一覧と、選んでいる言い換え方の案の箱を送る。同じ内容なら、ui は描き直さない。
    pub fn show_rewrite(
        &self,
        ipc_service: &mut IPCService,
        candidates: &Candidates,
        selection: i32,
    ) {
        let detail = self.borrow().ok().and_then(|text_service| {
            let composition = text_service.borrow_composition().ok()?;
            composition.rewrite.detail(selection)
        });
        warn_on_error(
            "show the rewrite",
            ipc_service
                .set_choosable_candidates(candidates, self.rewrite_choice(), detail)
                .and_then(|()| ipc_service.set_selection_view(selection, false)),
        );
        self.candidate_ui_update(&candidates.texts, selection);
    }

    /// 今の言い換えの一覧を、クリックで選ぶための宛先。
    fn rewrite_choice(&self) -> Option<CandidateChoice> {
        choose_message()?;
        let text_service = self.borrow().ok()?;
        let window = text_service.rewrite_window.as_ref()?.hwnd();
        let generation = text_service.borrow_composition().ok()?.rewrite.list;
        Some(CandidateChoice {
            // 窓の handle は下位 32 ビットだけが有効
            window: window.0 as isize as u32,
            generation,
        })
    }

    /// 候補ウィンドウの操作を、通知の窓で受けるための宛先。
    pub(crate) fn click_target(&self, generation: u32) -> Option<CandidateChoice> {
        choose_message()?;
        let window = self
            .ensure_rewrite_window()
            .inspect_err(|error| tracing::warn!("Failed to prepare the window: {error:?}"))
            .ok()?;
        Some(CandidateChoice {
            // 窓の handle は下位 32 ビットだけが有効
            window: window.0 as isize as u32,
            generation,
        })
    }

    /// ui からの知らせ。言い換えの一覧ではクリック、変換の一覧では×。
    pub fn on_candidate_click(&self, generation: u32, index: isize) {
        if self.is_rewriting() {
            self.click_rewrite(generation, index);
        } else if self.checked_forget(generation, index).is_some() {
            warn_on_error(
                "forget the candidate",
                self.request_forget(generation, index),
            );
        }
    }

    /// ×を受け付けるなら、その行と今の状態。
    fn checked_forget(&self, generation: u32, index: isize) -> Option<(i32, CompositionState)> {
        let busy = self.is_busy();
        let text_service = self.borrow().ok()?;
        let composition = text_service.borrow_composition().ok()?;
        let row = accepted_forget(busy, &composition, generation, index)?;
        Some((row, composition.state.clone()))
    }

    /// 選んでいる候補が消えると入力中の表示も変わるので、`request_accept` と同じく、session の中で行う。
    fn request_forget(&self, generation: u32, index: isize) -> anyhow::Result<()> {
        let (tid, this, composition) = {
            let text_service = self.borrow()?;
            let composition = text_service.borrow_composition()?.tip_composition.clone();
            (
                text_service.tid,
                text_service.this::<ITfTextInputProcessor>()?,
                composition.ok_or_else(|| anyhow::anyhow!("no composition"))?,
            )
        };
        let context = unsafe { composition.GetRange()?.GetContext() }?;
        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READWRITE,
            Rc::new(move |_cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                // 後で実行されることがあるので、もう一度確かめる
                if let Some((row, state)) = factory.checked_forget(generation, index) {
                    factory.borrow_mut()?.context = Some(context.clone());
                    factory.run_click(&[ClientAction::ForgetRow(row)], state);
                }
                Ok(())
            }),
        )?;
        Ok(())
    }

    /// 一覧の行のクリックで言い換えを頼み、箱の「置き換える」で確定する。古い一覧のものは捨てる。
    pub fn click_rewrite(&self, generation: u32, index: isize) {
        match self.checked_click(generation, index) {
            Some(Click::Style(index)) => self.run_click(
                &[
                    ClientAction::SelectRewrite(SetSelectionType::Number(index)),
                    ClientAction::RequestRewrite,
                ],
                CompositionState::Rewriting,
            ),
            Some(Click::Accept) => warn_on_error(
                "replace the selection",
                self.request_accept(generation, index),
            ),
            None => {}
        }
    }

    fn checked_click(&self, generation: u32, index: isize) -> Option<Click> {
        let busy = self.is_busy();
        let clicked = (|| -> anyhow::Result<Option<Click>> {
            let text_service = self.borrow()?;
            let composition = text_service.borrow_composition()?;
            Ok(rewrite::accepted_click(
                busy,
                &composition,
                generation,
                index,
            ))
        })();
        clicked.unwrap_or_else(|error| {
            tracing::warn!("Failed to check the click: {error:?}");
            None
        })
    }

    fn run_click(&self, actions: &[ClientAction], state: CompositionState) {
        let result = self.handle_action(actions, state);
        warn_on_error(
            "handle the click on the candidates",
            self.settle_action(result, true, actions).map(drop),
        );
    }

    /// 「置き換える」はキーの処理の外なので、`request_start` と同じく、session の中で確定する。
    fn request_accept(&self, generation: u32, index: isize) -> anyhow::Result<()> {
        let watching = self
            .watching()
            .ok_or_else(|| anyhow::anyhow!("no target"))?;
        let context = unsafe { watching.range.GetContext() }?;
        let (tid, this) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.this::<ITfTextInputProcessor>()?,
            )
        };
        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READWRITE,
            Rc::new(move |_cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                // 後で実行されることがあるので、もう一度確かめる
                if factory.checked_click(generation, index) == Some(Click::Accept) {
                    factory.borrow_mut()?.context = Some(context.clone());
                    factory.run_click(
                        &[ClientAction::AcceptRewrite, ClientAction::EndComposition],
                        CompositionState::None,
                    );
                }
                Ok(())
            }),
        )?;
        Ok(())
    }

    /// 言い換えを終えていれば、受信を中断する。
    pub fn drop_finished_rewrite(&self) {
        let rewriting = self.borrow().and_then(|text_service| {
            let state = text_service.borrow_composition()?.state.clone();
            Ok(state == CompositionState::Rewriting)
        });
        if !matches!(rewriting, Ok(false)) {
            return;
        }
        let job = match self.borrow_mut() {
            Ok(mut text_service) => text_service.rewrite_job.take(),
            Err(error) => {
                tracing::warn!("Failed to stop the rewrite: {error:?}");
                None
            }
        };
        drop(job);
    }

    /// 通知の窓と受信を捨てる（`release`）。
    pub fn close_rewrite(&self) {
        let taken = self.borrow_mut().map(|mut text_service| {
            (
                text_service.rewrite_job.take(),
                text_service.rewrite_window.take(),
            )
        });
        // 窓は参照を手放すので、borrow の外で捨てる
        match taken {
            Ok(taken) => drop(taken),
            Err(error) => tracing::warn!("Failed to close the rewrite window: {error:?}"),
        }
    }

    /// 届いた案を箱に出す。文書は書き換えない。今は取り込めなければ `true`。
    pub fn apply_rewrite_updates(&self) -> bool {
        if self.is_busy() {
            return true;
        }
        let _busy = self.busy();
        let result = (|| -> anyhow::Result<Option<_>> {
            let text_service = self.borrow()?;
            let Some(generation) = text_service.rewrite_job.as_ref().map(|job| job.generation)
            else {
                return Ok(None);
            };
            // 借りられないときに、取り出した分を失わないように、先に借りる
            let mut composition = text_service.borrow_mut_composition()?;
            let updates = text_service.rewrite_inbox.take(generation);
            Ok(rewrite::apply(&mut composition, updates)
                .then(|| (composition.candidates.clone(), composition.selection_index)))
        })();
        let (candidates, selection) = match result {
            Ok(Some(shown)) => shown,
            Ok(None) => return false,
            Err(error) => {
                tracing::debug!("Cannot take the rewrites yet: {error:?}");
                return true;
            }
        };

        let ipc_service = IMEState::get()
            .ok()
            .and_then(|state| state.ipc_service.clone());
        if let Some(mut ipc_service) = ipc_service {
            self.show_rewrite(&mut ipc_service, &candidates, selection);
        }
        false
    }
}

/// 選択の上の「言い換え」ボタン。
impl TextServiceFactory {
    /// ボタンの状態を借りて `f` を行う。借りている最中なら `None`。
    fn with_bar<T>(&self, f: impl FnOnce(&mut Bar) -> T) -> Option<T> {
        let mut bar = self.rewrite_bar.get().ok()?.try_borrow_mut().ok()?;
        Some(f(&mut bar))
    }

    /// 消す。同じ選択には出し直さない。打鍵のたびに呼ぶので、何も無ければ何もしない。
    pub fn hide_rewrite_bar(&self) {
        let hidden =
            self.with_bar(|bar| bar.machine.hide().then(|| (bar.notify, bar.window.take())));
        if let Some(Some((notify, window))) = hidden {
            stop_timers(notify);
            drop(window);
        }
    }

    /// ボタンを消して、範囲と文章の参照を手放す（入力の開始と `release`）。
    pub fn close_rewrite_bar(&self) {
        self.hide_rewrite_bar();
        let taken = self.with_bar(|bar| {
            (
                bar.seen.take(),
                bar.context.take(),
                bar.selected.take(),
                bar.anchor.take(),
                bar.window.take(),
                std::mem::take(&mut bar.notify),
            )
        });
        drop(taken);
    }

    /// `OnEndEdit` で、選択が変わったときに呼ぶ。`cookie` は読み取り専用のもの。
    pub fn watch_selection(&self, context: &ITfContext, cookie: u32) {
        if self.is_busy() || !self.is_idle_input() {
            return;
        }
        let range = unsafe { current_selection(context, cookie) }
            .ok()
            .flatten()
            .filter(|range| unsafe { range.IsEmpty(cookie) }.is_ok_and(|empty| !empty.as_bool()));
        let previous = self.with_bar(|bar| bar.seen.clone()).flatten();
        let selected = match (&range, &previous) {
            (None, _) => Selected::Empty,
            // 別の context の範囲は比べられないので、新しい選択になる
            (Some(range), Some(previous)) if unsafe { same_range(cookie, range, previous) } => {
                Selected::Same
            }
            _ => Selected::New,
        };
        let changed = self.with_bar(|bar| {
            let change = bar.machine.select(selected);
            if selected != Selected::Same {
                bar.seen = range;
                bar.context = (selected == Selected::New).then(|| context.clone());
                bar.selected = None;
                bar.anchor = None;
            }
            let window = (change != Change::Nothing)
                .then(|| bar.window.take())
                .flatten();
            (change, bar.notify, window)
        });
        let Some((change, notify, window)) = changed else {
            return;
        };
        if change != Change::Nothing {
            stop_timers(notify);
            drop(window);
        }
        if change == Change::Restart && self.may_offer_button() {
            self.start_delay();
        }
    }

    /// ボタンのために窓とタイマーを使うか。オフと分かっている間は、尋ね直さない。
    fn may_offer_button(&self) -> bool {
        if settings::button_ruled_out() {
            return false;
        }
        if self
            .borrow()
            .is_ok_and(|service| service.rewrite_window.is_some())
        {
            return true;
        }
        // 窓を作る前に尋ねる。オフの間は窓を作らない
        let ipc_service = IMEState::get()
            .ok()
            .and_then(|state| state.ipc_service.clone());
        ipc_service.is_some_and(|mut ipc_service| {
            let config = settings::get(&mut ipc_service);
            config.rewrite && config.rewrite_button
        })
    }

    /// 選択の待ち直しを始める。
    fn start_delay(&self) {
        match self.ensure_rewrite_window() {
            Ok(notify) => {
                self.with_bar(|bar| bar.notify = notify);
                set_timer(notify, TIMER_DELAY, DELAY_MILLIS);
            }
            Err(error) => {
                tracing::debug!("Failed to prepare the button: {error:?}");
                self.hide_rewrite_bar();
            }
        }
    }

    /// 入力中でない。借りられなければ、入力中とする。
    fn is_idle_input(&self) -> bool {
        self.borrow()
            .and_then(|text_service| {
                let composition = text_service.borrow_composition()?;
                Ok(composition.state == CompositionState::None
                    && composition.tip_composition.is_none()
                    && !composition.starting)
            })
            .unwrap_or(false)
    }

    /// 待ち時間が終わった。
    pub fn on_bar_delay(&self) {
        let pressed = [VK_LBUTTON, VK_RBUTTON, VK_SHIFT]
            .iter()
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
        let Some((delayed, notify)) =
            self.with_bar(|bar| (bar.machine.delayed(pressed), bar.notify))
        else {
            return;
        };
        match delayed {
            Delayed::Ignore => {}
            Delayed::Defer => set_timer(notify, TIMER_DELAY, DEFER_MILLIS),
            Delayed::Read(generation) => {
                if let Err(error) = self.request_anchor(generation) {
                    tracing::debug!("No button for the selection: {error:?}");
                    self.hide_rewrite_bar();
                }
            }
        }
    }

    /// ボタンを出してよければ、選択と位置を読む session を求める。
    fn request_anchor(&self, generation: u32) -> anyhow::Result<()> {
        let context = self
            .with_bar(|bar| bar.context.clone())
            .flatten()
            .ok_or_else(|| anyhow::anyhow!("no context"))?;
        let (tid, thread_mgr, this) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.thread_mgr()?,
                text_service.this::<ITfTextInputProcessor>()?,
            )
        };
        // 接続は待たない。今つながっている server に尋ねる
        let ipc_service = IMEState::get()?.ipc_service.clone();
        let mut ipc_service = ipc_service.ok_or_else(|| anyhow::anyhow!("not connected"))?;
        let config = settings::get(&mut ipc_service);
        anyhow::ensure!(config.rewrite && config.rewrite_button, "turned off");
        self.with_bar(|bar| {
            bar.look = Look {
                theme: config.theme,
                font: Font {
                    family: config.font_family,
                    bold: config.bold,
                },
                shortcut: keymap::rewrite_key_label(&config.keys),
            };
        });
        anyhow::ensure!(self.is_idle_input(), "composing");
        anyhow::ensure!(
            !keyboard_disabled(&thread_mgr, &context),
            "the keyboard is disabled"
        );
        // 読めなければ、普通のアプリとみなす
        let flags = thread_mgr
            .cast::<ITfThreadMgrEx>()
            .and_then(|manager| unsafe { manager.GetActiveFlags() })
            .unwrap_or(0);
        anyhow::ensure!(
            flags & (TF_TMF_UIELEMENTENABLEDONLY | TF_TMF_SECUREMODE) == 0,
            "the app draws its own UI"
        );
        anyhow::ensure!(!unsafe { GetFocus() }.0.is_null(), "no focus");
        anyhow::ensure!(is_writable(&context)?, "read only");

        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READ,
            Rc::new(move |cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                factory.read_anchor(&context, cookie, generation);
                Ok(())
            }),
        )?;
        Ok(())
    }

    /// 読み取りの session の中で、選択と位置を読む。
    fn read_anchor(&self, context: &ITfContext, cookie: u32, generation: u32) {
        let current = self.with_bar(|bar| (bar.machine.generation(), bar.notify));
        let Some((_, notify)) = current.filter(|(current, _)| *current == generation) else {
            return;
        };
        let read = (|| -> windows::core::Result<Option<(SelectedText, Anchor)>> {
            let Some((range, selected)) = unsafe { selection_to_rewrite(context, cookie) }? else {
                return Ok(None);
            };
            // URL の欄で全選択するたびに出さない（キーでの言い換えは変えない）
            if !has_japanese(&selected.0) && !is_prose(&selected.0) {
                return Ok(None);
            }
            unsafe {
                let view = context.GetActiveView()?;
                let selection = text_rect(&view, cookie, &range)?;
                let focus = GetFocus();
                // 別のスレッドの窓を owner にすると入力の列がつながるので、フォーカスの窓にする
                let owner = view
                    .GetWnd()
                    .ok()
                    .filter(|window| {
                        !window.0.is_null()
                            && GetWindowThreadProcessId(*window, None)
                                == GetWindowThreadProcessId(focus, None)
                    })
                    .unwrap_or(focus);
                Ok(Some((
                    selected,
                    Anchor {
                        selection,
                        owner,
                        focus,
                    },
                )))
            }
        })();
        match read {
            Ok(Some((selected, anchor))) => {
                self.with_bar(|bar| {
                    bar.selected = Some(selected);
                    bar.anchor = Some(anchor);
                });
                post(notify, WM_BAR_READY, generation as usize);
            }
            Ok(None) => self.hide_rewrite_bar(),
            Err(error) => {
                let retry = error.code() == TS_E_NOLAYOUT
                    && self.with_bar(|bar| bar.machine.retry(generation)) == Some(true);
                if retry {
                    set_timer(notify, TIMER_DELAY, DEFER_MILLIS);
                } else {
                    tracing::debug!("Failed to locate the selection: {error:?}");
                    self.hide_rewrite_bar();
                }
            }
        }
    }

    /// 位置が読めたので、窓を出す。
    pub fn on_bar_ready(&self, generation: u32) {
        let ready = self.with_bar(|bar| {
            let anchor = bar.anchor?;
            let shown =
                bar.machine.show(generation, anchor.selection) || bar.machine.is_shown(generation);
            (shown && bar.window.is_none()).then(|| (anchor, bar.look.clone(), bar.notify))
        });
        let Some((anchor, look, notify)) = ready.flatten() else {
            return;
        };
        let window = match BarWindow::show(anchor, look, notify, WM_BAR_CLICK, generation) {
            Ok(window) => window,
            Err(error) => {
                tracing::warn!("Failed to show the button: {error:?}");
                self.hide_rewrite_bar();
                return;
            }
        };
        // 作る間に呼び戻されて変わっていれば、捨てる。置けない位置でも、動けば出し直せるように見張る
        let placed = self.with_bar(|bar| {
            if bar.machine.is_shown(generation) {
                bar.window = window;
                Ok(())
            } else {
                Err(window)
            }
        });
        if matches!(placed, Some(Ok(()))) {
            set_timer(notify, TIMER_WATCH, WATCH_MILLIS);
        }
        drop(placed);
    }

    /// 出している間の見張り。フォーカスが移るか窓が消えれば消し、位置を読み直す。
    /// `notify` はタイマーを受けた窓（`close_rewrite_bar` の後は、状態に残っていない）。
    pub fn on_bar_watch(&self, notify: HWND) {
        let watching = self.with_bar(|bar| {
            if !bar.machine.is_watching() {
                return Err(());
            }
            let lost = bar
                .anchor
                .is_none_or(|anchor| anchor.focus != unsafe { GetFocus() })
                || bar.window.as_ref().is_some_and(|window| !window.is_alive());
            Ok((!lost)
                .then(|| bar.context.clone())
                .flatten()
                .map(|context| (context, bar.machine.generation())))
        });
        match watching {
            Some(Ok(Some((context, generation)))) => {
                if let Err(error) = self.request_watch(context, generation) {
                    tracing::debug!("Failed to watch the button: {error:?}");
                    self.hide_rewrite_bar();
                }
            }
            Some(Ok(None)) => self.hide_rewrite_bar(),
            Some(Err(())) => kill_timer(notify, TIMER_WATCH),
            None => {}
        }
    }

    fn request_watch(&self, context: ITfContext, generation: u32) -> anyhow::Result<()> {
        let (tid, this) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.this::<ITfTextInputProcessor>()?,
            )
        };
        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READ,
            Rc::new(move |cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                factory.watch_position(&context, cookie, generation);
                Ok(())
            }),
        )?;
        Ok(())
    }

    fn watch_position(&self, context: &ITfContext, cookie: u32, generation: u32) {
        let range = self.with_bar(|bar| {
            (bar.machine.generation() == generation)
                .then(|| bar.seen.clone())
                .flatten()
        });
        let Some(range) = range.flatten() else {
            return;
        };
        let rect = unsafe {
            context
                .GetActiveView()
                .and_then(|view| text_rect(&view, cookie, &range))
        };
        let Ok(rect) = rect else {
            self.hide_rewrite_bar();
            return;
        };
        let watched = self.with_bar(|bar| {
            let watched = bar.machine.watch(rect);
            let window = match watched {
                Watched::Keep => None,
                Watched::Conceal => bar.window.take(),
                Watched::Show => {
                    if let Some(anchor) = &mut bar.anchor {
                        anchor.selection = rect;
                    }
                    None
                }
            };
            (watched, bar.notify, window)
        });
        if let Some((watched, notify, window)) = watched {
            drop(window);
            if watched == Watched::Show {
                post(notify, WM_BAR_READY, generation as usize);
            }
        }
    }

    /// ボタンが押された。出したときと同じ選択なら、言い換えを始める。
    pub fn on_bar_click(&self, generation: u32) {
        if self.is_busy() || !self.is_idle_input() {
            return;
        }
        let shown = self.with_bar(|bar| {
            bar.machine
                .is_shown(generation)
                .then(|| (bar.context.clone(), bar.selected.clone(), bar.anchor))
        });
        let Some(Some((Some(context), Some(selected), Some(anchor)))) = shown else {
            return;
        };
        if !self.is_focused_context(&context) {
            return;
        }
        self.hide_rewrite_bar();
        // session の中では位置が取れないことがあるので、先に一覧の場所を伝える
        let ipc_service = IMEState::get()
            .ok()
            .and_then(|state| state.ipc_service.clone());
        if let Some(mut ipc_service) = ipc_service {
            let rect = anchor.selection;
            warn_on_error(
                "locate the list",
                ipc_service.set_window_position(rect.top, rect.left, rect.bottom, rect.right, true),
            );
        }
        warn_on_error("start the rewrite", self.request_start(context, selected));
    }

    /// 読み取りの session を求めて、その中で始める。キーの処理の外では同期のロックが取れないアプリが
    /// あるので、非同期に回ってもよい形で求め、中の同期の session は入れ子で実行させる。
    fn request_start(&self, context: ITfContext, selected: SelectedText) -> anyhow::Result<()> {
        let (tid, this) = {
            let text_service = self.borrow()?;
            (
                text_service.tid,
                text_service.this::<ITfTextInputProcessor>()?,
            )
        };
        edit_session(
            tid,
            context.clone(),
            TF_ES_ASYNCDONTCARE | TF_ES_READ,
            Rc::new(move |_cookie| {
                let factory = this.cast_object::<TextServiceFactory>()?;
                // 後で実行されることがあるので、移った後や `release` の後は始めない
                if !factory.is_busy()
                    && factory.is_idle_input()
                    && factory.is_focused_context(&context)
                {
                    factory.start_from_bar(&context, &selected)?;
                }
                Ok(())
            }),
        )?;
        Ok(())
    }

    /// 選択が `expected` のままなら言い換えを始める。変わっていれば文書に触れず、待ち直す。
    /// エラーは、文書を読めないとき。`request_start` の session の中で呼ぶ。
    fn start_from_bar(&self, context: &ITfContext, expected: &SelectedText) -> anyhow::Result<()> {
        self.borrow_mut()?.context = Some(context.clone());
        if self.read_selection_to_rewrite(context)?.as_ref() != Some(expected) {
            let restart = self.with_bar(|bar| {
                bar.context = Some(context.clone());
                bar.machine.select(Selected::New) == Change::Restart
            });
            if restart == Some(true) {
                self.start_delay();
            }
            return Ok(());
        }
        let actions = [ClientAction::Rewrite(expected.clone())];
        let result = self.handle_action(&actions, CompositionState::Rewriting);
        warn_on_error(
            "start the rewrite",
            self.settle_action(result, false, &actions).map(drop),
        );
        Ok(())
    }

    /// `context` が、今フォーカスのある文書の一番上のものか。
    fn is_focused_context(&self, context: &ITfContext) -> bool {
        let focused = (|| -> anyhow::Result<bool> {
            let thread_mgr = self.borrow()?.thread_mgr()?;
            let top = unsafe { thread_mgr.GetFocus()?.GetTop()? };
            Ok(top.cast::<IUnknown>()? == context.cast::<IUnknown>()?)
        })();
        focused.unwrap_or(false)
    }
}

/// `range` が `context` のものか。
fn in_context(range: &ITfRange, context: &ITfContext) -> bool {
    let identity = |context: &ITfContext| context.cast::<IUnknown>().ok();
    unsafe { range.GetContext() }
        .ok()
        .and_then(|own| identity(&own))
        == identity(context)
}

fn stop_timers(notify: HWND) {
    if notify.0.is_null() {
        return;
    }
    kill_timer(notify, TIMER_DELAY);
    kill_timer(notify, TIMER_WATCH);
}

/// IME を使えなくしている欄か。読めなければ、使えるとみなす。
fn keyboard_disabled(thread_mgr: &ITfThreadMgr, context: &ITfContext) -> bool {
    [
        thread_mgr.cast::<ITfCompartmentMgr>(),
        context.cast::<ITfCompartmentMgr>(),
    ]
    .into_iter()
    .flatten()
    .any(|manager| {
        unsafe {
            manager
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED)
                .and_then(|compartment| compartment.GetValue())
        }
        .is_ok_and(|value| i32::try_from(&value).is_ok_and(|value| value != 0))
    })
}
