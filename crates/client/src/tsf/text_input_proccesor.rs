use std::collections::HashMap;

use crate::{
    engine::{
        composition::CompositionState, input_mode::InputMode, ipc_service, settings,
        state::IMEState,
    },
    globals::{
        GUID_DISPLAY_ATTRIBUTE, GUID_DISPLAY_ATTRIBUTE_CONVERTED, GUID_DISPLAY_ATTRIBUTE_TARGET,
    },
};

use super::factory::TextServiceFactory_Impl;
use windows::{
    core::{IUnknownImpl as _, Interface as _, Ref},
    Win32::{
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::TextServices::{
            CLSID_TF_CategoryMgr, ITfCategoryMgr, ITfKeyEventSink, ITfKeystrokeMgr,
            ITfLangBarItemButton, ITfLangBarItemMgr, ITfSource, ITfTextInputProcessor,
            ITfTextInputProcessorEx_Impl, ITfTextInputProcessor_Impl, ITfThreadMgr,
            ITfThreadMgrEventSink,
        },
    },
};

use anyhow::{Context, Result};

impl TextServiceFactory_Impl {
    fn activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        // initialize ipc_service
        if let Ok(mut ipc_service) = ipc_service::IPCService::new() {
            ipc_service.append_text("".to_string())?;
            let config = settings::get(&mut ipc_service);
            let mut state = IMEState::get()?;
            state.ipc_service = Some(ipc_service);
            // アプリ（プロセス）で最初の 1 回だけ。以後は利用者が切り替えたモードを保つ
            // server に尋ねられなかったときは、次の有効化でもう一度尋ねる
            if !state.initial_mode_applied && config.from_server {
                state.initial_mode_applied = true;
                if config.start_in_kana {
                    state.input_mode = InputMode::Kana;
                }
            }
        } else {
            // Activate() should not return an error
            // if Activate() returns an error, the icon of the previously activated TextService will be displayed, which may confuse the user
            tracing::error!("Failed to initialize IPC service");
            return Ok(());
        }

        let mut text_service = self.borrow_mut()?;

        text_service.this = Some(self.to_interface::<ITfTextInputProcessor>());
        text_service.tid = tid;
        let thread_mgr = ptim.as_ref().context("Thread manager is null")?;
        text_service.thread_mgr = Some(thread_mgr.clone());

        // initialize key event sink
        tracing::debug!("AdviseKeyEventSink");

        unsafe {
            thread_mgr.cast::<ITfKeystrokeMgr>()?.AdviseKeyEventSink(
                tid,
                &text_service.this::<ITfKeyEventSink>()?,
                true,
            )?;
        };

        // initialize thread manager event sink
        tracing::debug!("AdviseThreadMgrEventSink");
        unsafe {
            let cookie = thread_mgr.cast::<ITfSource>()?.AdviseSink(
                &ITfThreadMgrEventSink::IID,
                &text_service.this::<ITfThreadMgrEventSink>()?,
            )?;
            text_service.thread_mgr_sink_cookie = Some(cookie);
        };

        // initialize text layout sink
        tracing::debug!("AdviseTextLayoutSink");
        let doc_mgr = unsafe { thread_mgr.GetFocus() };
        if let Ok(doc_mgr) = doc_mgr {
            // フォーカスが移れば登録し直すので、context が無いなどで失敗しても続ける
            if let Err(error) = text_service.advise_text_layout_sink(doc_mgr) {
                tracing::warn!("Failed to advise the text layout sink: {error:?}");
            }
        }

        // initialize display attribute
        tracing::debug!("Initialize display attribute");
        let atom_map = unsafe {
            let mut map = HashMap::new();
            let category_mgr: ITfCategoryMgr =
                CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;

            for guid in [
                GUID_DISPLAY_ATTRIBUTE,
                GUID_DISPLAY_ATTRIBUTE_TARGET,
                GUID_DISPLAY_ATTRIBUTE_CONVERTED,
            ] {
                let atom = category_mgr.RegisterGUID(&guid)?;
                map.insert(guid, atom);
            }
            map
        };

        text_service.display_attribute_atom = atom_map;

        // initialize langbar
        tracing::debug!("Initialize langbar");
        unsafe {
            thread_mgr
                .cast::<ITfLangBarItemMgr>()?
                .AddItem(&text_service.this::<ITfLangBarItemButton>()?)?;
        };

        tracing::debug!("Activate success");

        Ok(())
    }

    /// `Activate` で登録したものを外す。途中で失敗した `Activate` からも呼ぶので、
    /// 登録が無いものがあってもよく、1 つが失敗しても残りを続ける。
    fn release(&self) {
        // 自分への参照を手放して循環を切る。以下の後片付けは `this` を使わない
        match self.borrow_mut() {
            Ok(mut text_service) => text_service.this = None,
            Err(error) => tracing::warn!("Failed to release the self reference: {error:?}"),
        }

        // 候補の窓はプロセス間で 1 つなので、このインスタンスが出していたときだけ隠す
        let showing_candidates = self.borrow().is_ok_and(|text_service| {
            let composing = text_service
                .borrow_composition()
                .is_ok_and(|composition| composition.state != CompositionState::None);
            composing || text_service.candidate_ui.is_some()
        });

        // 候補一覧を閉じる（以下で self を借りる前に）
        self.end_candidate_ui_element();
        if showing_candidates {
            let ipc_service = IMEState::get()
                .ok()
                .and_then(|state| state.ipc_service.clone());
            if let Some(mut ipc_service) = ipc_service {
                warn_on_error("hide the candidate window", ipc_service.hide_window());
            }
        }

        warn_on_error("end the composition", self.end_composition());

        let registered = self.borrow().ok().and_then(|text_service| {
            let thread_mgr = text_service.thread_mgr.clone()?;
            Some((thread_mgr, text_service.tid))
        });
        if let Some((thread_mgr, tid)) = &registered {
            tracing::debug!("UnadviseKeyEventSink");
            warn_on_error(
                "unadvise the key event sink",
                thread_mgr
                    .cast::<ITfKeystrokeMgr>()
                    .and_then(|manager| unsafe { manager.UnadviseKeyEventSink(*tid) }),
            );

            tracing::debug!("Remove langbar");
            warn_on_error(
                "remove the language bar item",
                thread_mgr
                    .cast::<ITfLangBarItemMgr>()
                    .and_then(|manager| unsafe {
                        manager.RemoveItem(&self.to_interface::<ITfLangBarItemButton>())
                    }),
            );
        }

        let mut text_service = match self.borrow_mut() {
            Ok(text_service) => text_service,
            Err(error) => {
                tracing::warn!("Failed to release the sinks: {error:?}");
                return;
            }
        };

        // remove thread manager event sink
        tracing::debug!("UnadviseThreadMgrEventSink");
        if let Some(cookie) = text_service.thread_mgr_sink_cookie.take() {
            if let Some((thread_mgr, _)) = &registered {
                warn_on_error(
                    "unadvise the thread manager event sink",
                    thread_mgr
                        .cast::<ITfSource>()
                        .and_then(|source| unsafe { source.UnadviseSink(cookie) }),
                );
            }
        }

        // remove text layout sink
        tracing::debug!("UnadviseTextLayoutSink");
        warn_on_error(
            "unadvise the text layout sink",
            text_service.unadvise_text_layout_sink(),
        );

        // clear display attribute
        text_service.display_attribute_atom.clear();

        text_service.tid = 0;
        text_service.thread_mgr = None;
    }
}

fn warn_on_error<E: std::fmt::Debug>(action: &str, result: std::result::Result<(), E>) {
    if let Err(error) = result {
        tracing::warn!("Failed to {action}: {error:?}");
    }
}

impl ITfTextInputProcessor_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        crate::error_log::setup();
        tracing::debug!("Activated with tid: {tid}");

        let result = self.activate(ptim, tid);
        if result.is_err() {
            // Deactivate が呼ばれなくても、登録した sink が残らず解放できるようにする
            self.release();
        }

        result
    }

    #[macros::anyhow]
    fn Deactivate(&self) -> Result<()> {
        tracing::debug!("Deactivated");

        self.release();

        tracing::debug!("Deactivate success");

        Ok(())
    }
}

impl ITfTextInputProcessorEx_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn ActivateEx(&self, ptim: Ref<ITfThreadMgr>, tid: u32, _dwflags: u32) -> Result<()> {
        // called when the text service is activated
        // if this function is implemented, the Activate() function won't be called
        // so we need to call the Activate function manually
        tracing::debug!("Activated(Ex) with tid: {tid}");
        self.Activate(ptim, tid)?;
        Ok(())
    }
}
