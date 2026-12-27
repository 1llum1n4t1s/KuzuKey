//! 選択の変化の検知。選択した文章の上の「言い換え」ボタンに使う。
//!
//! 打鍵のたびに呼ばれるので、選択が空なら何もしない。

use windows::{
    core::{Interface as _, Ref},
    Win32::UI::TextServices::{
        ITfContext, ITfDocumentMgr, ITfEditRecord, ITfSource, ITfTextEditSink, ITfTextEditSink_Impl,
    },
};

use anyhow::Result;

use crate::engine::composition::warn_on_error;

use super::{factory::TextServiceFactory_Impl, text_service::TextService};

impl ITfTextEditSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnEndEdit(
        &self,
        pic: Ref<ITfContext>,
        ecreadonly: u32,
        peditrecord: Ref<ITfEditRecord>,
    ) -> Result<()> {
        let (Some(context), Some(record)) = (pic.as_ref(), peditrecord.as_ref()) else {
            return Ok(());
        };
        // 文章だけが変わることもあるので、選択の変化に限らず確かめる
        self.check_rewrite_target(context, ecreadonly);
        if unsafe { record.GetSelectionStatus() }?.as_bool() {
            self.watch_selection(context, ecreadonly);
        }
        Ok(())
    }
}

impl TextService {
    pub fn advise_text_edit_sink(&mut self, doc_mgr: ITfDocumentMgr) -> Result<()> {
        // 古い方を外せなくても、新しい方は登録する（古い方は手放し済み）
        warn_on_error(
            "unadvise the text edit sink",
            self.unadvise_text_edit_sink(),
        );

        unsafe {
            let context = doc_mgr.GetTop()?;

            let cookie = context
                .cast::<ITfSource>()?
                .AdviseSink(&ITfTextEditSink::IID, &self.this::<ITfTextEditSink>()?)?;

            self.edit_sink = Some((context, cookie));

            Ok(())
        }
    }

    pub fn unadvise_text_edit_sink(&mut self) -> Result<()> {
        if let Some((context, cookie)) = self.edit_sink.take() {
            unsafe {
                context.cast::<ITfSource>()?.UnadviseSink(cookie)?;
            }
        }

        Ok(())
    }
}
