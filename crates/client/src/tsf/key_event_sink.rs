use windows::{
    core::{Ref, BOOL, GUID},
    Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::TextServices::{ITfContext, ITfKeyEventSink_Impl},
    },
};

use anyhow::Result;

use crate::engine::composition::swallows_failed_key;

use super::factory::TextServiceFactory_Impl;

impl TextServiceFactory_Impl {
    /// 言い換えの対象と別の context のキーなら、言い換えをやめてから扱う。
    fn leave_rewrite_elsewhere(&self, pic: Option<&ITfContext>) {
        if pic.is_some_and(|context| self.is_outside_rewrite(context)) {
            self.leave_rewrite();
        }
    }

    /// 押されたキーを `handle` で扱う。戻り値は、キーを処理したことにするか。
    ///
    /// 言い換え中は文章を選んだままなので、アプリに渡したキーが文章を消すことがある。失敗しても渡さず、
    /// 言い換えを終わらせたキーの押し続け（自動の繰り返し）も飲む。入力中の失敗も渡さない
    /// （`swallows_failed_key`）。
    fn on_key(
        &self,
        context: Option<&ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
        handle: impl FnOnce() -> Result<bool>,
    ) -> Result<bool> {
        self.hide_rewrite_bar();
        let repeated = lparam.0 & (1 << 30) != 0;
        if repeated && self.borrow()?.rewrite_end_key.get() == Some(wparam.0) {
            return Ok(true);
        }
        self.borrow()?.rewrite_end_key.set(None);
        self.leave_rewrite_elsewhere(context);
        if !self.is_rewriting() {
            let was_in_input = self.in_input();
            return handle().or_else(|error| {
                if !swallows_failed_key(was_in_input, self.in_input()) {
                    return Err(error);
                }
                tracing::warn!("Failed to handle a key during input: {error:?}");
                Ok(true)
            });
        }
        let handled = handle().unwrap_or_else(|error| {
            tracing::warn!("Failed to handle a key while rewriting: {error:?}");
            true
        });
        if handled && !self.in_input() {
            self.borrow()?.rewrite_end_key.set(Some(wparam.0));
        }
        Ok(handled)
    }
}

impl ITfKeyEventSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnTestKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        let result = self.on_key(pic.as_ref(), wparam, lparam, || {
            Ok(self.process_key(pic.as_ref(), wparam)?.is_some())
        })?;

        Ok(result.into())
    }

    #[macros::anyhow]
    fn OnKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        let result = self.on_key(pic.as_ref(), wparam, lparam, || {
            self.handle_key(pic.as_ref(), wparam)
        })?;

        Ok(result.into())
    }

    #[macros::anyhow]
    fn OnTestKeyUp(&self, _pic: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    #[macros::anyhow]
    fn OnKeyUp(&self, _pic: Ref<ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    #[macros::anyhow]
    fn OnPreservedKey(&self, _pic: Ref<ITfContext>, _rguid: *const GUID) -> Result<BOOL> {
        Ok(true.into())
    }

    #[macros::anyhow]
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        self.hide_rewrite_bar();
        if !fforeground.as_bool() {
            self.post_rewrite_leave();
        }
        Ok(())
    }
}
