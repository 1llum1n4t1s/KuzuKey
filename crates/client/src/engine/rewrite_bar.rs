//! 選択した文章の上に出す「言い換え」ボタンの、状態と位置の計算。
//!
//! 窓や TSF には触れない。世代は、変化・表示・非表示のたびに進めて、古いタイマー・通知・クリックを捨てる。

use windows::Win32::Foundation::RECT;

/// 選択が変わってから、ボタンを出すまで待つ時間
pub const DELAY_MILLIS: u32 = 400;
/// ドラッグ中などで、出すのを延ばす時間。位置が取れないときのやり直しの間隔も同じ
pub const DEFER_MILLIS: u32 = 100;
/// 出している間の見張りの間隔
pub const WATCH_MILLIS: u32 = 250;
/// 位置が取れないときにやり直す回数
const MAX_RETRIES: u8 = 5;

/// 新しい選択の通知が、何を指すか。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Selected {
    Empty,
    /// 前に見た範囲のまま
    Same,
    New,
}

/// 選択の通知を受けた後にすること。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Nothing,
    /// 出していれば隠す
    Hide,
    /// 隠して、待ち時間を数え直す
    Restart,
}

/// 待ち時間が終わったときにすること。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Delayed {
    Ignore,
    Defer,
    /// この世代として、選択と位置を読む
    Read(u32),
}

/// 見張りで位置を読んだ後にすること。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Watched {
    Keep,
    /// 動き始めたので、いったん消す
    Conceal,
    /// 落ち着いたので、出し直す
    Show,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Delaying {
        retries: u8,
    },
    Reading {
        retries: u8,
    },
    Shown(RECT),
    /// 動いている間。直前に読んだ位置
    Settling(RECT),
}

#[derive(Debug, Default)]
pub struct Machine {
    phase: Phase,
    generation: u32,
}

impl Machine {
    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Idle
    }

    /// ボタンを出しているか（`generation` のもの）。クリックを受け付ける条件
    pub fn is_shown(&self, generation: u32) -> bool {
        self.generation == generation && matches!(self.phase, Phase::Shown(_))
    }

    /// 出しているか、動いていて一時的に消しているか。見張りを続ける条件
    pub fn is_watching(&self) -> bool {
        matches!(self.phase, Phase::Shown(_) | Phase::Settling(_))
    }

    fn advance(&mut self, phase: Phase) {
        self.generation = self.generation.wrapping_add(1);
        self.phase = phase;
    }

    /// 消す。`false` は、もともと何も待っていない。
    pub fn hide(&mut self) -> bool {
        if self.is_idle() {
            return false;
        }
        self.advance(Phase::Idle);
        true
    }

    pub fn select(&mut self, selected: Selected) -> Change {
        match selected {
            Selected::Empty => {
                if self.hide() {
                    Change::Hide
                } else {
                    Change::Nothing
                }
            }
            Selected::Same => Change::Nothing,
            Selected::New => {
                self.advance(Phase::Delaying { retries: 0 });
                Change::Restart
            }
        }
    }

    /// `pressed` は、マウスのボタンか Shift が押されている。
    pub fn delayed(&mut self, pressed: bool) -> Delayed {
        let Phase::Delaying { retries } = self.phase else {
            return Delayed::Ignore;
        };
        if pressed {
            return Delayed::Defer;
        }
        self.phase = Phase::Reading { retries };
        Delayed::Read(self.generation)
    }

    /// 位置がまだ取れない。`true` なら、少し待ってやり直す。
    pub fn retry(&mut self, generation: u32) -> bool {
        match self.phase {
            Phase::Reading { retries }
                if generation == self.generation && retries < MAX_RETRIES =>
            {
                self.phase = Phase::Delaying {
                    retries: retries + 1,
                };
                true
            }
            _ => false,
        }
    }

    /// 読んだ位置に出してよければ、出していることにする。
    pub fn show(&mut self, generation: u32, rect: RECT) -> bool {
        if generation != self.generation || !matches!(self.phase, Phase::Reading { .. }) {
            return false;
        }
        self.phase = Phase::Shown(rect);
        true
    }

    pub fn watch(&mut self, rect: RECT) -> Watched {
        match self.phase {
            Phase::Shown(shown) if shown != rect => {
                self.phase = Phase::Settling(rect);
                Watched::Conceal
            }
            Phase::Settling(last) if last == rect => {
                self.phase = Phase::Shown(rect);
                Watched::Show
            }
            Phase::Settling(_) => {
                self.phase = Phase::Settling(rect);
                Watched::Keep
            }
            _ => Watched::Keep,
        }
    }
}

/// 2 点の順を問わない矩形にする。
fn normalized(rect: RECT) -> RECT {
    RECT {
        left: rect.left.min(rect.right),
        top: rect.top.min(rect.bottom),
        right: rect.left.max(rect.right),
        bottom: rect.top.max(rect.bottom),
    }
}

fn intersect(a: RECT, b: RECT) -> Option<RECT> {
    let rect = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    // 幅か高さの片方が 0 でも、キャレットのような形なら使う
    (rect.left <= rect.right
        && rect.top <= rect.bottom
        && (rect.left < rect.right || rect.top < rect.bottom))
        .then_some(rect)
}

/// ボタンの左上。選択の上に出し、入らなければ下、それも入らなければ出さない。物理 px。
///
/// `selection` は文字の範囲、`app` はアプリの窓、`work` は作業領域、`size` はボタンの (幅, 高さ)。
pub fn place(
    selection: RECT,
    app: RECT,
    work: RECT,
    size: (i32, i32),
    gap: i32,
) -> Option<(i32, i32)> {
    if selection == RECT::default() {
        return None;
    }
    let visible = intersect(intersect(normalized(selection), app)?, work)?;
    let (width, height) = size;
    let x = visible
        .left
        .min(work.right.saturating_sub(width))
        .max(work.left);
    let above = visible.top.saturating_sub(gap).saturating_sub(height);
    let y = if above >= work.top {
        above
    } else {
        visible.bottom.saturating_add(gap)
    };
    (y.saturating_add(height) <= work.bottom).then_some((x, y))
}
