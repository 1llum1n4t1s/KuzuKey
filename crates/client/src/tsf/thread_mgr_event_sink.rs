use windows::{
    core::Ref,
    Win32::UI::TextServices::{ITfContext, ITfDocumentMgr, ITfThreadMgrEventSink_Impl},
};

use anyhow::Result;

use crate::engine::{
    client_action::ClientAction,
    composition::{warn_on_error, CompositionState},
    state::IMEState,
};

use super::factory::TextServiceFactory_Impl;

/// 候補の窓は全アプリで 1 つなので、ほかのアプリの変換中に移ってきたら閉じる。
/// つないでいなければ何もしない（ここでは接続を待たない）。
fn close_shared_candidate_window() {
    // IMEState は try_lock なので、ui を呼ぶ間は持たない
    let ipc_service = IMEState::get()
        .ok()
        .and_then(|state| state.ipc_service.clone());
    let Some(mut ipc_service) = ipc_service else {
        return;
    };
    warn_on_error("hide the candidate window", ipc_service.hide_window());
    warn_on_error("clear the candidate list", ipc_service.clear_candidates());
}

impl ITfThreadMgrEventSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnInitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    #[macros::anyhow]
    fn OnUninitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    #[macros::anyhow]
    fn OnSetFocus(
        &self,
        focus: Ref<ITfDocumentMgr>,
        _prevfocus: Ref<ITfDocumentMgr>,
    ) -> Result<()> {
        self.hide_rewrite_bar();
        // ここの失敗で抜けると、前の入力と候補の窓が片付かないので、記録だけにする
        warn_on_error("update the language bar", self.update_lang_bar());

        // if focus is changed, the text layout sink should be updated
        if let Some(focus) = focus.as_ref() {
            let advised = self
                .borrow_mut()
                .and_then(|mut text_service| text_service.advise_text_layout_sink(focus.clone()));
            warn_on_error("watch the text layout", advised);
            let advised = self
                .borrow_mut()
                .and_then(|mut text_service| text_service.advise_text_edit_sink(focus.clone()));
            warn_on_error("watch the selection", advised);
        }

        // 言い換えは文書に何も書いていないので、server を待たずにやめる
        self.leave_rewrite();

        // 入力中でなければ server には何も送らない（入力を始めるときに server の状態を捨てる）
        let composing = {
            let text_service = self.borrow()?;
            let composition = text_service.borrow_composition()?;
            composition.state != CompositionState::None || composition.tip_composition.is_some()
        };
        if composing {
            let actions = vec![ClientAction::EndComposition];
            self.handle_action(&actions, CompositionState::None)?;
        } else {
            // 開始の途中で失敗した入力は、ここで後始末する（server には何も送らない）
            self.end_candidate_ui_element();
            close_shared_candidate_window();
            self.end_composition()?;
            self.discard_stuck_connection();
        }

        Ok(())
    }

    #[macros::anyhow]
    fn OnPushContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        self.hide_rewrite_bar();
        self.post_rewrite_leave();
        Ok(())
    }

    #[macros::anyhow]
    fn OnPopContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        self.hide_rewrite_bar();
        self.post_rewrite_leave();
        Ok(())
    }
}
