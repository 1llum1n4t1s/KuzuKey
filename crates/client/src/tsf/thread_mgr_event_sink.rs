use windows::{
    core::Ref,
    Win32::UI::TextServices::{ITfContext, ITfDocumentMgr, ITfThreadMgrEventSink_Impl},
};

use anyhow::Result;

use crate::engine::{client_action::ClientAction, composition::CompositionState, state::IMEState};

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
    if let Err(error) = ipc_service.hide_window() {
        tracing::warn!("Failed to hide the candidate window: {error:?}");
    }
    if let Err(error) = ipc_service.set_candidates(Vec::new(), Vec::new(), Vec::new(), Vec::new()) {
        tracing::warn!("Failed to clear the candidate list: {error:?}");
    }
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
        self.update_lang_bar()?;

        // if focus is changed, the text layout sink should be updated
        if let Some(focus) = focus.as_ref() {
            self.borrow_mut()?.advise_text_layout_sink(focus.clone())?;
        }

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
        }

        Ok(())
    }

    #[macros::anyhow]
    fn OnPushContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }

    #[macros::anyhow]
    fn OnPopContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }
}
