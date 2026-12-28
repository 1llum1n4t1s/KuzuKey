mod apps;
mod dictionary_sync;
mod dictionary_transfer;
mod document_import;
mod fonts;
mod ipc;
mod support;
mod update;

use shared::AppConfig;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, FilePath};
use user_dictionary_sync::store::{self, Paths};

#[derive(Debug)]
pub struct AppState {
    // 最後に読んだ結果（読めなかったときは理由）。get_config のたびに読み直す
    settings: Mutex<Result<AppConfig, String>>,
    ipc: ipc::IPCService,
    // 開くように指定されて、画面がまだ取り出していないページ
    page: Mutex<Option<&'static str>>,
}

/// 設定を読み、無い項目を補って書き戻す。読めないファイルは上書きしない。
fn load_settings() -> Result<AppConfig, String> {
    let config = AppConfig::try_read()?;
    // 同じ内容を書き直すと、開いている設定アプリの保存とぶつかるので、変わるときだけ書く
    if !shared::settings_path().is_some_and(|path| file_holds(&path, &config)) {
        // 書けなくても（読み取り専用など）、表示はできる。保存のときに理由が出る
        if let Err(error) = config.try_write() {
            eprintln!("Failed to write the settings: {error}");
        }
    }
    Ok(config)
}

/// `path` の中身が、`config` を書いた場合（`AppConfig::try_write` の形式）と同じか。
fn file_holds(path: &std::path::Path, config: &AppConfig) -> bool {
    std::fs::read_to_string(path).is_ok_and(|current| {
        serde_json::to_string_pretty(config).is_ok_and(|written| written == current)
    })
}

impl AppState {
    fn new() -> Self {
        AppState {
            // 書き戻しは、2 つ目の起動でないと分かってから行う（`run` の `setup`）
            settings: Mutex::new(AppConfig::try_read()),
            // server には呼び出しのときに接続するので、動いていなくても失敗しない
            ipc: ipc::IPCService::new().expect("failed to create the IPC runtime"),
            page: Mutex::new(requested_page(std::env::args())),
        }
    }

    /// 設定を読み直すよう server に知らせる。動いていなければ、次の起動で読まれる。
    /// IPC は別のランタイムで待つので、非同期の処理の中で直接待たず、待つ専用のスレッドに任せる。
    async fn notify_server_async(&self) {
        let ipc = self.ipc.clone();
        let sent = tauri::async_runtime::spawn_blocking(move || ipc.clone().update_config()).await;
        match sent {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("Failed to notify the server: {error}"),
            Err(error) => eprintln!("Failed to notify the server: {error}"),
        }
    }
}

/// 引数で指定されたページ。入力モードのアイコンのメニューから開いたときは server が指定し
/// （crates/server の settings_app）、更新の後は launcher が `--updated` で開き直す。指定が無ければ `None`。
fn requested_page(mut arguments: impl Iterator<Item = String>) -> Option<&'static str> {
    arguments.find_map(|argument| match argument.as_str() {
        "--page=dictionary" => Some("/dictionary"),
        "--updated" => Some("/about?updated"),
        _ => None,
    })
}

/// 起動の引数で指定されたページを置く。取り出される前の指定は、後のものに置き換える。
/// 指定が無ければ何もせず `false`。
fn keep_page(page: &Mutex<Option<&'static str>>, arguments: Vec<String>) -> bool {
    let Some(requested) = requested_page(arguments.into_iter()) else {
        return false;
    };
    *page.lock().unwrap() = Some(requested);
    true
}

/// 置いてある指定を取り出す。
fn take_page(page: &Mutex<Option<&'static str>>) -> Option<&'static str> {
    page.lock().unwrap().take()
}

/// 指定されたページ。画面が起動時と `open-page` の通知で取り出す。起動時の `None` は「入力」。
#[tauri::command]
fn initial_page(state: tauri::State<AppState>) -> Option<&'static str> {
    take_page(&state.page)
}

/// 開いている間にもう一度起動されたときは、今の窓を前に出し、ページの指定があれば画面に移らせる。
fn show_running_window(app: &tauri::AppHandle, arguments: Vec<String>) {
    // 窓や画面の準備の前でも失わないように、指定は先に置く
    let requested = app
        .try_state::<AppState>()
        .is_some_and(|state| keep_page(&state.page, arguments));
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    if requested {
        let _ = window.emit("open-page", ());
    }
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Result<AppConfig, String> {
    let mut settings = state.settings.lock().unwrap();
    // 外で書き換えた設定を次の保存で戻さないように、ファイルから読む。
    // 画面を開くだけで手で書いた内容を整え直さないように、書き戻し（load_settings）は起動時だけ
    *settings = AppConfig::try_read();
    settings.clone()
}

/// 画面の設定に、ファイルの同期の設定を引き継ぐ。同期の設定を変えるのは同期のコマンドだけで、
/// 画面の持つ値は古いことがある（ログインの完了と重なると、接続が前の値に戻る）。
fn keep_dictionary_sync(mut new_config: AppConfig, current: AppConfig) -> AppConfig {
    new_config.dictionary_sync = current.dictionary_sync;
    new_config
}

/// 設定を保存して、server に読み直させる。書けなかったときは、持っている設定を変えずに理由を返す。
#[tauri::command]
async fn update_config(
    state: tauri::State<'_, AppState>,
    new_config: AppConfig,
) -> Result<(), String> {
    {
        let mut settings = state.settings.lock().unwrap();
        // 今のファイルが読めない（壊れている）間は、上書きしない
        let config = keep_dictionary_sync(new_config, AppConfig::try_read()?);
        config.try_write()?;
        *settings = Ok(config);
    }
    // server の応答を待つ間は、ロックを持たない
    state.notify_server_async().await;
    Ok(())
}

/// ユーザー辞書の保存先。ユーザー辞書は、必ず `user-dictionary-sync` の `store` を通して読み書きする
/// （同期の記録と食い違わせないため）。
fn dictionary_paths() -> Result<Paths, String> {
    Paths::from_env().ok_or_else(|| "ユーザー辞書の保存先が見つかりません".to_string())
}

/// ユーザー辞書を読む。ファイルが無ければ空。ロックを待つことがあるので、`async`（メインスレッドの外）で動かす。
#[tauri::command]
async fn get_user_dictionary() -> Result<shared::user_dictionary::UserDictionary, String> {
    store::read_dictionary(&dictionary_paths()?).map_err(|e| e.to_string())
}

/// ユーザー辞書のファイルの更新時刻（ナノ秒の数字の文字列）。窓に戻ったときに、一覧を読み直すかを決めるのに使う。
#[tauri::command]
fn user_dictionary_modified() -> Result<String, String> {
    Ok(store::dictionary_modified(&dictionary_paths()?).to_string())
}

/// 1 語を確かめて、整えた形を返す。使えなければ理由を返す。
#[tauri::command]
fn check_user_word(
    word: shared::user_dictionary::UserWord,
) -> Result<shared::user_dictionary::UserWord, String> {
    word.sanitized().map_err(str::to_string)
}

/// ユーザー辞書を 1 つの操作で編集して、server に読み直させる。`remove` の語を消し、`add` の語を足す
/// （更新は両方）。結果の辞書を返す。server が動いていなくても、保存はできる（次の起動で読まれる）。
/// 一覧を丸ごと保存しない（同期で取り込んだ語を、古い一覧で上書きして消さないため）。
#[tauri::command]
async fn edit_user_dictionary(
    state: tauri::State<'_, AppState>,
    remove: Option<shared::user_dictionary::UserWord>,
    add: Option<shared::user_dictionary::UserWord>,
) -> Result<shared::user_dictionary::UserDictionary, String> {
    let dictionary = store::edit(
        &dictionary_paths()?,
        store::now_millis(),
        remove.as_ref(),
        add.as_ref(),
    )
    .map_err(|e| e.to_string())?;
    state.notify_server_async().await;
    Ok(dictionary)
}

fn chosen(path: FilePath) -> Result<(PathBuf, String), String> {
    let path = path.into_path().map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((path, name))
}

fn read_import_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| format!("ファイルを読めませんでした: {e}");
    let file = std::fs::File::open(path).map_err(failed)?;
    let max = dictionary_transfer::MAX_FILE_BYTES;
    if file.metadata().map_err(failed)?.len() > max {
        return Err(dictionary_transfer::too_large());
    }
    // 調べた後に大きくなっても、上限より先は読まない
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

/// 取り込むファイルを選んで調べる。辞書は変えない。取り消したら `None`。
/// ダイアログを開いたまま待つので、`async`（メインスレッドの外）で動かす。
#[tauri::command]
async fn read_user_dictionary_import(
    window: tauri::WebviewWindow,
) -> Result<Option<dictionary_transfer::ImportPreview>, String> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("テキスト", &["txt", "tsv"])
        .blocking_pick_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let (path, name) = chosen(picked)?;
    let bytes = read_import_file(&path)?;
    let current = store::read_dictionary(&dictionary_paths()?).map_err(|e| e.to_string())?;
    dictionary_transfer::preview(name, &bytes, &current.entries).map(Some)
}

/// 文書を選んで、ユーザー辞書に足す言葉を探す。辞書は変えない。取り消したら `None`。
/// 文書はこの PC の中だけで調べる。
#[tauri::command]
async fn find_words_in_documents(
    window: tauri::WebviewWindow,
) -> Result<Option<document_import::DocumentPreview>, String> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("文書", document_import::EXTENSIONS)
        .blocking_pick_files();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let mut text = String::new();
    let mut unread = Vec::new();
    let mut length = 0;
    for file in picked {
        let (path, name) = chosen(file)?;
        let bytes = read_import_file(&path).map_err(|reason| format!("{name}: {reason}"))?;
        let part = document_import::text(&name, bytes, &mut unread)?;
        // 区切りの改行も数える。上限を超えたら、残りのファイルは読まない
        length += part.chars().count() + 1;
        document_import::check_length(length)?;
        text.push_str(&part);
        text.push('\n');
    }
    let current = store::read_dictionary(&dictionary_paths()?).map_err(|e| e.to_string())?;
    let install_dir = shared::install_dir().ok_or("KuzuKey の導入先が見つかりません")?;
    let dictionary = shared::bundled_dir(&install_dir, "Dictionary");
    document_import::preview(&text, unread, &current.entries, &dictionary).map(Some)
}

#[derive(serde::Serialize)]
struct AddResult {
    dictionary: shared::user_dictionary::UserDictionary,
    added: usize,
    already_registered: usize,
    over_limit: usize,
}

/// 今の辞書に語を足して保存する。確かめている間に辞書が変わっていても、上書きしない
/// （足す操作として、ロックの中で今の辞書に対して行う）。
#[tauri::command]
async fn add_user_dictionary_words(
    state: tauri::State<'_, AppState>,
    words: Vec<shared::user_dictionary::UserWord>,
) -> Result<AddResult, String> {
    let (dictionary, summary) = store::add_words(&dictionary_paths()?, store::now_millis(), &words)
        .map_err(|e| e.to_string())?;
    if summary.added > 0 {
        state.notify_server_async().await;
    }
    Ok(AddResult {
        dictionary,
        added: summary.added,
        already_registered: summary.already_registered,
        over_limit: summary.over_limit,
    })
}

#[derive(serde::Serialize)]
struct ExportResult {
    file_name: String,
    count: usize,
    atok_risky: usize,
}

/// 保存先を選んで、辞書を `format` の形で書き出す。取り消したら `None`。
#[tauri::command]
async fn export_user_dictionary(
    window: tauri::WebviewWindow,
    format: dictionary_transfer::Format,
) -> Result<Option<ExportResult>, String> {
    use dictionary_transfer::Format;

    let words = store::read_dictionary(&dictionary_paths()?)
        .map_err(|e| e.to_string())?
        .entries;
    if words.is_empty() {
        return Err("書き出す単語がありません".to_string());
    }
    let product = match format {
        Format::MicrosoftIme => "MicrosoftIME",
        Format::Google => "Google",
        Format::Atok => "ATOK",
    };
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("テキスト", &["txt"])
        .set_file_name(format!("KuzuKey_ユーザー辞書_{product}.txt"))
        .blocking_save_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let (path, file_name) = chosen(picked)?;
    std::fs::write(&path, dictionary_transfer::generate(format, &words))
        .map_err(|e| e.to_string())?;
    Ok(Some(ExportResult {
        file_name,
        count: words.len(),
        atok_risky: if format == Format::Atok {
            dictionary_transfer::atok_risky(&words)
        } else {
            0
        },
    }))
}

/// 学習した入力履歴を消す。server に頼むので、server が動いていなければ失敗する。
#[tauri::command]
async fn reset_learning(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || ipc.reset_learning())
        .await
        .map_err(|error| error.to_string())
        .and_then(|sent| sent.map_err(|error| error.to_string()))
        .map_err(|error| {
            eprintln!("Failed to reset learning: {error}");
            "変換サーバーに依頼できませんでした。Windows にサインインし直してから、もう一度消去してください。"
                .to_string()
        })
}

/// 言い換えのモデルの状態。`retry` は、失敗した取得をもう一度始めさせる。
#[tauri::command]
async fn rewrite_status(
    state: tauri::State<'_, AppState>,
    retry: bool,
) -> Result<ipc::RewriteStatus, String> {
    let mut ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || ipc.rewrite_status(retry))
        .await
        .map_err(|error| error.to_string())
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

// 選べるフォント（インストール済みのファミリー名）。時間がかかるので、`async`（画面のスレッドの外）で動かす。
#[tauri::command]
async fn list_fonts() -> Result<Vec<String>, String> {
    fonts::system_font_families()
}

/// 入力モードを指定できるアプリ（開いているアプリと、スタートメニューのアプリ）。
#[tauri::command]
async fn list_apps() -> Result<Vec<apps::AppEntry>, String> {
    tauri::async_runtime::spawn_blocking(apps::list)
        .await
        .map_err(|error| error.to_string())
}

/// アプリの exe をファイルから選ぶ。取り消したら `None`。
#[tauri::command]
async fn choose_app(window: tauri::WebviewWindow) -> Result<Option<apps::AppEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("アプリ", &["exe"]);
        if let Some(folder) = std::env::var_os("ProgramFiles") {
            dialog = dialog.set_directory(folder);
        }
        let Some(picked) = dialog.blocking_pick_file() else {
            return Ok(None);
        };
        let (path, name) = chosen(picked)?;
        apps::from_file(&path)
            .map(Some)
            .ok_or_else(|| format!("{name} はアプリ（.exe）ではありません"))
    })
    .await
    .map_err(|error| error.to_string())?
}

// 同梱フォントのバイト列。設定アプリのプレビューで、同梱フォントを `FontFace` として読み込むのに使う。
#[tauri::command]
async fn bundled_font(name: String) -> Result<tauri::ipc::Response, String> {
    fonts::bundled_font(&name).map(tauri::ipc::Response::new)
}

// 窓の背景色（src/index.css の --background と --foreground と同じ値。xp だけは XP の青いタイトルバーにする）。
// (背景, 文字) を 0x00BBGGRR で返す。
// `theme` は自動を除いた配色の名前。
fn window_colors(theme: &str) -> (u32, u32) {
    match theme {
        "dark" => (0x001E_1C1C, 0x00F7_F5F5),
        "onedark" => (0x002B_2521, 0x00BF_B2AB),
        "pastel-pink" => (0x00F9_F5FF, 0x0040_344A),
        "pastel-blue" => (0x00FD_FAF3, 0x004F_4024),
        "pastel-aurora" => (0x00FD_F7F8, 0x004A_3234),
        "xp" => (0x00E6_5800, 0x00FF_FFFF),
        _ => (0x00F7_F5F5, 0x001F_1D1D),
    }
}

// 配色の明暗。自動は None（Windows の設定に従う）。
fn window_scheme(theme: &str) -> Option<tauri::Theme> {
    match theme {
        "light" | "pastel-pink" | "pastel-blue" | "pastel-aurora" | "xp" => {
            Some(tauri::Theme::Light)
        }
        "dark" | "onedark" => Some(tauri::Theme::Dark),
        _ => None,
    }
}

// タイトルバーと窓の枠を、窓の背景色に合わせる。境目が見えなくなる（Windows 11）。古い Windows では効かないだけ。
fn apply_window_colors(window: &tauri::WebviewWindow, theme: &str) {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        },
    };

    let (background, text) = window_colors(theme);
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

// 設定アプリの配色（`mode` は設定の名前）。`resolved` は、実際の明暗（light か dark）。
#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, mode: String, resolved: String) {
    let scheme = window_scheme(&mode);
    let _ = window.set_theme(scheme);
    apply_window_colors(&window, if scheme.is_some() { &mode } else { &resolved });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new();

    tauri::Builder::default()
        // 2 つ目の起動を終わらせて、1 つ目の窓を使う。プラグインは最初に登録する
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            show_running_window(app, arguments)
        }))
        .manage(app_state)
        .manage(support::Support::default())
        .setup(|app| {
            // 2 つ目の起動はここに来ない。1 つ目の保存を、先に読んだ古い内容で上書きしない
            if let Ok(mut settings) = app.state::<AppState>().settings.lock() {
                *settings = load_settings();
            }
            dictionary_sync::forget_unused_google_drive();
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
                let colors = match window_scheme(&theme) {
                    Some(_) => theme.as_str(),
                    None if matches!(window.theme(), Ok(tauri::Theme::Dark)) => "dark",
                    None => "light",
                };
                apply_window_colors(&window, colors);
            }
            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        // Rust 側からだけ呼ぶので、capabilities には足さない（画面からのファイル選択は許可しない）
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            initial_page,
            get_config,
            update_config,
            get_user_dictionary,
            user_dictionary_modified,
            check_user_word,
            edit_user_dictionary,
            dictionary_sync::choose_dictionary_sync_folder,
            dictionary_sync::resume_dictionary_sync,
            dictionary_sync::stop_dictionary_sync,
            dictionary_sync::sync_dictionary_now,
            dictionary_sync::get_dictionary_sync_status,
            dictionary_sync::google_drive_available,
            dictionary_sync::connect_google_drive,
            dictionary_sync::google_drive_signing_in,
            dictionary_sync::cancel_google_drive_sign_in,
            dictionary_sync::refresh_google_drive_account,
            read_user_dictionary_import,
            find_words_in_documents,
            add_user_dictionary_words,
            export_user_dictionary,
            reset_learning,
            zenzai_available,
            rewrite_status,
            list_apps,
            choose_app,
            list_fonts,
            bundled_font,
            update::check_update,
            update::update_now,
            support::request_support_code,
            support::read_support_logs,
            support::submit_support_inquiry,
            set_window_theme
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_the_screen_keeps_the_sync_settings_of_the_file() {
        let screen = AppConfig::default();
        let mut file = AppConfig::default();
        file.dictionary_sync.enable = true;
        file.dictionary_sync.drive_connection = "connected".to_string();
        let saved = keep_dictionary_sync(screen, file.clone());
        assert_eq!(saved.dictionary_sync, file.dictionary_sync);
    }

    fn arguments(page: &str) -> Vec<String> {
        vec!["kuzukey-settings.exe".to_string(), page.to_string()]
    }

    #[test]
    fn a_requested_page_is_taken_only_once() {
        let page = Mutex::new(None);
        assert!(keep_page(&page, arguments("--page=dictionary")));
        // ページの指定が無い起動は、置いてある指定を消さない
        assert!(!keep_page(&page, arguments("")));
        assert_eq!(take_page(&page), Some("/dictionary"));
        assert_eq!(take_page(&page), None);
    }

    #[test]
    fn a_later_request_wins() {
        let page = Mutex::new(None);
        keep_page(&page, arguments("--page=dictionary"));
        keep_page(&page, arguments("--updated"));
        assert_eq!(take_page(&page), Some("/about?updated"));
    }

    // 起動時の書き戻しは、この判定が「同じ」なら省く。違う内容を「同じ」とすると、足した項目が書かれない
    #[test]
    fn only_the_written_form_is_current() {
        let path =
            std::env::temp_dir().join(format!("kuzukey-settings-{}.json", std::process::id()));
        let config = AppConfig::default();
        let written = serde_json::to_string_pretty(&config).unwrap();
        assert!(!file_holds(&path, &config));
        std::fs::write(&path, &written).unwrap();
        assert!(file_holds(&path, &config));
        std::fs::write(&path, r#"{"version":"0.1.0"}"#).unwrap();
        assert!(!file_holds(&path, &config));
        std::fs::remove_file(&path).unwrap();
    }
}
