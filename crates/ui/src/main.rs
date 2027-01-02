#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Context as _;
use ipc::{Choice, WindowAction, WindowController, WindowService};
use shared::pipe::TonicNamedPipeServer;
use shared::proto::window_service_server::WindowServiceServer;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::platform::windows::{EventLoopBuilderExtWindows, WindowExtWindows};
use tao::window::Window;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
};
use tokio::sync::mpsc;
use tonic::transport::Server;
use uiaccess::prepare_uiaccess_token;
use utils::{get_candidate_window_position, indicator_position, opens_above, work_area};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, RegisterWindowMessageW, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE},
};
use windows::UI::ViewManagement::UISettings;
use wry::WebView;

pub mod appearance;
pub mod candidate;
mod forget;
mod glass;
mod glossary;
pub mod indicator;
pub mod ipc;
mod recovery;
pub mod uiaccess;
pub mod utils;

#[derive(Debug)]
pub enum UserEvent {
    Resize {
        width: f64,
        height: f64,
        extra: LogicalSize<f64>,
        panels: Vec<glass::Panel>,
        seq: u64,
    },
    Ready,
    IndicatorReady,
    IndicatorPanels(Vec<glass::Panel>),
    HideIndicator(u64),
    PipeClosed,
    WindowAction(WindowAction),
    Forget {
        index: i32,
        text: String,
    },
    ForgetUnanswered {
        number: u32,
        index: i32,
        text: String,
    },
    ForgetFinished {
        index: i32,
        text: String,
        response: shared::proto::ForgetCandidateResponse,
    },
    WebViewFailed(recovery::Page),
    GlassFailed,
    Choose {
        choice: u64,
        index: i32,
    },
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum PageMessage {
    Ready,
    Forget {
        index: i64,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    Resize {
        width: f64,
        height: f64,
        extra_width: f64,
        extra_height: f64,
        panels: Vec<glass::Panel>,
        seq: u64,
    },
    Choose {
        choice: u64,
        index: i32,
    },
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum IndicatorMessage {
    Ready,
    Panels { panels: Vec<glass::Panel> },
}

const FORGET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

const ABOVE_RESERVED_HEIGHT: f64 = 300.0;

#[derive(Default)]
struct ChoiceState {
    current: Option<(u64, Choice)>,
    last_id: u64,
}

impl ChoiceState {
    fn set(&mut self, choice: Option<Choice>) -> Option<String> {
        if self.current.map(|(_, current)| current) == choice {
            return None;
        }
        self.current = choice.map(|choice| {
            self.last_id += 1;
            (self.last_id, choice)
        });
        Some(self.script())
    }

    fn script(&self) -> String {
        match self.current {
            Some((id, _)) => format!("setChoice({id})"),
            None => "setChoice(null)".to_string(),
        }
    }

    fn target(&self, id: u64) -> Option<Choice> {
        self.current
            .filter(|(current, _)| *current == id)
            .map(|(_, choice)| choice)
    }
}

fn post_choice(message: u32, choice: Choice, index: i32) -> bool {
    if message == 0 {
        return false;
    }
    let window = HWND(choice.window as i32 as isize as *mut std::ffi::c_void);
    let result = unsafe {
        PostMessageW(
            Some(window),
            message,
            WPARAM(choice.generation as usize),
            LPARAM(index as isize),
        )
    };
    if let Err(error) = result {
        shared::log_error!(
            "Failed to post the chosen candidate: {:#010x}",
            error.code().0
        );
        return false;
    }
    true
}

#[derive(Default)]
struct IndicatorGeneration(u64);

impl IndicatorGeneration {
    fn advance(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    fn is_current(&self, generation: u64) -> bool {
        self.0 == generation
    }
}

#[derive(Default)]
struct CandidateState {
    show_requested: bool,
    count: usize,
    candidates: String,
    learned: String,
    glosses: String,
    readings: Vec<String>,
    show_gloss: bool,
    notes: String,
    selection: i32,
    expanded: bool,
    sent_seq: u64,
    applied_seq: u64,
    caret: Option<RECT>,
    above: bool,
    side: Option<bool>,
    choice: ChoiceState,
    forget: Option<Choice>,
    forgets: u32,
    awaiting: Option<u32>,
    detail: String,
    size: LogicalSize<f64>,
    extra: LogicalSize<f64>,
    max_width: f64,
    text_scale: f64,
    panels: Vec<glass::Panel>,
}

impl CandidateState {
    fn next_seq(&mut self) -> u64 {
        self.sent_seq += 1;
        self.sent_seq
    }

    fn lists(&self, index: i32, text: &str) -> bool {
        let candidates: Vec<String> = serde_json::from_str(&self.candidates).unwrap_or_default();
        usize::try_from(index)
            .ok()
            .and_then(|index| candidates.get(index))
            .is_some_and(|shown| shown == text)
    }

    fn content_script(&self) -> String {
        let seq = self.sent_seq;
        let mut script = format!(
            "updateCandidates({},{},{},{},{seq});updateSelection({},{},{seq});",
            self.candidates, self.learned, self.glosses, self.notes, self.selection, self.expanded
        );
        if self.max_width < f64::MAX {
            script.push_str(&format!("setMaxWidth({});", self.max_width));
        }
        script.push_str(&self.choice.script());
        script.push_str(&format!(";setDetail({},{seq})", self.detail));
        script
    }

    fn sync_visibility(&self, window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        if !self.show_requested || self.count == 0 {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        } else if self.applied_seq >= self.sent_seq {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    fn settled(&self) -> bool {
        self.show_requested && self.count > 0 && self.applied_seq >= self.sent_seq
    }

    fn side(&mut self, work: &RECT, caret: &RECT, scale: f64) -> Option<bool> {
        if !self.above || self.side.is_some() {
            return self.side;
        }
        let reserved = self.size.height.max(ABOVE_RESERVED_HEIGHT);
        let height = (reserved * self.text_scale * scale).round() as i32;
        let side = Some(opens_above(work, caret, height));
        if self.settled() {
            self.side = side;
        }
        side
    }

    fn page_scale(&self, window: &Window) -> f64 {
        let monitor = self.caret.map_or_else(
            || window.scale_factor(),
            |caret| scale_factor_at(window, &caret),
        );
        monitor * self.text_scale
    }

    fn place(&mut self, window: &Window) {
        let window_size = window_size(self.size, self.text_scale);
        if let Some(caret) = self.caret {
            let caret = &caret;
            let scale = scale_factor_at(window, caret);
            let size = window_size.to_physical::<i32>(scale);
            let side = self.side(&work_area(caret), caret, scale);
            let reserved = LogicalSize::new(
                (self.size.width + self.extra.width).min(self.max_width),
                self.size.height + self.extra.height,
            );
            let reserved = self::window_size(reserved, self.text_scale).to_physical::<i32>(scale);
            let (x, y) = get_candidate_window_position(caret, size, reserved, side);
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
        window.set_inner_size(window_size);
    }
}

fn window_size(content: LogicalSize<f64>, text_scale: f64) -> LogicalSize<f64> {
    LogicalSize::new(content.width * text_scale, content.height * text_scale)
}

fn css_width(physical: f64, monitor_scale: f64, text_scale: f64) -> f64 {
    physical / (monitor_scale * text_scale)
}

fn evaluate(webview: &Option<WebView>, script: &str) -> wry::Result<()> {
    match webview {
        Some(webview) => webview.evaluate_script(script),
        None => Ok(()),
    }
}

fn build_candidate_webview(
    window: &Window,
    appearance: &shared::AppearanceConfig,
    proxy: &EventLoopProxy<UserEvent>,
) -> anyhow::Result<WebView> {
    let page_proxy = proxy.clone();
    let webview = candidate::create_candidate_webview(appearance)?
        .with_ipc_handler(move |message| {
            let Ok(message) = serde_json::from_str::<PageMessage>(message.body()) else {
                return;
            };
            match message {
                PageMessage::Ready => page_proxy.send_event(UserEvent::Ready).unwrap(),
                PageMessage::Forget { index, text } => {
                    let index = i32::try_from(index).unwrap_or(-1);
                    let _ = page_proxy.send_event(UserEvent::Forget { index, text });
                }
                PageMessage::Resize {
                    width,
                    height,
                    extra_width,
                    extra_height,
                    panels,
                    seq,
                } => page_proxy
                    .send_event(UserEvent::Resize {
                        width,
                        height,
                        extra: LogicalSize::new(extra_width, extra_height),
                        panels,
                        seq,
                    })
                    .unwrap(),
                PageMessage::Choose { choice, index } => page_proxy
                    .send_event(UserEvent::Choose { choice, index })
                    .unwrap(),
            }
        })
        .with_focused(false)
        .build(window)?;
    recovery::watch(&webview, recovery::Page::Candidate, proxy.clone());
    Ok(webview)
}

fn build_indicator_webview(
    window: &Window,
    appearance: &shared::AppearanceConfig,
    proxy: &EventLoopProxy<UserEvent>,
) -> anyhow::Result<WebView> {
    let page_proxy = proxy.clone();
    let webview = indicator::create_indicator_webview(appearance)?
        .with_ipc_handler(move |message| {
            let event = match serde_json::from_str::<IndicatorMessage>(message.body()) {
                Ok(IndicatorMessage::Ready) => UserEvent::IndicatorReady,
                Ok(IndicatorMessage::Panels { panels }) => UserEvent::IndicatorPanels(panels),
                Err(_) => return,
            };
            let _ = page_proxy.send_event(event);
        })
        .with_focused(false)
        .build(window)
        .context("Failed to create webview")?;
    recovery::watch(&webview, recovery::Page::Indicator, proxy.clone());
    Ok(webview)
}

fn scale_factor_at(window: &Window, caret: &RECT) -> f64 {
    let work = work_area(caret);
    window
        .monitor_from_point(f64::from(work.left), f64::from(work.top))
        .map(|monitor| monitor.scale_factor())
        .unwrap_or_else(|| window.scale_factor())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    shared::log::start("ui");
    let result = run().await;
    if let Err(error) = &result {
        shared::log::write("ERROR", &format_args!("{error:#}"));
    }
    result
}

async fn run() -> anyhow::Result<()> {
    shared::priority::raise_for_input();
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("WEBVIEW2_")
        {
            std::env::remove_var(name);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let folder = std::path::Path::new(&local)
            .join("KuzuKey")
            .join("WebView2");
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", folder);
    }

    if let Err(error) = prepare_uiaccess_token() {
        shared::log_error!("UIAccess unavailable: {error:#}");
        let _ = unsafe { windows::Win32::Security::RevertToSelf() };
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .with_any_thread(true)
        .build();

    let (tx, mut rx) = mpsc::channel(32);
    let window_controller = WindowController::new(tx.clone());
    let grpc_service = WindowService {
        controller: window_controller.clone(),
    };

    let event_loop_proxy = event_loop.create_proxy();

    let pipe_proxy = event_loop_proxy.clone();
    tokio::spawn(async move {
        println!("WindowServer listening");
        let result = Server::builder()
            .add_service(WindowServiceServer::new(grpc_service))
            .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::UI))
            .await;
        match result {
            Ok(()) => shared::log_error!("The pipe server stopped"),
            Err(error) => shared::log_error!("The pipe server failed: {error}"),
        }
        let _ = pipe_proxy.send_event(UserEvent::PipeClosed);
    });

    let mut indicator_generation = IndicatorGeneration::default();

    let candidate_window = candidate::create_candidate_window(&event_loop)?;
    let indicator_window = indicator::create_indicator_window(&event_loop)?;
    let ui_settings = UISettings::new().ok();
    let candidate_hwnd = HWND(candidate_window.hwnd() as *mut std::ffi::c_void);
    let mut surfaces = glass::Surfaces::new(event_loop_proxy.clone());
    let mut applied_appearance = surfaces.usable(
        appearance::load().unwrap_or_default(),
        ui_settings.as_ref(),
        candidate_hwnd,
        HWND(indicator_window.hwnd() as *mut std::ffi::c_void),
    );
    let mut candidate_webview = Some(build_candidate_webview(
        &candidate_window,
        &applied_appearance,
        &event_loop_proxy,
    )?);

    let mut indicator_webview = Some(build_indicator_webview(
        &indicator_window,
        &applied_appearance,
        &event_loop_proxy,
    )?);
    let mut candidate_restarts = recovery::Restarts::default();
    let mut indicator_restarts = recovery::Restarts::default();

    let proxy_clone = event_loop_proxy.clone();
    tokio::spawn(async move {
        while let Some(action) = rx.recv().await {
            proxy_clone
                .send_event(UserEvent::WindowAction(action))
                .unwrap();
        }
    });

    let mut state = CandidateState {
        show_requested: false,
        count: 0,
        candidates: "[]".to_string(),
        learned: "[]".to_string(),
        glosses: "[]".to_string(),
        readings: Vec::new(),
        show_gloss: false,
        notes: "[]".to_string(),
        selection: -1,
        expanded: false,
        sent_seq: 0,
        applied_seq: 0,
        caret: None,
        above: false,
        side: None,
        choice: ChoiceState::default(),
        forget: None,
        forgets: 0,
        awaiting: None,
        detail: "null".to_string(),
        size: candidate_window
            .inner_size()
            .to_logical(candidate_window.scale_factor()),
        extra: LogicalSize::new(0.0, 0.0),
        max_width: f64::MAX,
        text_scale: 1.0,
        panels: Vec::new(),
    };
    let mut indicator_panels: Vec<glass::Panel> = Vec::new();

    let mut input_mode: Option<String> = None;
    let mut glossary = glossary::Glossary::new();
    let choose_message = unsafe { RegisterWindowMessageW(w!("KuzuKeyChooseCandidate")) };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let indicator_hwnd = HWND(indicator_window.hwnd() as *mut std::ffi::c_void);

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            Event::WindowEvent {
                window_id,
                event:
                    WindowEvent::ScaleFactorChanged {
                        scale_factor,
                        new_inner_size,
                    },
                ..
            } if window_id == candidate_window.id() => {
                *new_inner_size =
                    window_size(state.size, state.text_scale).to_physical(scale_factor);
                surfaces.show_candidate(&state.panels, scale_factor * state.text_scale);
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::ScaleFactorChanged { scale_factor, .. },
                ..
            } if window_id == indicator_window.id() => {
                surfaces.show_indicator(&indicator_panels, scale_factor * state.text_scale);
            }
            Event::UserEvent(script) => match script {
                UserEvent::IndicatorReady => {
                    let mut script = appearance::apply_script(&applied_appearance);
                    if let Some(text) = &input_mode {
                        script.push_str(&format!(";updateInputMethod({text})"));
                    }
                    let _ = evaluate(&indicator_webview, &script);
                }
                UserEvent::IndicatorPanels(panels) => {
                    indicator_panels = panels;
                    surfaces.show_indicator(
                        &indicator_panels,
                        indicator_window.scale_factor() * state.text_scale,
                    );
                }
                UserEvent::Ready => {
                    let _ = evaluate(
                        &candidate_webview,
                        &format!(
                            "{};{}",
                            appearance::apply_script(&applied_appearance),
                            state.content_script()
                        ),
                    );
                }
                UserEvent::Forget { index, text } => {
                    if !state.lists(index, &text) {
                        return;
                    }
                    if state
                        .forget
                        .is_some_and(|target| post_choice(choose_message, target, index))
                    {
                        state.forgets = state.forgets.wrapping_add(1);
                        let number = state.forgets;
                        state.awaiting = Some(number);
                        let proxy = event_loop_proxy.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(FORGET_TIMEOUT).await;
                            let _ = proxy.send_event(UserEvent::ForgetUnanswered {
                                number,
                                index,
                                text,
                            });
                        });
                        return;
                    }
                    let proxy = event_loop_proxy.clone();
                    tokio::spawn(async move {
                        let response = forget::forget(index, text.clone()).await;
                        let _ = proxy.send_event(UserEvent::ForgetFinished {
                            index,
                            text,
                            response,
                        });
                    });
                }
                UserEvent::ForgetUnanswered {
                    number,
                    index,
                    text,
                } => {
                    if state.awaiting == Some(number) {
                        let _ = event_loop_proxy.send_event(UserEvent::ForgetFinished {
                            index,
                            text,
                            response: shared::proto::ForgetCandidateResponse {
                                failed: true,
                                ..Default::default()
                            },
                        });
                    }
                }
                UserEvent::ForgetFinished {
                    index,
                    text,
                    response,
                } => {
                    let text = serde_json::Value::from(text);
                    let _ = evaluate(
                        &candidate_webview,
                        &format!(
                            "finishForget({index},{text},{},{},{})",
                            serde_json::Value::from(response.note()),
                            response.failed,
                            serde_json::Value::from(response.learned)
                        ),
                    );
                }
                UserEvent::Choose { choice, index } => {
                    if let Some(target) = state.choice.target(choice) {
                        post_choice(choose_message, target, index);
                    }
                }
                UserEvent::GlassFailed => {
                    applied_appearance.liquid_glass = false;
                    let script = appearance::apply_script(&applied_appearance);
                    let seq = state.next_seq();
                    let _ = evaluate(&candidate_webview, &format!("setSeq({seq});{script}"));
                    let _ = evaluate(&indicator_webview, &script);
                }
                UserEvent::WebViewFailed(page) => match page {
                    recovery::Page::Candidate => {
                        state.panels.clear();
                        surfaces.show_candidate(&[], 1.0);
                        recovery::rebuild(
                            &mut candidate_webview,
                            &mut candidate_restarts,
                            page,
                            || {
                                build_candidate_webview(
                                    &candidate_window,
                                    &applied_appearance,
                                    &event_loop_proxy,
                                )
                            },
                        );
                    }
                    recovery::Page::Indicator => {
                        indicator_panels.clear();
                        surfaces.show_indicator(&[], 1.0);
                        recovery::rebuild(
                            &mut indicator_webview,
                            &mut indicator_restarts,
                            page,
                            || {
                                build_indicator_webview(
                                    &indicator_window,
                                    &applied_appearance,
                                    &event_loop_proxy,
                                )
                            },
                        );
                    }
                },
                UserEvent::HideIndicator(generation) => {
                    if indicator_generation.is_current(generation) {
                        let _ = unsafe { ShowWindow(indicator_hwnd, SW_HIDE) };
                    }
                }
                UserEvent::PipeClosed => *control_flow = ControlFlow::ExitWithCode(1),
                UserEvent::Resize {
                    width,
                    height,
                    extra,
                    panels,
                    seq,
                } => {
                    state.applied_seq = seq;
                    state.panels = panels;
                    let size = LogicalSize::new(width.min(state.max_width).max(225.0), height);
                    if size != state.size
                        || extra != state.extra
                        || (state.above && state.side.is_none())
                    {
                        state.size = size;
                        state.extra = extra;
                        state.place(&candidate_window);
                    }
                    surfaces.show_candidate(&state.panels, state.page_scale(&candidate_window));
                    state.sync_visibility(&candidate_window);
                }
                UserEvent::WindowAction(action) => match action {
                    WindowAction::Show => {
                        recovery::revive(
                            &mut candidate_webview,
                            &mut candidate_restarts,
                            recovery::Page::Candidate,
                            || {
                                build_candidate_webview(
                                    &candidate_window,
                                    &applied_appearance,
                                    &event_loop_proxy,
                                )
                            },
                        );
                        let latest = appearance::load()
                            .map(|latest| {
                                surfaces.usable(
                                    latest,
                                    ui_settings.as_ref(),
                                    candidate_hwnd,
                                    indicator_hwnd,
                                )
                            })
                            .filter(|latest| *latest != applied_appearance);
                        if let Some(latest) = latest {
                            let script = appearance::apply_script(&latest);
                            let seq = state.next_seq();
                            let _ =
                                evaluate(&candidate_webview, &format!("setSeq({seq});{script}"));
                            let _ = evaluate(&indicator_webview, &script);
                            applied_appearance = latest;
                        }
                        state.show_requested = true;

                        indicator_generation.advance();
                        let _ = unsafe { ShowWindow(indicator_hwnd, SW_HIDE) };

                        state.sync_visibility(&candidate_window);
                    }
                    WindowAction::Hide => {
                        state.show_requested = false;
                        state.side = None;
                        if let Some(script) = state.choice.set(None) {
                            let _ = evaluate(&candidate_webview, &script);
                        }
                        if state.detail != "null" {
                            state.detail = "null".to_string();
                            let seq = state.next_seq();
                            let script = format!("setDetail(null,{seq})");
                            if let Err(error) = evaluate(&candidate_webview, &script) {
                                shared::log_error!("Failed to clear the detail: {error}");
                            }
                        }
                        state.sync_visibility(&candidate_window);
                    }
                    WindowAction::SetPosition {
                        top,
                        left,
                        bottom,
                        right,
                        above,
                    } => {
                        state.above = above;
                        if !above || !state.show_requested {
                            state.side = None;
                        }
                        let caret = RECT {
                            left,
                            top,
                            right,
                            bottom,
                        };
                        state.caret = Some(caret);

                        let scale = scale_factor_at(&candidate_window, &caret);
                        let work = work_area(&caret);
                        state.text_scale = ui_settings
                            .as_ref()
                            .and_then(|settings| settings.TextScaleFactor().ok())
                            .unwrap_or(1.0);
                        let max_width =
                            css_width(f64::from(work.right - work.left), scale, state.text_scale);
                        if max_width != state.max_width {
                            state.max_width = max_width;
                            let _ =
                                evaluate(&candidate_webview, &format!("setMaxWidth({max_width})"));
                        }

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
                                indicator_hwnd,
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                        state.place(&candidate_window);
                        surfaces.show_candidate(&state.panels, state.page_scale(&candidate_window));
                        surfaces.show_indicator(
                            &indicator_panels,
                            scale_factor_at(&indicator_window, &caret) * state.text_scale,
                        );
                        let size =
                            indicator::INDICATOR_SIZE * scale_factor_at(&indicator_window, &caret);
                        let (x, y) = indicator_position(&caret, size.round() as i32);
                        indicator_window.set_outer_position(PhysicalPosition::new(x, y));
                    }
                    WindowAction::SetCandidate {
                        candidates,
                        learned,
                        readings,
                        notes,
                        choice,
                        detail,
                        forget,
                    } => {
                        state.forget = forget;
                        if let Some(script) = state.choice.set(choice) {
                            if let Err(error) = evaluate(&candidate_webview, &script) {
                                shared::log_error!("Failed to update the candidates: {error}");
                            }
                        }
                        let choosable = state.choice.current.is_some();
                        let detail = serde_json::to_string(&detail)
                            .context("Failed to serialize the detail")
                            .unwrap();
                        if detail != state.detail {
                            state.detail = detail;
                            let seq = state.next_seq();
                            let script = format!("setDetail({},{seq})", state.detail);
                            if let Err(error) = evaluate(&candidate_webview, &script) {
                                shared::log_error!("Failed to update the detail: {error}");
                            }
                        }
                        let serialized = serde_json::to_string(&candidates)
                            .context("Failed to serialize candidates")
                            .unwrap();
                        let learned = serde_json::to_string(&learned)
                            .context("Failed to serialize candidates")
                            .unwrap();
                        let notes = if notes.iter().all(String::is_empty) {
                            Vec::new()
                        } else {
                            notes
                        };
                        let notes = serde_json::to_string(&notes)
                            .context("Failed to serialize notes")
                            .unwrap();
                        let same_list = state.awaiting.take().is_none()
                            && serialized == state.candidates
                            && learned == state.learned
                            && notes == state.notes;
                        let show_gloss = applied_appearance.show_gloss && !choosable;
                        if same_list && readings == state.readings && show_gloss == state.show_gloss
                        {
                            state.sync_visibility(&candidate_window);
                            return;
                        }
                        let glosses = if show_gloss {
                            glossary.lookup_all(&candidates, &readings)
                        } else {
                            Vec::new()
                        };
                        let glosses = serde_json::to_string(&glosses)
                            .context("Failed to serialize glosses")
                            .unwrap();
                        state.readings = readings;
                        state.show_gloss = show_gloss;
                        if same_list && glosses == state.glosses {
                            state.sync_visibility(&candidate_window);
                            return;
                        }
                        state.count = candidates.len();
                        state.candidates = serialized;
                        state.learned = learned;
                        state.glosses = glosses;
                        state.notes = notes;
                        state.selection = -1;

                        let seq = state.next_seq();
                        if let Err(error) = evaluate(
                            &candidate_webview,
                            &format!(
                                "updateCandidates({},{},{},{},{seq})",
                                state.candidates, state.learned, state.glosses, state.notes
                            ),
                        ) {
                            shared::log_error!("Failed to update the candidates: {error}");
                        }
                        state.sync_visibility(&candidate_window);
                    }
                    WindowAction::SetSelection { index, expanded } => {
                        state.selection = index;
                        state.expanded = expanded;
                        let seq = state.next_seq();
                        if let Err(error) = evaluate(
                            &candidate_webview,
                            &format!("updateSelection({index},{expanded},{seq})"),
                        ) {
                            shared::log_error!("Failed to update the selection: {error}");
                        }
                    }
                    WindowAction::SetInputMode(input_method) => {
                        recovery::revive(
                            &mut indicator_webview,
                            &mut indicator_restarts,
                            recovery::Page::Indicator,
                            || {
                                build_indicator_webview(
                                    &indicator_window,
                                    &applied_appearance,
                                    &event_loop_proxy,
                                )
                            },
                        );
                        let generation = indicator_generation.advance();
                        let text = serde_json::to_string(&input_method)
                            .context("Failed to serialize input method")
                            .unwrap();
                        if let Err(error) =
                            evaluate(&indicator_webview, &format!("updateInputMethod({text})"))
                        {
                            shared::log_error!(
                                "Failed to update the input mode indicator: {error}"
                            );
                        }
                        input_mode = Some(text);
                        let _ = unsafe { ShowWindow(indicator_hwnd, SW_SHOWNOACTIVATE) };

                        let proxy = event_loop_proxy.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                            let _ = proxy.send_event(UserEvent::HideIndicator(generation));
                        });
                    }
                },
            },
            _ => (),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_side_of_a_list_is_kept_only_after_its_size_is_known() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1000,
        };
        let caret = RECT {
            left: 100,
            top: 320,
            right: 200,
            bottom: 340,
        };
        let mut state = CandidateState {
            above: true,
            text_scale: 1.0,
            sent_seq: 1,
            ..CandidateState::default()
        };
        assert_eq!(state.side(&work, &caret, 1.0), Some(true));
        state.show_requested = true;
        state.count = 5;
        state.applied_seq = 1;
        state.size.height = 336.0;
        assert_eq!(state.side(&work, &caret, 1.0), Some(false));
        state.sent_seq = 2;
        state.size.height = 200.0;
        assert_eq!(state.side(&work, &caret, 1.0), Some(false));
    }

    #[test]
    fn only_the_latest_input_mode_indicator_is_hidden_by_its_timer() {
        let mut indicator = IndicatorGeneration::default();
        let first = indicator.advance();
        assert!(indicator.is_current(first));
        let second = indicator.advance();
        assert!(!indicator.is_current(first));
        assert!(indicator.is_current(second));
        indicator.advance();
        assert!(!indicator.is_current(second));
    }

    #[test]
    fn text_scale_applies_to_the_window_and_the_width_limit() {
        for (text_scale, width, height, limit) in [
            (1.0, 300.0, 200.0, 1280.0),
            (1.5, 450.0, 300.0, 1280.0 / 1.5),
            (2.25, 675.0, 450.0, 1280.0 / 2.25),
        ] {
            assert_eq!(
                window_size(LogicalSize::new(300.0, 200.0), text_scale),
                LogicalSize::new(width, height)
            );
            assert_eq!(css_width(1920.0, 1.5, text_scale), limit);
        }
    }
}
