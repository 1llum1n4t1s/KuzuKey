use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::HashMap,
    sync::atomic::AtomicU64,
    time::{Duration, Instant},
};

use windows::{
    core::{Interface, GUID},
    Win32::UI::TextServices::{ITfContext, ITfTextInputProcessor, ITfThreadMgr},
};

use anyhow::{Context, Result};

use crate::engine::{
    composition::Composition,
    rewrite::{Inbox, Job},
};

use super::{candidate_list_ui::ActiveCandidateUi, rewrite_window::RewriteWindow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdatePosState {
    #[default]
    Idle,
    Updating {
        suppress_layout_until: Instant,
    },
    SuppressingLayoutChange {
        until: Instant,
    },
}

impl UpdatePosState {
    const LAYOUT_CHANGE_SUPPRESSION: Duration = Duration::from_millis(200);

    pub fn try_begin_update(&mut self, now: Instant) -> bool {
        if matches!(self, Self::Updating { .. }) {
            return false;
        }

        *self = Self::Updating {
            suppress_layout_until: now + Self::LAYOUT_CHANGE_SUPPRESSION,
        };

        true
    }

    pub fn finish_update(&mut self, now: Instant) {
        *self = match *self {
            Self::Updating {
                suppress_layout_until,
            } if now <= suppress_layout_until => Self::SuppressingLayoutChange {
                until: suppress_layout_until,
            },
            Self::Updating { .. } => Self::Idle,
            state => state,
        };
    }

    pub fn should_skip_layout_change(&mut self, now: Instant) -> bool {
        match *self {
            Self::Idle => false,
            Self::Updating { .. } => true,
            Self::SuppressingLayoutChange { until } if now <= until => true,
            Self::SuppressingLayoutChange { .. } => {
                *self = Self::Idle;
                false
            }
        }
    }
}

#[derive(Default, Debug)]
pub struct TextService {
    pub tid: u32,
    pub thread_mgr: Option<ITfThreadMgr>,
    pub context: Option<ITfContext>,
    pub composition: RefCell<Composition>,
    pub update_pos_state: UpdatePosState,
    pub display_attribute_atom: HashMap<GUID, u32>,
    /// 自分への参照。循環するので `Activate` から `Deactivate` までの間だけ持つ
    pub this: Option<ITfTextInputProcessor>,
    // sink の登録はスレッドごとの TIP のものなので、プロセス共有の `IMEState` には置かない
    pub thread_mgr_sink_cookie: Option<u32>,
    /// text layout sink を登録した context と cookie
    pub layout_sink: Option<(ITfContext, u32)>,
    /// text edit sink を登録した context と cookie
    pub edit_sink: Option<(ITfContext, u32)>,
    ///`BeginUIElement` から `EndUIElement` までの間だけ `Some`
    pub candidate_ui: Option<ActiveCandidateUi>,
    /// 実行中の言い換え。言い換え中でなくなったら捨てる
    pub rewrite_job: Option<Job>,
    pub rewrite_inbox: Inbox,
    pub rewrite_generation: AtomicU64,
    /// 最初の言い換えで作り、`release` で捨てる
    pub rewrite_window: Option<RewriteWindow>,
    /// 言い換えを終わらせたキー。離すまでの繰り返しをアプリに渡さない
    pub rewrite_end_key: Cell<Option<usize>>,
}

impl TextService {
    pub fn this<I: Interface>(&self) -> Result<I> {
        if let Some(this) = self.this.as_ref() {
            Ok(this.cast()?)
        } else {
            anyhow::bail!("this is null");
        }
    }

    pub fn thread_mgr(&self) -> Result<ITfThreadMgr> {
        self.thread_mgr.clone().context("Thread manager is null")
    }

    pub fn context<I: Interface>(&self) -> Result<I> {
        let context = self.context.as_ref().context("Context is null")?;
        Ok(context.cast()?)
    }

    pub fn borrow_composition(&self) -> Result<Ref<'_, Composition>> {
        Ok(self.composition.try_borrow()?)
    }

    pub fn borrow_mut_composition(&self) -> Result<RefMut<'_, Composition>> {
        Ok(self.composition.try_borrow_mut()?)
    }
}
