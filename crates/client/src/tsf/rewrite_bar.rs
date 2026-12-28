//! 選択した文章の上の「言い換え・翻訳」ボタン。アプリの窓を owner にした小さな半透明の窓に、GDI で描く。
//!
//! 全アプリに読み込まれる DLL の中の窓なので、文言は固定で、COM への参照も本文も持たない。
//! 押されたら、通知の窓へ世代を `PostMessage` するだけで、処理は通知の窓が行う。

use std::{cell::Cell, rc::Rc};

use anyhow::{Context as _, Result};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
            GetSysColor, MonitorFromRect, ScreenToClient, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
            BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
            COLOR_WINDOW, COLOR_WINDOWTEXT, DIB_RGB_COLORS, HBITMAP, HDC, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, SYS_COLOR_INDEX,
        },
        System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
        UI::{
            Accessibility::{NotifyWinEvent, HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Controls::WM_MOUSELEAVE,
            HiDpi::{
                GetDpiForWindow, SetThreadDpiAwarenessContext,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            },
            Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            TextServices::{ITfContext, ITfRange},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, GetWindowRect,
                IsWindowVisible, LoadCursorW, PostMessageW, RegisterClassExW, SetCursor,
                SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, UpdateLayeredWindow,
                CHILDID_SELF, EVENT_OBJECT_IME_HIDE, EVENT_OBJECT_IME_SHOW, GWLP_USERDATA,
                HTCLIENT, HTTRANSPARENT, IDC_HAND, MA_NOACTIVATE, OBJID_CLIENT,
                SPI_GETHIGHCONTRAST, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                ULW_ALPHA, WINDOW_EX_STYLE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
                WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};

use crate::{
    engine::{
        client_action::SelectedText,
        rewrite_bar::{place, Machine},
        rewrite_shape::{compose, Shape},
        rewrite_theme::{blend, palette},
    },
    globals::DllModule,
};

use super::rewrite_label::{rasterize, Font, Label};

const CLASS_NAME: PCWSTR = w!("KuzuKeyRewriteButton");
pub const LABEL: &str = "言い換え・翻訳";
/// 高さと、選択との間隔（DIP）。幅は、文字に合わせる
const HEIGHT: i32 = 30;
const GAP: i32 = 6;
/// 文字の大きさ、左右の余白、文言とキーの表記の間隔（DIP）
const LABEL_SIZE: i32 = 14;
const KEY_SIZE: i32 = 12;
const PADDING: i32 = 12;
const SPACING: i32 = 10;
/// 影のための余白（DIP）。`base.css` の `body` の余白と同じ
const MARGIN: i32 = 7;

/// ボタンを出す相手の位置。
#[derive(Clone, Copy)]
pub struct Anchor {
    /// 選択した文章の範囲（物理 px）
    pub selection: RECT,
    /// アプリの窓。ボタンの owner にする
    pub owner: HWND,
    /// 読んだときのフォーカス。変われば消す
    pub focus: HWND,
}

/// ボタンの見た目を決める設定。
#[derive(Clone, Default)]
pub struct Look {
    /// 「外観」のテーマの名前
    pub theme: String,
    pub font: Font,
    /// 言い換えのキーの表記。キーが「なし」なら無い
    pub shortcut: Option<&'static str>,
}

/// ボタンの状態。`Debug` に本文や範囲を出さない。
#[derive(Default)]
pub struct Bar {
    pub machine: Machine,
    /// 前に見た選択の範囲。同じ選択には出し直さない
    pub seen: Option<ITfRange>,
    pub context: Option<ITfContext>,
    /// 出したときの選択。押されたときの照合に使う
    pub selected: Option<SelectedText>,
    pub anchor: Option<Anchor>,
    pub window: Option<BarWindow>,
    /// 出すと決めたときの設定
    pub look: Look,
    /// タイマーと通知を受ける窓
    pub notify: HWND,
}

impl std::fmt::Debug for Bar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bar(..)")
    }
}

/// 窓のプロシージャが使う値。`WM_NCDESTROY` で解放する。
struct Data {
    notify: HWND,
    /// 押されたことを知らせるメッセージ
    click: u32,
    generation: u32,
    dpi: u32,
    theme: String,
    /// 文言と、あればキーの表記
    labels: Vec<Label>,
    /// ボタンの幅（物理 px）
    width: i32,
    hover: Cell<bool>,
    pressed: Cell<bool>,
    /// 生きている間の HWND。owner と一緒に消えることがある
    alive: Rc<Cell<isize>>,
}

impl Data {
    fn scale(&self, dip: i32) -> i32 {
        scale(dip, self.dpi)
    }

    /// 窓の中の、影の余白を除いたボタンの範囲。
    fn button(&self) -> RECT {
        let margin = self.scale(MARGIN);
        RECT {
            left: margin,
            top: margin,
            right: margin + self.width,
            bottom: margin + self.scale(HEIGHT),
        }
    }

    fn contains(&self, point: POINT) -> bool {
        let button = self.button();
        (button.left..button.right).contains(&point.x)
            && (button.top..button.bottom).contains(&point.y)
    }
}

fn scale(dip: i32, dpi: u32) -> i32 {
    dip * dpi as i32 / 96
}

/// 出しているボタン。捨てると消える。
pub struct BarWindow {
    alive: Rc<Cell<isize>>,
}

impl BarWindow {
    pub fn is_alive(&self) -> bool {
        self.alive.get() != 0
    }

    /// `anchor` の上（入らなければ下）に出す。置ける場所が無ければ `None`。
    pub fn show(
        anchor: Anchor,
        look: Look,
        notify: HWND,
        click: u32,
        generation: u32,
    ) -> Result<Option<Self>> {
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let shown = Self::show_per_monitor(anchor, look, notify, click, generation);
        if !previous.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(previous) };
        }
        shown
    }

    fn show_per_monitor(
        anchor: Anchor,
        look: Look,
        notify: HWND,
        click: u32,
        generation: u32,
    ) -> Result<Option<Self>> {
        let instance = HINSTANCE::from(DllModule::hinst()?);
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // 登録済みなら失敗するが、そのまま使える。登録できていなければ、窓の作成が失敗する
        unsafe { RegisterClassExW(&class) };

        let selection = anchor.selection;
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let handle = unsafe { MonitorFromRect(&selection, MONITOR_DEFAULTTONEAREST) };
        anyhow::ensure!(
            unsafe { GetMonitorInfoW(handle, &mut monitor) }.as_bool(),
            "Failed to get the work area"
        );
        let title = HSTRING::from(LABEL);
        let create = |style: WINDOW_EX_STYLE, owner: Option<HWND>| unsafe {
            CreateWindowExW(
                style,
                CLASS_NAME,
                &title,
                WS_POPUP,
                // 出すモニターの DPI を取るために、そのモニターの中に作る（選択の左上は、別のモニターのことがある）
                monitor.rcWork.left,
                monitor.rcWork.top,
                0,
                0,
                owner,
                None,
                Some(instance),
                None,
            )
        };
        let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let owner = (!anchor.owner.0.is_null()).then_some(anchor.owner);
        let hwnd = match owner.map(|owner| create(style, Some(owner))) {
            Some(Ok(hwnd)) => hwnd,
            // owner を付けて作れなければ、一番手前に出す
            _ => create(style | WS_EX_TOPMOST, None).context("Failed to create the button")?,
        };

        let alive = Rc::new(Cell::new(hwnd.0 as isize));
        // ここから先の失敗は、`window` を捨てることで後始末する
        let window = Self {
            alive: alive.clone(),
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let labels = [(Some(LABEL), LABEL_SIZE), (look.shortcut, KEY_SIZE)]
            .into_iter()
            .filter_map(|(text, size)| Some(rasterize(text?, &look.font, size, dpi)))
            .collect::<Result<Vec<_>>>()?;
        let data = Data {
            notify,
            click,
            generation,
            dpi,
            theme: look.theme,
            width: button_width(&labels, dpi),
            labels,
            hover: Cell::new(false),
            pressed: Cell::new(false),
            alive,
        };
        let painted = render(&data)?;
        let button = data.button();
        let data = Box::into_raw(Box::new(data));
        // 32 ビットでは引数の型が `i32` になる
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as _) };
        let size = (button.right - button.left, button.bottom - button.top);
        let mut app = RECT::default();
        // アプリの窓が分からなければ、作業領域だけで決める
        if anchor.owner.0.is_null() || unsafe { GetWindowRect(anchor.owner, &mut app) }.is_err() {
            app = monitor.rcWork;
        }
        let Some((x, y)) = place(selection, app, monitor.rcWork, size, scale(GAP, dpi)) else {
            return Ok(None);
        };
        let margin = button.left;
        painted.show(hwnd, Some((x - margin, y - margin)))?;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            notify_ime(EVENT_OBJECT_IME_SHOW, hwnd);
        }
        Ok(Some(window))
    }
}

impl Drop for BarWindow {
    fn drop(&mut self) {
        let hwnd = self.alive.get();
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        // 置けずに出さなかった窓は、知らせない
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            unsafe { notify_ime(EVENT_OBJECT_IME_HIDE, hwnd) };
        }
        if let Err(error) = unsafe { DestroyWindow(hwnd) } {
            tracing::warn!("Failed to destroy the button: {error:?}");
        }
    }
}

/// ストアアプリの light dismiss に、IME の窓として加わる。
///
/// # Safety
/// `hwnd` は、このスレッドの窓であること。
unsafe fn notify_ime(event: u32, hwnd: HWND) {
    NotifyWinEvent(event, hwnd, OBJID_CLIENT.0, CHILDID_SELF as i32);
}

/// 色は `0xRRGGBB`。
struct Colors {
    background: u32,
    /// 左端・中央・右端の色。あれば `background` の代わりに塗る
    gradient: Option<[u32; 3]>,
    text: u32,
    border: u32,
    /// 枠の太さ・角の半径（DIP）
    frame: i32,
    radii: [i32; 2],
    shadow: (u32, u32),
}

fn system_color(index: SYS_COLOR_INDEX) -> u32 {
    // `0xBBGGRR` で返る
    unsafe { GetSysColor(index) }.swap_bytes() >> 8
}

fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some(std::ptr::from_mut(&mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && info.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0
}

fn dark_apps() -> bool {
    let mut light = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut light).cast()),
            Some(&mut size),
        )
    };
    read.0 == 0 && light == 0
}

/// ハイコントラストでは Windows の色、ほかは候補ウィンドウと同じテーマの色にする。
fn colors(theme: &str, hover: bool) -> Colors {
    let palette = palette(theme, dark_apps);
    let mut colors = Colors {
        background: palette.surface,
        gradient: palette.gradient.map(|gradient| gradient.surface),
        text: palette.label,
        border: palette.border,
        frame: palette.frame,
        radii: palette.radii,
        shadow: palette.shadow,
    };
    if high_contrast() {
        let (background, text) = if hover {
            (COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT)
        } else {
            (COLOR_WINDOW, COLOR_WINDOWTEXT)
        };
        colors.background = system_color(background);
        colors.gradient = None;
        colors.text = system_color(text);
        colors.border = system_color(COLOR_WINDOWTEXT);
    } else if hover {
        colors.background = palette.accent;
        colors.gradient = palette.gradient.map(|gradient| gradient.accent);
        colors.text = palette.on_accent;
    }
    colors
}

/// 窓に渡す、不透明度つきの画像。
struct Painted {
    dc: HDC,
    bitmap: HBITMAP,
    /// 影の余白を含む大きさ
    size: SIZE,
}

impl Drop for Painted {
    fn drop(&mut self) {
        // SAFETY: `render` が作ったもので、ほかでは使っていない
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Painted {
    /// `position` が無ければ、今の位置のまま画像だけを替える。
    fn show(&self, hwnd: HWND, position: Option<(i32, i32)>) -> Result<()> {
        let position = position.map(|(x, y)| POINT { x, y });
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                position.as_ref().map(std::ptr::from_ref),
                Some(&self.size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .context("Failed to draw the button")
    }
}

fn render(data: &Data) -> Result<Painted> {
    let button = data.button();
    let size = SIZE {
        cx: button.right + button.left,
        cy: button.bottom + button.top,
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            // 負なら、上の行から並ぶ
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .context("Failed to create the image of the button")?;
    let painted = Painted {
        dc: unsafe { CreateCompatibleDC(None) },
        bitmap,
        size,
    };
    anyhow::ensure!(
        !painted.dc.is_invalid() && !bits.is_null(),
        "Failed to prepare the image of the button"
    );
    let colors = colors(&data.theme, data.hover.get());
    let frame = data.scale(colors.frame).max(1);
    // SAFETY: `bits` は 32 ビットの画素が `cx * cy` 個並ぶ領域で、`painted` が生きている間は有効
    let pixels = unsafe {
        SelectObject(painted.dc, bitmap.into());
        std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size.cx * size.cy) as usize)
    };
    draw(pixels, size.cx, frame, &colors, data);
    let scale = data.dpi as f32 / 96.0;
    compose(
        pixels,
        &Shape {
            width: button.right - button.left,
            height: button.bottom - button.top,
            margin: button.left,
            radii: colors.radii.map(|radius| radius as f32 * scale),
            frame: frame as f32,
            border: colors.border,
            shadow: colors.shadow.0,
            shadow_alpha: colors.shadow.1 as f32 / 100.0,
            scale,
        },
    );
    Ok(painted)
}

/// 面と文字を描く。角丸・枠・影は `compose` が付ける。
fn draw(pixels: &mut [u32], stride: i32, frame: i32, colors: &Colors, data: &Data) {
    let button = data.button();
    let left = button.left + frame;
    let width = button.right - button.left - frame * 2;
    for row in pixels.chunks_mut(stride as usize) {
        for (pixel, x) in row.iter_mut().zip(0..) {
            *pixel = colors
                .gradient
                .map_or(colors.background, |stops| blend(stops, x - left, width));
        }
    }
    let mut x = button.left + data.scale(PADDING);
    for label in &data.labels {
        let y = button.top + (button.bottom - button.top - label.height) / 2;
        label.paint(pixels, stride, (x, y), colors.text);
        x += label.width + data.scale(SPACING);
    }
}

/// 文言と、あればキーの表記が入る幅（物理 px）。
fn button_width(labels: &[Label], dpi: u32) -> i32 {
    let text: i32 = labels.iter().map(|label| label.width).sum();
    let spaces = labels.len().saturating_sub(1) as i32;
    text + scale(SPACING, dpi) * spaces + scale(PADDING, dpi) * 2
}

fn redraw(hwnd: HWND, data: &Data) {
    if let Err(error) = render(data).and_then(|painted| painted.show(hwnd, None)) {
        tracing::warn!("Failed to redraw the button: {error:?}");
    }
}

/// メッセージの `lparam` にある位置。
fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam.0 as u16 as i16),
        y: i32::from((lparam.0 >> 16) as u16 as i16),
    }
}

/// # Safety
/// このクラスの窓のプロシージャからだけ呼ぶ。
unsafe fn handle(hwnd: HWND, message: u32, lparam: LPARAM) -> Option<LRESULT> {
    let data = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Data).as_ref()?;
    match message {
        WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
        // 影の上は、下にあるアプリの窓へ通す
        WM_NCHITTEST => {
            let mut at = point(lparam);
            let inside = ScreenToClient(hwnd, &mut at).as_bool() && data.contains(at);
            let hit = if inside {
                HTCLIENT as i32
            } else {
                HTTRANSPARENT
            };
            return Some(LRESULT(hit as isize));
        }
        WM_SETCURSOR => {
            SetCursor(Some(LoadCursorW(None, IDC_HAND).ok()?));
            return Some(LRESULT(1));
        }
        WM_MOUSEMOVE => {
            if !data.hover.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                redraw(hwnd, data);
            }
        }
        WM_MOUSELEAVE => {
            data.hover.set(false);
            data.pressed.set(false);
            redraw(hwnd, data);
        }
        WM_LBUTTONDOWN => data.pressed.set(true),
        WM_LBUTTONUP => {
            if data.pressed.replace(false) && data.contains(point(lparam)) {
                let posted = PostMessageW(
                    Some(data.notify),
                    data.click,
                    WPARAM(data.generation as usize),
                    LPARAM(0),
                );
                if let Err(error) = posted {
                    tracing::warn!("Failed to notify the click: {error:?}");
                }
            }
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guard::value(LRESULT(0), || {
        if message == WM_NCDESTROY {
            let data = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            if data != 0 {
                // SAFETY: `show` で `into_raw` した値で、USERDATA から外したので 1 回だけ戻す
                let data = unsafe { Box::from_raw(data as *mut Data) };
                data.alive.set(0);
            }
        }
        unsafe { handle(hwnd, message, lparam) }
            .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
    })
}
