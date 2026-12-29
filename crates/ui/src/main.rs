// 配信版は窓を持たない exe にする（配信版の launcher はコンソールを持たないので、コンソールの exe だと
// 新しいコンソールの窓ができる。既定の端末が Windows Terminal だと、隠して起動しても窓が出ることがある）。
// 開発ビルドは、launcher もコンソールのままで、そのコンソールに記録を出す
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
mod glossary;
pub mod indicator;
pub mod ipc;
mod recovery;
pub mod uiaccess;
pub mod utils;

#[derive(Debug)]
pub enum UserEvent {
    /// 候補ページが測った内容の大きさ（CSS px）と、そのとき描いていた内容の番号。
    Resize {
        width: f64,
        height: f64,
        /// 語釈の面を出したときに増える分。位置を決めるときだけ見込む。
        extra: LogicalSize<f64>,
        seq: u64,
    },
    /// 候補ページの読み込みが終わった。
    Ready,
    /// 入力モード表示のページの読み込みが終わった。
    IndicatorReady,
    /// 入力モード表示を出してから時間がたった。値は出したときの世代。
    HideIndicator(u64),
    /// パイプの待ち受けが終わった。
    PipeClosed,
    WindowAction(WindowAction),
    /// ×を押した。
    Forget {
        index: i32,
        text: String,
    },
    /// ×を知らせてから `FORGET_TIMEOUT` が過ぎた。
    ForgetUnanswered {
        number: u32,
        index: i32,
        text: String,
    },
    /// ×を押した候補の記憶を消し終えた（消せなかったときも）。
    ForgetFinished {
        index: i32,
        text: String,
        response: shared::proto::ForgetCandidateResponse,
    },
    /// WebView2 のプロセスが落ちた。
    WebViewFailed(recovery::Page),
    /// 候補の行をクリックした。`choice` はページに渡した番号。
    Choose {
        choice: u64,
        index: i32,
    },
}

/// 候補ページ（JS）が `window.ipc.postMessage` で送るメッセージ。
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
        seq: u64,
    },
    Choose {
        choice: u64,
        index: i32,
    },
}

/// ×を知らせてから、一覧の送り直しを待つ時間。client が server を待つ 3 秒より長くする。
const FORGET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

/// 上に出す側を決めるときに見込む、一覧の高さ（CSS px。案の箱の高さの上限）。箱が出て伸びても、
/// 決めた側を変えないため。
const ABOVE_RESERVED_HEIGHT: f64 = 300.0;

/// クリックで選べる一覧の状態。
#[derive(Default)]
struct ChoiceState {
    /// 今の一覧の番号と、知らせる先。
    current: Option<(u64, Choice)>,
    /// 最後に振った番号。
    last_id: u64,
}

impl ChoiceState {
    /// 知らせる先が変わったら番号を振り直して、ページへ送るスクリプトを返す。client の世代は別の
    /// アプリと重なり得るので、ページとのやり取りにはこの番号を使う。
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

    /// ページが送った番号が今の一覧なら、知らせる先を返す。
    fn target(&self, id: u64) -> Option<Choice> {
        self.current
            .filter(|(current, _)| *current == id)
            .map(|(_, choice)| choice)
    }
}

/// 候補をクリックしたことを、client の窓へ知らせる。`message` が 0（登録の失敗）なら何もしない。
/// 返すのは、知らせたか。
fn post_choice(message: u32, choice: Choice, index: i32) -> bool {
    if message == 0 {
        return false;
    }
    // 窓ハンドルは下位 32bit だけが有効で、符号を拡張して戻せる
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

/// 入力モード表示を出したり隠したりした世代。隠す予約は、そのあと世代が進んでいれば無効。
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

/// 候補ウィンドウの状態。
#[derive(Default)]
struct CandidateState {
    /// client から Show が来て、まだ Hide が来ていない。
    show_requested: bool,
    /// 候補の件数。
    count: usize,
    /// 最新の候補（JSON）。ページの読み込み後に送り直す。
    candidates: String,
    /// 各候補が学習で覚えた語を含むか（JSON）。
    learned: String,
    /// 各候補の語釈（JSON。載っている候補が無ければ空の配列）。
    glosses: String,
    /// 語釈を最後に引いたときの読み。
    readings: Vec<String>,
    /// 語釈を最後に引いたときの、語釈を出す設定。
    show_gloss: bool,
    /// 各候補に添える、校正支援の説明（JSON。どの候補にも無ければ空の配列）。
    notes: String,
    /// 最新の選択位置。負の値は、選択モードではない。
    selection: i32,
    /// 候補一覧を横に広げている。
    expanded: bool,
    /// 最後にページへ送った内容の番号。
    sent_seq: u64,
    /// 窓の大きさに反映した内容の番号。
    applied_seq: u64,
    /// 最後の入力位置（物理 px）。
    caret: Option<RECT>,
    /// 一覧を入力位置の上に出す（言い換え）。
    above: bool,
    /// 上に出す一覧で決めた側（上なら true）。窓を隠すまで保つ。
    side: Option<bool>,
    /// クリックで選べる一覧の状態。
    choice: ChoiceState,
    /// ×を押したことを知らせる先。無ければ、server に直接頼む。
    forget: Option<Choice>,
    /// ×を知らせた回数。
    forgets: u32,
    /// ×を知らせて、一覧の送り直しを待っている間は、その番号。同じ一覧が届いても描き直す（ページは押した×を消している）。
    awaiting: Option<u32>,
    /// 一覧の右に出す箱（JSON。無ければ null）。
    detail: String,
    /// 内容の大きさ（CSS px）。
    size: LogicalSize<f64>,
    /// 位置を決めるときに、大きさに足して見込む分。
    extra: LogicalSize<f64>,
    /// 入力位置のモニターの作業領域の幅（CSS px）。
    max_width: f64,
    /// Windows の「テキストのサイズ」の倍率。WebView2 はモニターの拡大率にこれを掛けて描く。
    text_scale: f64,
}

impl CandidateState {
    fn next_seq(&mut self) -> u64 {
        self.sent_seq += 1;
        self.sent_seq
    }

    /// 最新の一覧の `index` 番目が `text` か。
    fn lists(&self, index: i32, text: &str) -> bool {
        let candidates: Vec<String> = serde_json::from_str(&self.candidates).unwrap_or_default();
        usize::try_from(index)
            .ok()
            .and_then(|index| candidates.get(index))
            .is_some_and(|shown| shown == text)
    }

    /// 最新の内容をページへ送り直すスクリプト。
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

    /// 出すのは、大きさを最新の内容に合わせてから（古い大きさのまま一瞬出ないようにする）。
    fn sync_visibility(&self, window: &Window) {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        if !self.show_requested || self.count == 0 {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        } else if self.applied_seq >= self.sent_seq {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    /// 窓の大きさが、出している最新の内容に合っている。
    fn settled(&self) -> bool {
        self.show_requested && self.count > 0 && self.applied_seq >= self.sent_seq
    }

    /// 上に出す一覧の側（上なら true）。覚えて動かさなくするのは、大きさが内容に合ってから
    /// （前の内容や空の一覧の高さで決めると、入らない側に出したままになる）。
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

    /// 入力位置と大きさから、位置と大きさを適用する。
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
        // 別の拡大率のモニターへ移したあとで適用するため、位置の後に大きさを設定する
        window.set_inner_size(window_size);
    }
}

/// 内容の大きさ（CSS px）を、窓の大きさ（論理 px）にする。
fn window_size(content: LogicalSize<f64>, text_scale: f64) -> LogicalSize<f64> {
    LogicalSize::new(content.width * text_scale, content.height * text_scale)
}

/// 物理 px の幅を、ページの CSS px にする。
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
            // 形の合わないメッセージは無視する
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
                    seq,
                } => page_proxy
                    .send_event(UserEvent::Resize {
                        width,
                        height,
                        extra: LogicalSize::new(extra_width, extra_height),
                        seq,
                    })
                    .unwrap(),
                PageMessage::Choose { choice, index } => page_proxy
                    .send_event(UserEvent::Choose { choice, index })
                    .unwrap(),
            }
        })
        // 入力中にも作り直すので、入力先のアプリからフォーカスを取らない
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
        .with_ipc_handler(move |_| {
            // このページが送るのは読み込みの完了だけ
            page_proxy.send_event(UserEvent::IndicatorReady).unwrap()
        })
        .with_focused(false)
        .build(window)
        .context("Failed to create webview")?;
    recovery::watch(&webview, recovery::Page::Indicator, proxy.clone());
    Ok(webview)
}

/// `caret` のあるモニターの拡大率。位置を決めるモニター（`work_area`）と必ず同じにする
/// （モニターの境目では、`caret` の角の点が別のモニターに入ることがある）。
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
        shared::log_error!("UIAccess unavailable: {error:#}");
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

    let event_loop_proxy = event_loop.create_proxy();

    // start grpc server
    let pipe_proxy = event_loop_proxy.clone();
    tokio::spawn(async move {
        println!("WindowServer listening");
        let result = Server::builder()
            .add_service(WindowServiceServer::new(grpc_service))
            .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::UI))
            .await;
        // 待ち受けの無い ui は何も出せないので、窓だけを残さず終わる
        match result {
            Ok(()) => shared::log_error!("The pipe server stopped"),
            Err(error) => shared::log_error!("The pipe server failed: {error}"),
        }
        let _ = pipe_proxy.send_event(UserEvent::PipeClosed);
    });

    let mut indicator_generation = IndicatorGeneration::default();

    let candidate_window = candidate::create_candidate_window(&event_loop)?;
    let mut applied_appearance = appearance::load().unwrap_or_default();
    // プロセスが落ちたら作り直すので、古いものを先に捨てられるように Option で持つ
    let mut candidate_webview = Some(build_candidate_webview(
        &candidate_window,
        &applied_appearance,
        &event_loop_proxy,
    )?);

    let indicator_window = indicator::create_indicator_window(&event_loop)?;
    let mut indicator_webview = Some(build_indicator_webview(
        &indicator_window,
        &applied_appearance,
        &event_loop_proxy,
    )?);
    let mut candidate_restarts = recovery::Restarts::default();
    let mut indicator_restarts = recovery::Restarts::default();

    // handle window actions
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
    };

    // 入力モード表示の最後の文字。ページの読み込み後に送り直す
    let mut input_mode: Option<String> = None;
    let mut glossary = glossary::Glossary::new();
    let ui_settings = UISettings::new().ok();
    // client と同じ名前で登録した番号のメッセージで知らせる（HWND が再利用されていても、別の窓に害が出ない）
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
                *new_inner_size =
                    window_size(state.size, state.text_scale).to_physical(scale_factor);
            }
            Event::UserEvent(script) => match script {
                UserEvent::IndicatorReady => {
                    // 読み込み前に送った文字と外観は届いていない
                    let mut script = appearance::apply_script(&applied_appearance);
                    if let Some(text) = &input_mode {
                        script.push_str(&format!(";updateInputMethod({text})"));
                    }
                    let _ = evaluate(&indicator_webview, &script);
                }
                UserEvent::Ready => {
                    // 読み込み前に外観が変わっていることもある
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
                    // ページが前の一覧のものを送ったときは、何もしない
                    if !state.lists(index, &text) {
                        return;
                    }
                    // client に頼むと、消えた候補を一覧と入力中の表示から外せる
                    if state
                        .forget
                        .is_some_and(|target| post_choice(choose_message, target, index))
                    {
                        state.forgets = state.forgets.wrapping_add(1);
                        let number = state.forgets;
                        state.awaiting = Some(number);
                        // client が受け付けなかったときは、消せなかったことを出して×を戻す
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
                UserEvent::WebViewFailed(page) => match page {
                    // 候補の内容は、新しいページの Ready で送り直す
                    recovery::Page::Candidate => recovery::rebuild(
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
                    ),
                    recovery::Page::Indicator => recovery::rebuild(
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
                    ),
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
                    seq,
                } => {
                    state.applied_seq = seq;
                    // 幅の下限は 225（CSS px）、上限はモニターの作業領域
                    let size = LogicalSize::new(width.min(state.max_width).max(225.0), height);
                    // 大きさが変わらなければ、窓を動かさない（選択を動かすたびに置き直さない）。
                    // 上に出す一覧の側は、大きさが同じでもここで決まる
                    if size != state.size
                        || extra != state.extra
                        || (state.above && state.side.is_none())
                    {
                        state.size = size;
                        state.extra = extra;
                        state.place(&candidate_window);
                    }
                    state.sync_visibility(&candidate_window);
                }
                UserEvent::WindowAction(action) => {
                    match action {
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
                            // 設定アプリでフォントや大きさを変えたら、次に出すときから反映する
                            let latest =
                                appearance::load().filter(|latest| *latest != applied_appearance);
                            if let Some(latest) = latest {
                                let script = appearance::apply_script(&latest);
                                // 大きさが変わり得るので、測り直しが届くまで表示を待つ
                                let seq = state.next_seq();
                                let _ = evaluate(
                                    &candidate_webview,
                                    &format!("setSeq({seq});{script}"),
                                );
                                let _ = evaluate(&indicator_webview, &script);
                                applied_appearance = latest;
                            }
                            state.show_requested = true;

                            // if mode indicator is already shown, hide it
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
                            // 言い換えた文章を残さない（次に出したとき、一瞬見えるのも防ぐ）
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
                            // 隠れている間に大きさが変わると、前の位置で側が決まっていることがある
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
                            // 打鍵のたびに届くので、変わったときだけページに測り直させる
                            state.text_scale = ui_settings
                                .as_ref()
                                .and_then(|settings| settings.TextScaleFactor().ok())
                                .unwrap_or(1.0);
                            let max_width = css_width(
                                f64::from(work.right - work.left),
                                scale,
                                state.text_scale,
                            );
                            if max_width != state.max_width {
                                state.max_width = max_width;
                                let _ = evaluate(
                                    &candidate_webview,
                                    &format!("setMaxWidth({max_width})"),
                                );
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
                            // 入力位置の中央に合わせ、画面の端では内側へ寄せる
                            let size = indicator::INDICATOR_SIZE
                                * scale_factor_at(&indicator_window, &caret);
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
                            // 同じ一覧でも知らせる先は変わり得る（同じ文をもう一度言い換えたとき）ので、
                            // 同じ一覧を飛ばす前に送る
                            if let Some(script) = state.choice.set(choice) {
                                if let Err(error) = evaluate(&candidate_webview, &script) {
                                    shared::log_error!("Failed to update the candidates: {error}");
                                }
                            }
                            // 語釈の代わりに箱を出す一覧では、語釈を引かない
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
                            // どの候補にも説明が無ければ、空の配列にする（語釈と同じ）
                            let notes = if notes.iter().all(String::is_empty) {
                                Vec::new()
                            } else {
                                notes
                            };
                            let notes = serde_json::to_string(&notes)
                                .context("Failed to serialize notes")
                                .unwrap();
                            // 文節変換では Space のたびに同じ一覧が届く。描き直すと選択の無い
                            // 1 ページ目が一瞬出てちらつくので、同じ一覧なら選択の更新だけを待つ
                            let same_list = state.awaiting.take().is_none()
                                && serialized == state.candidates
                                && learned == state.learned
                                && notes == state.notes;
                            let show_gloss = applied_appearance.show_gloss && !choosable;
                            // 語釈を引く材料も同じなら、引かない
                            if same_list
                                && readings == state.readings
                                && show_gloss == state.show_gloss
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
                            // 読みが違っても語釈まで同じなら、描き直さない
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
                            // パイプから届いた文字列なので、JS の文字列リテラルにして渡す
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
                    }
                }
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
        // 一覧が届く前は 300 で見込むので、上に入る
        assert_eq!(state.side(&work, &caret, 1.0), Some(true));
        // 大きな文字の一覧は上に入らないので、下にする
        state.show_requested = true;
        state.count = 5;
        state.applied_seq = 1;
        state.size.height = 336.0;
        assert_eq!(state.side(&work, &caret, 1.0), Some(false));
        // 決めた後は、箱が出て高さが変わっても動かさない
        state.sent_seq = 2;
        state.size.height = 200.0;
        assert_eq!(state.side(&work, &caret, 1.0), Some(false));
    }

    #[test]
    fn only_the_latest_input_mode_indicator_is_hidden_by_its_timer() {
        let mut indicator = IndicatorGeneration::default();
        let first = indicator.advance();
        assert!(indicator.is_current(first));
        // 出し直すと、前の予約では隠さない
        let second = indicator.advance();
        assert!(!indicator.is_current(first));
        assert!(indicator.is_current(second));
        // 候補を出して隠したあとも、前の予約は効かない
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
