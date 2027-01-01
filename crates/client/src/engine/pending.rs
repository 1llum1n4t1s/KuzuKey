//! server の応答が遅い間の入力。
//!
//! 応答の期限が切れても、打った文字をアプリに渡さない（ローマ字のまま文書に入る）。入力中の文字として手元に
//! ためて表示し、server が応答するようになったら、ためた分をまとめて送って変換の続きに戻る。

use std::time::{Duration, Instant};

use anyhow::Result;
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    UI::Input::KeyboardAndMouse::{GetFocus, VK_CONTROL, VK_MENU, VK_SHIFT},
};

use crate::{
    extension::VKeyExt as _,
    tsf::{
        factory::TextServiceFactory,
        rewrite_window::{kill_timer, set_timer, TIMER_PENDING},
    },
};

use super::{
    client_action::{ClauseEdit, ClientAction},
    composition::{digit_text, typed, warn_on_error, Composition, CompositionState},
    input_mode::InputMode,
    ipc_service::{close_candidate_window, IPCService, Wait},
    keymap::{self, Mapped, Modifiers},
    state::IMEState,
    user_action::UserAction,
};

/// 応答しない server を待ち続ける時間。超えたら、動いていないものとして扱う
pub const PATIENCE: Duration = Duration::from_secs(30);
/// 送り直しを試す間隔。打鍵のたびに待たせない
const RETRY: Duration = Duration::from_millis(700);

/// server に送れていない文字。
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// 打った文字。先に送れた分は `Composition::raw_input` にある
    pub tail: String,
    /// `tail` の前に表示している文字列
    pub shown: String,
    /// 確定を一度待たせた。続けて押されたら、表示しているまま確定する
    refused: bool,
    last_try: Instant,
}

impl Pending {
    pub fn new(shown: String, tail: String) -> Self {
        Self {
            tail,
            shown,
            refused: false,
            last_try: Instant::now(),
        }
    }

    pub fn text(&self) -> String {
        format!("{}{}", self.shown, self.tail)
    }
}

/// ためている間のキーの扱い。
#[derive(Debug, PartialEq)]
enum PendingKey {
    Type(String),
    Erase,
    Cancel,
    Commit,
    /// アプリにも渡さず、何もしない
    Ignore,
}

/// `None` ならアプリに渡す。
fn pending_key(
    action: Option<UserAction>,
    wide_digit: bool,
    mode: &InputMode,
) -> Option<PendingKey> {
    Some(match action? {
        UserAction::Unknown => return None,
        UserAction::Input(char) => PendingKey::Type(typed(mode, &char.to_string())),
        UserAction::Number(number) => {
            PendingKey::Type(typed(mode, &digit_text(number, wide_digit)))
        }
        UserAction::Backspace => PendingKey::Erase,
        UserAction::Escape => PendingKey::Cancel,
        UserAction::Enter => PendingKey::Commit,
        _ => PendingKey::Ignore,
    })
}

/// 打った文字で入力を始める操作なら、その文字。
pub fn starts_typing(actions: &[ClientAction]) -> Option<&str> {
    match actions {
        [ClientAction::StartComposition, ClientAction::AppendText(text)] => Some(text),
        _ => None,
    }
}

/// 入力モードを切り替えるだけの操作なら、そのモード。
pub fn switches_mode(actions: &[ClientAction]) -> Option<&InputMode> {
    match actions {
        [ClientAction::SetIMEMode(mode)] => Some(mode),
        _ => None,
    }
}

/// 失敗した操作の、打った文字。次の入力としてためる。
pub fn typed_text(actions: &[ClientAction]) -> Option<&str> {
    actions.iter().find_map(|action| match action {
        ClientAction::AppendText(text)
        | ClientAction::CommitAndType(text)
        | ClientAction::ShrinkText(text)
        | ClientAction::TypeAfterSelection(text)
        | ClientAction::EditClauses(ClauseEdit::Insert(text)) => {
            (!text.is_empty()).then_some(text.as_str())
        }
        _ => None,
    })
}

/// 入力の末尾に足すだけの操作なら、表示を残したまま、足す文字をためる。
pub fn continues_typing(
    composition: &Composition,
    mode: &InputMode,
    actions: &[ClientAction],
) -> Option<Pending> {
    let [ClientAction::AppendText(text)] = actions else {
        return None;
    };
    (composition.state == CompositionState::Composing
        && composition.pending.is_none()
        && composition.clauses.is_empty()
        && composition.after_cursor.is_empty()
        && composition.reconversion.is_none()
        && !composition.raw_input.is_empty())
    .then(|| {
        Pending::new(
            format!("{}{}", composition.preview, composition.suffix),
            typed(mode, text),
        )
    })
}

/// server が動いていて、応答が遅いだけか。
fn is_slow() -> bool {
    IMEState::get().is_ok_and(|state| state.is_slow(Instant::now()))
}

impl TextServiceFactory {
    pub(crate) fn is_pending(&self) -> bool {
        self.pending().is_some()
    }

    fn pending(&self) -> Option<Pending> {
        let text_service = self.borrow().ok()?;
        let composition = text_service.borrow_composition().ok()?;
        composition.pending.clone()
    }

    fn with_pending(&self, change: impl FnOnce(&mut Pending)) -> Result<()> {
        let text_service = self.borrow()?;
        let mut composition = text_service.borrow_mut_composition()?;
        if let Some(pending) = composition.pending.as_mut() {
            change(pending);
            let text = pending.text();
            composition.preview = text;
        }
        Ok(())
    }

    /// 接続が無くても、ためる入力を始められるか。
    pub(crate) fn can_start_pending(&self) -> bool {
        is_slow()
    }

    /// 接続が無くても、入力モードを切り替える。切り替えられたら `true`。
    pub(crate) fn switch_mode_while_slow(&self, mode: &InputMode) -> Result<bool> {
        if !is_slow() {
            return Ok(false);
        }
        {
            let mut state = IMEState::get()?;
            state.input_mode = mode.clone();
            state.initial_mode_applied = true;
        }
        warn_on_error("update the language bar", self.update_lang_bar());
        Ok(true)
    }

    /// 打った `text` をためて、入力を始める。始められたら `true`。
    pub(crate) fn start_pending(&self, text: &str) -> bool {
        if !is_slow() {
            return false;
        }
        let mode = IMEState::get().map_or(InputMode::Kana, |state| state.input_mode.clone());
        let pending = Pending::new(String::new(), typed(&mode, text));
        let shown = pending.text();
        let started = self
            .start_composition()
            .and_then(|()| self.set_text(&shown, ""));
        let has_tip = self
            .borrow()
            .and_then(|text_service| {
                Ok(text_service.borrow_composition()?.tip_composition.is_some())
            })
            .unwrap_or(false);
        if started.is_err() || !has_tip {
            warn_on_error("start the pending input", started);
            self.abandon_input(None);
            return false;
        }
        let stored = self.store_pending(pending);
        let ok = stored.is_ok();
        warn_on_error("keep the pending input", stored);
        ok
    }

    /// `pending` を入力中の状態として残し、送り直しを始める。
    pub(crate) fn store_pending(&self, pending: Pending) -> Result<()> {
        {
            let text_service = self.borrow()?;
            let mut composition = text_service.borrow_mut_composition()?;
            composition.preview = pending.text();
            composition.suffix.clear();
            composition.state = CompositionState::Composing;
            composition.text_overridden = true;
            composition.pending = Some(pending);
        }
        match self.ensure_rewrite_window() {
            Ok(hwnd) => set_timer(hwnd, TIMER_PENDING, RETRY.as_millis() as u32),
            Err(error) => tracing::warn!("Failed to watch the pending input: {error:?}"),
        }
        Ok(())
    }

    /// 打たなくても続きに戻れるように、時々送り直す。
    pub(crate) fn on_pending_timer(&self, hwnd: HWND) {
        if !self.is_pending() || !is_slow() {
            kill_timer(hwnd, TIMER_PENDING);
            return;
        }
        // server の変換中の入力は全アプリで 1 つなので、ほかのアプリに移っている間は送らない
        let focused = !unsafe { GetFocus() }.is_invalid();
        if focused && !self.is_busy() && self.sync_pending(Wait::Short, RETRY / 2) {
            kill_timer(hwnd, TIMER_PENDING);
        }
    }

    /// ためた分を送って、変換の続きに戻る。戻れたら `true`。
    fn sync_pending(&self, wait: Wait, interval: Duration) -> bool {
        let Some(pending) = self.pending() else {
            return true;
        };
        if pending.last_try.elapsed() < interval {
            return false;
        }
        if IPCService::ensure_responsive() {
            let result =
                self.handle_action(&[ClientAction::Resend(wait)], CompositionState::Composing);
            warn_on_error("resend the pending input", result);
        }
        if let Err(error) = self.with_pending(|pending| pending.last_try = Instant::now()) {
            tracing::warn!("Failed to keep the pending input: {error:?}");
        }
        !self.is_pending()
    }

    fn pending_key(&self, wparam: WPARAM) -> Result<Option<PendingKey>> {
        let modifiers = Modifiers {
            ctrl: VK_CONTROL.is_pressed(),
            shift: VK_SHIFT.is_pressed(),
            alt: VK_MENU.is_pressed(),
        };
        let mode = IMEState::get()?.input_mode.clone();
        let kana = mode == InputMode::Kana;
        let keys = super::settings::last().keys;
        let mapped = if keymap::is_configurable(wparam.0, modifiers, true, kana) {
            keymap::map(&keys, wparam.0, modifiers, true, kana)
        } else {
            keymap::ime_key(wparam.0)
        };
        let action = match mapped {
            Some(Mapped::Action(action)) => Some(action),
            Some(_) => return Ok(Some(PendingKey::Ignore)),
            None if keymap::keeps_from_app(wparam.0, modifiers) => {
                return Ok(Some(PendingKey::Ignore))
            }
            None if modifiers.ctrl => None,
            None => Some(UserAction::try_from(wparam.0)?),
        };
        let wide_digit = kana && keymap::wide_digit(&keys, wparam.0);
        Ok(pending_key(action, wide_digit, &mode))
    }

    /// ためている間のキーを、アプリに渡さず扱うか。
    pub(crate) fn takes_pending_key(&self, wparam: WPARAM) -> Result<bool> {
        Ok(self.pending_key(wparam)?.is_some())
    }

    /// ためている間のキーを扱う。`None` なら、続きに戻れたので、いつもどおり扱う。
    pub(crate) fn handle_pending_key(&self, wparam: WPARAM) -> Result<Option<bool>> {
        let Some(key) = self.pending_key(wparam)? else {
            return Ok(Some(false));
        };
        let (wait, interval) = match key {
            PendingKey::Commit | PendingKey::Ignore => (Wait::Long, Duration::ZERO),
            PendingKey::Type(_) | PendingKey::Erase | PendingKey::Cancel => (Wait::Short, RETRY),
        };
        if key != PendingKey::Cancel && self.sync_pending(wait, interval) {
            return Ok(None);
        }
        let Some(pending) = self.pending() else {
            return Ok(None);
        };
        match key {
            PendingKey::Type(text) => self.edit_pending(|pending| pending.tail.push_str(&text))?,
            PendingKey::Erase if pending.tail.chars().count() > 1 || !pending.shown.is_empty() => {
                self.edit_pending(|pending| {
                    pending.tail.pop();
                })?;
            }
            PendingKey::Erase | PendingKey::Cancel => {
                self.set_text("", "")?;
                self.finish_pending();
            }
            PendingKey::Commit if pending.refused || !is_slow() => self.finish_pending(),
            PendingKey::Commit => self.with_pending(|pending| pending.refused = true)?,
            PendingKey::Ignore => {}
        }
        Ok(Some(true))
    }

    fn edit_pending(&self, change: impl FnOnce(&mut Pending)) -> Result<()> {
        self.with_pending(|pending| {
            change(pending);
            pending.refused = false;
        })?;
        let text = self.pending().map(|pending| pending.text());
        self.set_text(&text.unwrap_or_default(), "")
    }

    /// 表示しているまま、入力を終える。
    fn finish_pending(&self) {
        self.abandon_input(None);
        warn_on_error("close the candidate window", close_candidate_window());
        self.discard_stuck_connection();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append(text: &str) -> ClientAction {
        ClientAction::AppendText(text.to_string())
    }

    #[test]
    fn keys_are_kept_from_the_app_while_waiting() {
        let key = |action| pending_key(Some(action), true, &InputMode::Kana);
        assert_eq!(
            key(UserAction::Input('a')),
            Some(PendingKey::Type("a".to_string()))
        );
        assert_eq!(
            key(UserAction::Number(1)),
            Some(PendingKey::Type("１".to_string()))
        );
        assert_eq!(key(UserAction::Backspace), Some(PendingKey::Erase));
        assert_eq!(key(UserAction::Enter), Some(PendingKey::Commit));
        assert_eq!(key(UserAction::Escape), Some(PendingKey::Cancel));
        assert_eq!(key(UserAction::Space), Some(PendingKey::Ignore));
        assert_eq!(key(UserAction::Unknown), None);
        assert_eq!(pending_key(None, true, &InputMode::Kana), None);
    }

    #[test]
    fn keeps_the_typed_text_of_a_failed_key() {
        let start = [ClientAction::StartComposition, append("a")];
        assert_eq!(starts_typing(&start), Some("a"));
        assert_eq!(starts_typing(&[append("a")]), None);
        assert_eq!(typed_text(&start), Some("a"));
        assert_eq!(
            typed_text(&[ClientAction::CommitAndType("b".to_string())]),
            Some("b")
        );
        assert_eq!(typed_text(&[ClientAction::RemoveText]), None);
    }

    #[test]
    fn only_a_plain_mode_switch_works_without_the_server() {
        let switch = ClientAction::SetIMEMode(InputMode::Kana);
        assert_eq!(
            switches_mode(std::slice::from_ref(&switch)),
            Some(&InputMode::Kana)
        );
        assert_eq!(switches_mode(&[ClientAction::EndComposition, switch]), None);
    }

    #[test]
    fn continues_only_an_input_edited_at_its_end() {
        let typing = Composition {
            state: CompositionState::Composing,
            preview: "有".to_string(),
            suffix: "が".to_string(),
            raw_input: "ariga".to_string(),
            ..Composition::default()
        };
        let pending = continues_typing(&typing, &InputMode::Kana, &[append("t")]).unwrap();
        assert_eq!(pending.text(), "有がt");
        assert_eq!(pending.tail, "t");

        assert_eq!(
            continues_typing(&typing, &InputMode::Kana, &[ClientAction::RemoveText]),
            None
        );
        let inside = Composition {
            after_cursor: "が".to_string(),
            ..typing.clone()
        };
        assert_eq!(
            continues_typing(&inside, &InputMode::Kana, &[append("t")]),
            None
        );
        let converting = Composition {
            state: CompositionState::Converting,
            ..typing
        };
        assert_eq!(
            continues_typing(&converting, &InputMode::Kana, &[append("t")]),
            None
        );
    }
}
