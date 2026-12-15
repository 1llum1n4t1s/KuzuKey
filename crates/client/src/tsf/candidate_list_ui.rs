//! 候補一覧の TSF UIElement。スクリーンリーダーや、候補を自分で描くアプリに候補を渡す。
//!
//! 言語バーの `ITfLangBarItem::Show` と名前が重なるのと、`BeginUIElement`・`UpdateUIElement` の
//! 最中に sink が読み返すため、TextService とは別の COM オブジェクトに内容の写しを持たせる。

use std::cell::{RefCell, RefMut};

use anyhow::Result;
use shared::CANDIDATE_PAGE_SIZE;
use windows::{
    core::{implement, ComObject, Interface as _, BOOL, BSTR, GUID},
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, TRUE},
        UI::TextServices::{
            ITfCandidateListUIElement, ITfCandidateListUIElement_Impl, ITfDocumentMgr,
            ITfUIElement, ITfUIElementMgr, ITfUIElement_Impl, TF_CLUIE_COUNT, TF_CLUIE_CURRENTPAGE,
            TF_CLUIE_DOCUMENTMGR, TF_CLUIE_PAGEINDEX, TF_CLUIE_SELECTION, TF_CLUIE_STRING,
        },
    },
};

use crate::{
    engine::{
        candidate_page::{current_page, page_count},
        ipc_service::IPCService,
        state::IMEState,
    },
    globals::GUID_CANDIDATE_LIST_UI_ELEMENT,
};

use super::{factory::TextServiceFactory, thread_bound::ThreadBound};

/// 中身（候補の文字列）が変わったときの変更フラグ。
const CONTENT_FLAGS: u32 = TF_CLUIE_COUNT
    | TF_CLUIE_STRING
    | TF_CLUIE_SELECTION
    | TF_CLUIE_PAGEINDEX
    | TF_CLUIE_CURRENTPAGE;

/// 前に渡した内容との差を `TF_CLUIE_*` で表す。
fn updated_flags(
    old_texts: &[String],
    old_selection: u32,
    new_texts: &[String],
    new_selection: u32,
) -> u32 {
    if old_texts != new_texts {
        return CONTENT_FLAGS;
    }
    if old_selection == new_selection {
        return 0;
    }
    if current_page(old_selection as usize) == current_page(new_selection as usize) {
        TF_CLUIE_SELECTION
    } else {
        TF_CLUIE_SELECTION | TF_CLUIE_CURRENTPAGE
    }
}

#[derive(Debug, Default)]
struct Snapshot {
    texts: Vec<String>,
    selection: u32,
    updated_flags: u32,
    doc_mgr: Option<ITfDocumentMgr>,
    shown: bool,
    /// `EndUIElement` の後は、ui の窓を触らない
    active: bool,
}

#[implement(ITfCandidateListUIElement, Agile = false)]
#[derive(Debug)]
pub struct CandidateListUIElement {
    snapshot: ThreadBound<RefCell<Snapshot>>,
}

impl CandidateListUIElement {
    fn new(texts: &[String], selection: u32, doc_mgr: Option<ITfDocumentMgr>) -> Self {
        Self {
            snapshot: ThreadBound::new(RefCell::new(Snapshot {
                texts: texts.to_vec(),
                selection,
                updated_flags: CONTENT_FLAGS | TF_CLUIE_DOCUMENTMGR,
                doc_mgr,
                shown: true,
                active: true,
            })),
        }
    }

    fn snapshot_mut(&self) -> Result<RefMut<'_, Snapshot>> {
        Ok(self.snapshot.get()?.try_borrow_mut()?)
    }

    fn update(&self, texts: &[String], selection: u32) -> Result<()> {
        let mut snapshot = self.snapshot_mut()?;
        snapshot.updated_flags =
            updated_flags(&snapshot.texts, snapshot.selection, texts, selection);
        snapshot.texts = texts.to_vec();
        snapshot.selection = selection;
        Ok(())
    }

    fn is_shown(&self) -> bool {
        self.read(|snapshot| snapshot.shown).unwrap_or(false)
    }

    /// 別のスレッドからの呼び出しも、借りられないときと同じく E_FAIL にする。
    fn read<T>(&self, f: impl FnOnce(&Snapshot) -> T) -> windows::core::Result<T> {
        let snapshot = self.snapshot.get().ok().and_then(|s| s.try_borrow().ok());
        match snapshot {
            Some(snapshot) => Ok(f(&snapshot)),
            None => Err(E_FAIL.into()),
        }
    }
}

impl ITfUIElement_Impl for CandidateListUIElement_Impl {
    fn GetDescription(&self) -> windows::core::Result<BSTR> {
        Ok(BSTR::from("候補一覧"))
    }

    fn GetGUID(&self) -> windows::core::Result<GUID> {
        Ok(GUID_CANDIDATE_LIST_UI_ELEMENT)
    }

    fn Show(&self, bshow: BOOL) -> windows::core::Result<()> {
        crate::guard::result(|| {
            let active = {
                let Ok(mut snapshot) = self.snapshot_mut() else {
                    return Err(E_FAIL.into());
                };
                snapshot.shown = bshow.as_bool();
                snapshot.active
            };

            if active {
                let result = ipc().and_then(|mut ipc_service| {
                    if bshow.as_bool() {
                        ipc_service.show_window()
                    } else {
                        ipc_service.hide_window()
                    }
                });
                if let Err(error) = result {
                    tracing::warn!("Failed to show or hide the candidate window: {error:?}");
                }
            }

            Ok(())
        })
    }

    fn IsShown(&self) -> windows::core::Result<BOOL> {
        self.read(|snapshot| snapshot.shown.into())
    }
}

impl ITfCandidateListUIElement_Impl for CandidateListUIElement_Impl {
    fn GetUpdatedFlags(&self) -> windows::core::Result<u32> {
        self.read(|snapshot| snapshot.updated_flags)
    }

    fn GetDocumentMgr(&self) -> windows::core::Result<ITfDocumentMgr> {
        self.read(|snapshot| snapshot.doc_mgr.clone())?
            .ok_or_else(|| E_FAIL.into())
    }

    fn GetCount(&self) -> windows::core::Result<u32> {
        self.read(|snapshot| snapshot.texts.len() as u32)
    }

    fn GetSelection(&self) -> windows::core::Result<u32> {
        self.read(|snapshot| snapshot.selection)
    }

    fn GetString(&self, uindex: u32) -> windows::core::Result<BSTR> {
        self.read(|snapshot| {
            snapshot
                .texts
                .get(uindex as usize)
                .map(|text| BSTR::from(text.as_str()))
        })?
        .ok_or_else(|| E_INVALIDARG.into())
    }

    fn GetPageIndex(
        &self,
        pindex: *mut u32,
        usize: u32,
        pupagecnt: *mut u32,
    ) -> windows::core::Result<()> {
        if pupagecnt.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let pages = self.read(|snapshot| page_count(snapshot.texts.len()))?;
        unsafe {
            *pupagecnt = pages as u32;
            if !pindex.is_null() {
                for page in 0..pages.min(usize as usize) {
                    *pindex.add(page) = (page * CANDIDATE_PAGE_SIZE) as u32;
                }
            }
        }
        Ok(())
    }

    fn SetPageIndex(&self, _pindex: *const u32, _upagecnt: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCurrentPage(&self) -> windows::core::Result<u32> {
        self.read(|snapshot| current_page(snapshot.selection as usize) as u32)
    }
}

/// `BeginUIElement` から `EndUIElement` までの間の UIElement。
#[derive(Debug, Clone)]
pub struct ActiveCandidateUi {
    element: ComObject<CandidateListUIElement>,
    id: u32,
}

/// IMEState のロックを持ったままにしないよう、ipc は複製して使う。
fn ipc() -> Result<IPCService> {
    let ipc_service = IMEState::get()?.ipc_service.clone();
    ipc_service.ok_or_else(|| anyhow::anyhow!("ipc_service is None"))
}

// sink は TSF の呼び出しの中で UIElement を読み返すので、呼ぶ間は self を借りたままにしない
impl TextServiceFactory {
    /// 候補一覧を開く。開いていれば内容を更新する。
    pub fn candidate_ui_open(&self, texts: &[String], selection: i32) -> Result<()> {
        let active = self.borrow()?.candidate_ui.clone();
        let show = if let Some(active) = active {
            self.candidate_ui_update(texts, selection);
            active.element.is_shown()
        } else {
            self.begin_candidate_ui_element(texts, selection)
                .unwrap_or_else(|error| {
                    tracing::warn!("Failed to begin the candidate UI element: {error:?}");
                    true
                })
        };

        // アプリが候補を自分で描くときは、ui の窓を出さない
        if show {
            ipc()?.show_window()?;
        }

        Ok(())
    }

    /// UIElement を始める。戻り値は、ui の窓を出すかどうか。
    fn begin_candidate_ui_element(&self, texts: &[String], selection: i32) -> Result<bool> {
        let (thread_mgr, context) = {
            let text_service = self.borrow()?;
            (text_service.thread_mgr()?, text_service.context.clone())
        };
        let doc_mgr = context.and_then(|context| unsafe { context.GetDocumentMgr() }.ok());
        let manager = thread_mgr.cast::<ITfUIElementMgr>()?;
        let element = ComObject::new(CandidateListUIElement::new(
            texts,
            u32::try_from(selection).unwrap_or(0),
            doc_mgr,
        ));

        let ui_element = element
            .to_interface::<ITfCandidateListUIElement>()
            .cast::<ITfUIElement>()?;

        let mut show = TRUE;
        let mut id = 0;
        unsafe {
            manager.BeginUIElement(&ui_element, &mut show, &mut id)?;
        }
        if !show.as_bool() {
            element.snapshot_mut()?.shown = false;
        }

        match self.borrow_mut() {
            Ok(mut text_service) => {
                text_service.candidate_ui = Some(ActiveCandidateUi {
                    element: element.clone(),
                    id,
                });
            }
            Err(error) => {
                // 後で終わらせられないので、ここで終わらせる
                unsafe { manager.EndUIElement(id)? };
                return Err(error);
            }
        }

        Ok(element.is_shown())
    }

    /// 開いている候補一覧の内容を更新する。開いていなければ何もしない。
    pub fn candidate_ui_update(&self, texts: &[String], selection: i32) {
        let result = (|| -> Result<()> {
            let (active, thread_mgr) = {
                let text_service = self.borrow()?;
                let Some(active) = text_service.candidate_ui.clone() else {
                    return Ok(());
                };
                (active, text_service.thread_mgr()?)
            };
            active
                .element
                .update(texts, u32::try_from(selection).unwrap_or(0))?;
            unsafe {
                thread_mgr
                    .cast::<ITfUIElementMgr>()?
                    .UpdateUIElement(active.id)?;
            }
            Ok(())
        })();

        if let Err(error) = result {
            tracing::warn!("Failed to update the candidate UI element: {error:?}");
        }
    }

    /// 開いている UIElement を終わらせる。失敗しても呼び出し元は止めない。
    pub fn end_candidate_ui_element(&self) {
        let result = (|| -> Result<()> {
            let (active, thread_mgr) = {
                let mut text_service = self.borrow_mut()?;
                let Some(active) = text_service.candidate_ui.take() else {
                    return Ok(());
                };
                (active, text_service.thread_mgr()?)
            };
            active.element.snapshot_mut()?.active = false;
            unsafe {
                thread_mgr
                    .cast::<ITfUIElementMgr>()?
                    .EndUIElement(active.id)?;
            }
            Ok(())
        })();

        if let Err(error) = result {
            tracing::warn!("Failed to end the candidate UI element: {error:?}");
        }
    }

    /// 候補一覧を閉じて、ui の窓を隠す。
    pub fn candidate_ui_close(&self) -> Result<()> {
        self.end_candidate_ui_element();
        ipc()?.hide_window()
    }
}
