use std::sync::Arc;

use anyhow::Context as _;
use ipc::{WindowAction, WindowController, WindowService};
use kuzukey_server::TonicNamedPipeServer;
use shared::proto::window_service_server::WindowServiceServer;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::platform::windows::{EventLoopBuilderExtWindows, WindowExtWindows};
use tao::window::Window;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tonic::transport::Server;
use uiaccess::prepare_uiaccess_token;
use utils::{get_candidate_window_position, work_area};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE},
};

pub mod appearance;
pub mod candidate;
pub mod indicator;
pub mod ipc;
pub mod uiaccess;
pub mod utils;

#[derive(Debug)]
pub enum UserEvent {
    /// 候補ページが測った内容の大きさ（論理 px）と、そのとき描いていた内容の番号。
    Resize {
        width: f64,
        height: f64,
        seq: u64,
    },
    /// 候補ページの読み込みが終わった。
    Ready,
    UpdateInputMethod(String),
    WindowAction(WindowAction),
}

/// 候補ウィンドウの状態。
struct CandidateState {
    /// client から Show が来て、まだ Hide が来ていない。
    show_requested: bool,
    /// 候補の件数。
    count: usize,
    /// 最新の候補（JSON）。ページの読み込み後に送り直す。
    candidates: String,
    /// 最新の選択位置。負の値は、選択モードではない。
    selection: i32,
    /// 最後にページへ送った内容の番号。
    sent_seq: u64,
    /// 窓の大きさに反映した内容の番号。
    applied_seq: u64,
    /// 最後の入力位置（物理 px）。
    caret: Option<RECT>,
    /// 窓の大きさ（論理 px）。
    size: LogicalSize<f64>,
    /// 入力位置のモニターの作業領域の幅（論理 px）。
    max_width: f64,
}

impl CandidateState {
    fn next_seq(&mut self) -> u64 {
        self.sent_seq += 1;
        self.sent_seq
    }

    /// 最新の内容をページへ送り直すスクリプト。
    fn content_script(&self) -> String {
        let seq = self.sent_seq;
        let mut script = format!(
            "updateCandidates({},{seq});updateSelection({},{seq});",
            self.candidates, self.selection
        );
        if self.max_width < f64::MAX {
            script.push_str(&format!("setMaxWidth({});", self.max_width));
        }
        script
    }

    /// 出すのは、大きさを最新の内容に合わせてから（古い大きさのまま一瞬出ないようにする）。
    fn sync_visibility(&self, window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        if !self.show_requested || self.count == 0 {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        } else if self.applied_seq >= self.sent_seq {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    /// 入力位置と大きさから、位置と大きさを適用する。
    fn place(&self, window: &Window) {
        if let Some(caret) = &self.caret {
            let size = self.size.to_physical::<i32>(scale_factor_at(window, caret));
            let (x, y) = get_candidate_window_position(caret, size);
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
        // 別の拡大率のモニターへ移したあとで適用するため、位置の後に大きさを設定する
        window.set_inner_size(self.size);
    }
}

/// `caret` のあるモニターの拡大率。
fn scale_factor_at(window: &Window, caret: &RECT) -> f64 {
    window
        .monitor_from_point(caret.left as f64, caret.bottom as f64)
        .map(|monitor| monitor.scale_factor())
        .unwrap_or_else(|| window.scale_factor())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // WebView2 はこれらの環境変数を引数より優先して、実行ファイルや引数を差し替える。ui は UIAccess を
    // 持つので、利用者が設定できる値を受け取らない
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("WEBVIEW2_")
        {
            std::env::remove_var(name);
        }
    }
    // 既定の置き場は exe の隣（Program Files）で、昇格せずには作れない
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let folder = std::path::Path::new(&local)
            .join("KuzuKey")
            .join("WebView2");
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", folder);
    }

    // 配信版はマニフェストで UIAccess を持つ。開発版は昇格していないと得られないので、無いまま動く
    if let Err(error) = prepare_uiaccess_token() {
        eprintln!("UIAccess unavailable: {error:#}");
        let _ = unsafe { windows::Win32::Security::RevertToSelf() };
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .with_any_thread(true)
        .build();

    // initialize window controller
    let (tx, mut rx) = mpsc::channel(32);
    let window_controller = WindowController::new(tx.clone());
    let grpc_service = WindowService {
        controller: window_controller.clone(),
    };

    // start grpc server
    tokio::spawn(async move {
        println!("WindowServer listening");
        Server::builder()
            .add_service(WindowServiceServer::new(grpc_service))
            .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::UI))
            .await
            .expect("gRPC server failed");
    });

    let event_loop_proxy = event_loop.create_proxy();
    let task_guard: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::new(Mutex::new(None));

    let proxy_clone = event_loop_proxy.clone();
    let candidate_window = candidate::create_candidate_window(&event_loop)?;
    let mut applied_appearance = appearance::load();
    let candidate_webview_builder = candidate::create_candidate_webview(&applied_appearance)?;
    let candidate_webview = candidate_webview_builder
        .with_devtools(true)
        .with_ipc_handler(move |message| {
            if let Ok(message) = serde_json::from_str::<serde_json::Value>(message.body()) {
                if let Some(type_value) = message.get("type") {
                    if type_value == "ready" {
                        proxy_clone.send_event(UserEvent::Ready).unwrap();
                    } else if type_value == "resize" {
                        let number = |key: &str| message.get(key).and_then(|v| v.as_f64());
                        if let (Some(width), Some(height), Some(seq)) = (
                            number("width"),
                            number("height"),
                            message.get("seq").and_then(|v| v.as_u64()),
                        ) {
                            proxy_clone
                                .send_event(UserEvent::Resize { width, height, seq })
                                .unwrap();
                        }
                    }
                }
            }
        })
        .build(&candidate_window)?;

    let indicator_window = indicator::create_indicator_window(&event_loop)?;
    let indicator_webview =
        indicator::create_indicator_webview(&indicator_window, &applied_appearance)?;

    // handle window actions
    let proxy_clone = event_loop_proxy.clone();
    tokio::spawn(async move {
        while let Some(action) = rx.recv().await {
            match action {
                WindowAction::Show => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::Show))
                        .unwrap();
                }
                WindowAction::Hide => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::Hide))
                        .unwrap();
                }
                WindowAction::SetPosition {
                    top,
                    left,
                    bottom,
                    right,
                } => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::SetPosition {
                            top,
                            left,
                            bottom,
                            right,
                        }))
                        .unwrap();
                }
                WindowAction::SetCandidate { candidates } => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::SetCandidate {
                            candidates,
                        }))
                        .unwrap();
                }
                WindowAction::SetSelection { index } => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::SetSelection {
                            index,
                        }))
                        .unwrap();
                }
                WindowAction::SetInputMode(input_method) => {
                    proxy_clone
                        .send_event(UserEvent::WindowAction(WindowAction::SetInputMode(
                            input_method,
                        )))
                        .unwrap();
                }
            }
        }
    });

    let mut state = CandidateState {
        show_requested: false,
        count: 0,
        candidates: "[]".to_string(),
        selection: -1,
        sent_seq: 0,
        applied_seq: 0,
        caret: None,
        size: candidate_window
            .inner_size()
            .to_logical(candidate_window.scale_factor()),
        max_width: f64::MAX,
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let indicator_hwnd = indicator_window.hwnd();

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            // 拡大率の違うモニターへ移っても、最新の論理サイズを保つ
            Event::WindowEvent {
                window_id,
                event:
                    WindowEvent::ScaleFactorChanged {
                        scale_factor,
                        new_inner_size,
                    },
                ..
            } if window_id == candidate_window.id() => {
                *new_inner_size = state.size.to_physical(scale_factor);
            }
            Event::UserEvent(script) => match script {
                UserEvent::Ready => {
                    // 読み込み前に外観が変わっていることもある
                    let _ = candidate_webview.evaluate_script(&format!(
                        "{};{}",
                        appearance::apply_script(&applied_appearance),
                        state.content_script()
                    ));
                }
                UserEvent::UpdateInputMethod(input_method) => {
                    indicator_webview
                        .evaluate_script(&format!("updateInputMethod(\"{}\")", input_method))
                        .unwrap();
                }
                UserEvent::Resize { width, height, seq } => {
                    state.applied_seq = seq;
                    // 幅の下限は 225（論理 px）、上限はモニターの作業領域
                    state.size = LogicalSize::new(width.min(state.max_width).max(225.0), height);
                    state.place(&candidate_window);
                    state.sync_visibility(&candidate_window);
                }
                UserEvent::WindowAction(action) => {
                    match action {
                        WindowAction::Show => {
                            // 設定アプリでフォントや大きさを変えたら、次に出すときから反映する
                            let latest = appearance::load();
                            if latest != applied_appearance {
                                let script = appearance::apply_script(&latest);
                                // 大きさが変わり得るので、測り直しが届くまで表示を待つ
                                let seq = state.next_seq();
                                let _ = candidate_webview
                                    .evaluate_script(&format!("setSeq({seq});{script}"));
                                let _ = indicator_webview.evaluate_script(&script);
                                applied_appearance = latest;
                            }
                            state.show_requested = true;

                            // if mode indicator is already shown, hide it
                            let mut task_guard = match task_guard.try_lock() {
                                Ok(guard) => guard,
                                Err(_) => {
                                    eprintln!(
                                        "Warning: Failed to lock task_guard, skipping cleanup"
                                    );
                                    return;
                                }
                            };
                            if let Some(task) = task_guard.take() {
                                task.abort();
                                let _ = unsafe {
                                    ShowWindow(
                                        HWND(indicator_hwnd as *mut std::ffi::c_void),
                                        SW_HIDE,
                                    )
                                };
                            }

                            state.sync_visibility(&candidate_window);
                        }
                        WindowAction::Hide => {
                            state.show_requested = false;
                            state.sync_visibility(&candidate_window);
                        }
                        WindowAction::SetPosition {
                            top,
                            left,
                            bottom,
                            right,
                        } => {
                            let caret = RECT {
                                left,
                                top,
                                right,
                                bottom,
                            };
                            state.caret = Some(caret);

                            let scale = scale_factor_at(&candidate_window, &caret);
                            let work = work_area(&caret);
                            state.max_width = f64::from(work.right - work.left) / scale;
                            let _ = candidate_webview
                                .evaluate_script(&format!("setMaxWidth({})", state.max_width));

                            unsafe {
                                let _ = SetWindowPos(
                                    HWND(candidate_window.hwnd() as *mut std::ffi::c_void),
                                    Some(HWND_TOPMOST),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                );

                                let _ = SetWindowPos(
                                    HWND(indicator_hwnd as *mut std::ffi::c_void),
                                    Some(HWND_TOPMOST),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                            }
                            state.place(&candidate_window);
                            // 入力位置の中央に合わせる（窓の幅の半分だけ左へ）
                            let half = indicator::INDICATOR_SIZE / 2.0
                                * scale_factor_at(&indicator_window, &caret);
                            indicator_window.set_outer_position(PhysicalPosition::new(
                                f64::from(left) - half,
                                f64::from(bottom),
                            ));
                        }
                        WindowAction::SetCandidate { candidates } => {
                            state.count = candidates.len();
                            state.candidates = serde_json::to_string(&candidates)
                                .context("Failed to serialize candidates")
                                .unwrap();
                            state.selection = -1;

                            let seq = state.next_seq();
                            candidate_webview
                                .evaluate_script(&format!(
                                    "updateCandidates({},{seq})",
                                    state.candidates
                                ))
                                .unwrap();
                            state.sync_visibility(&candidate_window);
                        }
                        WindowAction::SetSelection { index } => {
                            state.selection = index;
                            let seq = state.next_seq();
                            candidate_webview
                                .evaluate_script(&format!("updateSelection({index},{seq})"))
                                .unwrap();
                        }
                        WindowAction::SetInputMode(input_method) => {
                            event_loop_proxy
                                .send_event(UserEvent::UpdateInputMethod(input_method))
                                .unwrap();

                            let task_guard = task_guard.try_lock();

                            if let Ok(mut task_guard) = task_guard {
                                if let Some(task) = task_guard.take() {
                                    task.abort();
                                }

                                *task_guard = Some(tokio::spawn(async move {
                                    let _ = unsafe {
                                        ShowWindow(
                                            HWND(indicator_hwnd as *mut std::ffi::c_void),
                                            SW_SHOWNOACTIVATE,
                                        )
                                    };
                                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                                    let _ = unsafe {
                                        ShowWindow(
                                            HWND(indicator_hwnd as *mut std::ffi::c_void),
                                            SW_HIDE,
                                        )
                                    };
                                }));
                            }
                        }
                    }
                }
            },
            _ => (),
        }
    });
}
