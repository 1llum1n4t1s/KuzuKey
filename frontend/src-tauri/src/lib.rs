mod fonts;
mod ipc;
mod update;

use shared::AppConfig;
use std::sync::Mutex;
use tauri::Manager;

#[derive(Debug)]
pub struct AppState {
    // 読めなかったときは理由を持ち、get_config のたびに読み直す
    settings: Mutex<Result<AppConfig, String>>,
    ipc: ipc::IPCService,
}

/// 設定を読み、無い項目を補って書き戻す。読めないファイルは上書きしない。
fn load_settings() -> Result<AppConfig, String> {
    let config = AppConfig::try_read()?;
    // 書けなくても（読み取り専用など）、表示はできる。保存のときに理由が出る
    if let Err(error) = config.try_write() {
        eprintln!("Failed to write the settings: {error}");
    }
    Ok(config)
}

impl AppState {
    fn new() -> Self {
        AppState {
            settings: Mutex::new(load_settings()),
            // server には呼び出しのときに接続するので、動いていなくても失敗しない
            ipc: ipc::IPCService::new().expect("failed to create the IPC runtime"),
        }
    }

    /// 設定を読み直すよう server に知らせる。動いていなければ、次の起動で読まれる。
    fn notify_server(&self) {
        if let Err(error) = self.ipc.clone().update_config() {
            eprintln!("Failed to notify the server: {error}");
        }
    }
}

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Result<AppConfig, String> {
    let mut settings = state.settings.lock().unwrap();
    if settings.is_err() {
        *settings = load_settings();
    }
    settings.clone()
}

/// 設定を保存して、server に読み直させる。書けなかったときは、持っている設定を変えずに理由を返す。
#[tauri::command]
fn update_config(state: tauri::State<AppState>, new_config: AppConfig) -> Result<(), String> {
    {
        let mut settings = state.settings.lock().unwrap();
        // 今のファイルが読めない（壊れている）間は、上書きしない
        AppConfig::try_read()?;
        new_config.try_write()?;
        *settings = Ok(new_config);
    }
    // server の応答を待つ間は、ロックを持たない
    state.notify_server();
    Ok(())
}

/// ユーザー辞書を読む。ファイルが無ければ空。
#[tauri::command]
fn get_user_dictionary() -> Result<shared::user_dictionary::UserDictionary, String> {
    shared::user_dictionary::read()
}

/// 1 語を確かめて、整えた形を返す。使えなければ理由を返す。
#[tauri::command]
fn check_user_word(
    word: shared::user_dictionary::UserWord,
) -> Result<shared::user_dictionary::UserWord, String> {
    word.sanitized().map_err(str::to_string)
}

/// ユーザー辞書を保存して、server に読み直させる。server が動いていなくても、保存はできる（次の起動で読まれる）。
#[tauri::command]
fn save_user_dictionary(
    state: tauri::State<AppState>,
    dictionary: shared::user_dictionary::UserDictionary,
) -> Result<shared::user_dictionary::UserDictionary, String> {
    let max = shared::user_dictionary::MAX_ENTRIES;
    if dictionary.entries.len() > max {
        return Err(format!("登録できるのは {max} 語までです"));
    }
    let dictionary = dictionary.sanitized();
    shared::user_dictionary::write(&dictionary)?;
    state.notify_server();
    Ok(dictionary)
}

/// 学習した入力履歴を消す。server に頼むので、server が動いていなければ失敗する。
#[tauri::command]
fn reset_learning(state: tauri::State<AppState>) -> Result<(), String> {
    state.ipc.clone().reset_learning().map_err(|error| {
        eprintln!("Failed to reset learning: {error}");
        "変換サーバーに依頼できませんでした。Windows にサインインし直してから、もう一度消去してください。"
            .to_string()
    })
}

// Zenzai が使えるか。モデル（zenz.gguf）が Inno の導入先（server が読む場所）にあり、
// CPU が llama.cpp の前提の命令を持つこと。開発中は別の場所から動くので、自分の隣は見ない。
/// 使えないときは、画面にそのまま出す理由を返す。
#[tauri::command]
fn zenzai_available() -> Result<(), String> {
    if !shared::cpu_supports_zenzai() {
        return Err(
            "この PC の CPU は Zenzai に必要な命令（AVX2 など）に対応していないため、使えません"
                .to_string(),
        );
    }
    let model_exists = shared::install_dir().is_some_and(|dir| dir.join("zenz.gguf").is_file());
    if !model_exists {
        return Err(
            r"モデル（zenz.gguf）が KuzuKey の導入先に無いため、使えません。KuzuKey をインストールし直してください"
                .to_string(),
        );
    }
    Ok(())
}

// 選べるフォント（インストール済みのファミリー名）。
#[tauri::command]
fn list_fonts() -> Result<Vec<String>, String> {
    fonts::system_font_families()
}

// 同梱フォントのバイト列。設定アプリのプレビューで、同梱フォントを `FontFace` として読み込むのに使う。
#[tauri::command]
fn bundled_font(name: String) -> Result<tauri::ipc::Response, String> {
    fonts::bundled_font(&name).map(tauri::ipc::Response::new)
}

// 窓の背景色（src/index.css の --background と --foreground と同じ値）。(背景, 文字) を 0x00BBGGRR で返す。
fn window_colors(dark: bool) -> (u32, u32) {
    if dark {
        (0x001E_1C1C, 0x00F7_F5F5)
    } else {
        (0x00F7_F5F5, 0x001F_1D1D)
    }
}

// タイトルバーと窓の枠を、窓の背景色に合わせる。境目が見えなくなる（Windows 11）。古い Windows では効かないだけ。
fn apply_window_colors(window: &tauri::WebviewWindow, dark: bool) {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        },
    };

    let (background, text) = window_colors(dark);
    let _ = window.set_background_color(Some(tauri::window::Color(
        (background & 0xFF) as u8,
        ((background >> 8) & 0xFF) as u8,
        ((background >> 16) & 0xFF) as u8,
        255,
    )));

    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let hwnd = HWND(hwnd.0 as _);
    for (attribute, color) in [
        (DWMWA_CAPTION_COLOR, background),
        (DWMWA_BORDER_COLOR, background),
        (DWMWA_TEXT_COLOR, text),
    ] {
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attribute,
                &color as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

// 設定アプリの配色（自動・ライト・ダーク）。`resolved` は、自動のときの実際の配色（light か dark）。
#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, mode: String, resolved: String) {
    let theme = match mode.as_str() {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    };
    let _ = window.set_theme(theme);
    apply_window_colors(&window, resolved == "dark");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new();

    tauri::Builder::default()
        .manage(app_state)
        .setup(|app| {
            // 起動直後の色。画面の読み込みが済んだら、画面側が改めて指定する
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title(&format!("KuzuKey v{}", app.package_info().version));
                // 起動時に読み込み済みの設定を使う（ファイルを読み直さない）
                let theme = app
                    .state::<AppState>()
                    .settings
                    .lock()
                    .ok()
                    .and_then(|settings| {
                        let config = settings.as_ref().ok()?;
                        Some(config.appearance.theme.clone())
                    })
                    .unwrap_or_default();
                let dark = match theme.as_str() {
                    "dark" => true,
                    "light" => false,
                    _ => matches!(window.theme(), Ok(tauri::Theme::Dark)),
                };
                apply_window_colors(&window, dark);
            }
            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            greet,
            get_config,
            update_config,
            get_user_dictionary,
            check_user_word,
            save_user_dictionary,
            reset_learning,
            zenzai_available,
            list_fonts,
            bundled_font,
            update::check_update,
            update::update_now,
            set_window_theme
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
