use windows::Win32::Foundation::RECT;

pub const DELAY_MILLIS: u32 = 400;
pub const DEFER_MILLIS: u32 = 100;
pub const WATCH_MILLIS: u32 = 250;
const MAX_RETRIES: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Selected {
    Empty,
    Same,
    New,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Nothing,
    Hide,
    Restart,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Delayed {
    Ignore,
    Defer,
    Read(u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Watched {
    Keep,
    Conceal,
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

    pub fn is_shown(&self, generation: u32) -> bool {
        self.generation == generation && matches!(self.phase, Phase::Shown(_))
    }

    pub fn is_watching(&self) -> bool {
        matches!(self.phase, Phase::Shown(_) | Phase::Settling(_))
    }

    fn advance(&mut self, phase: Phase) {
        self.generation = self.generation.wrapping_add(1);
        self.phase = phase;
    }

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
    (rect.left <= rect.right
        && rect.top <= rect.bottom
        && (rect.left < rect.right || rect.top < rect.bottom))
        .then_some(rect)
}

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
