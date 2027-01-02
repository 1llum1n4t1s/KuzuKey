mod apps;
mod dictionary_sync;
mod dictionary_transfer;
mod document_import;
mod fonts;
mod ipc;
mod pdf_process;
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
    settings: Mutex<Result<AppConfig, String>>,
    ipc: ipc::IPCService,
    page: Mutex<Option<&'static str>>,
}

fn load_settings() -> Result<AppConfig, String> {
    let config = AppConfig::try_read()?;
    if !shared::settings_path().is_some_and(|path| file_holds(&path, &config)) {
        if let Err(error) = config.try_write() {
            shared::log_error!("Failed to write the settings: {error}");
        }
    }
    Ok(config)
}

fn file_holds(path: &std::path::Path, config: &AppConfig) -> bool {
    std::fs::read_to_string(path).is_ok_and(|current| {
        serde_json::to_string_pretty(config).is_ok_and(|written| written == current)
    })
}

impl AppState {
    fn new() -> Self {
        AppState {
            settings: Mutex::new(AppConfig::try_read()),
            ipc: ipc::IPCService::new().expect("failed to create the IPC runtime"),
            page: Mutex::new(requested_page(std::env::args())),
        }
    }

    async fn notify_server_async(&self) {
        let ipc = self.ipc.clone();
        let sent = tauri::async_runtime::spawn_blocking(move || ipc.clone().update_config()).await;
        match sent {
            Ok(Ok(())) => {}
            Ok(Err(error)) => shared::log_error!("Failed to notify the server: {error}"),
            Err(error) => shared::log_error!("Failed to notify the server: {error}"),
        }
    }
}

fn requested_page(mut arguments: impl Iterator<Item = String>) -> Option<&'static str> {
    arguments.find_map(|argument| match argument.as_str() {
        "--page=dictionary" => Some("/dictionary"),
        "--updated" => Some("/about?updated"),
        _ => None,
    })
}

fn keep_page(page: &Mutex<Option<&'static str>>, arguments: Vec<String>) -> bool {
    let Some(requested) = requested_page(arguments.into_iter()) else {
        return false;
    };
    *page.lock().unwrap() = Some(requested);
    true
}

fn take_page(page: &Mutex<Option<&'static str>>) -> Option<&'static str> {
    page.lock().unwrap().take()
}

#[tauri::command]
fn initial_page(state: tauri::State<AppState>) -> Option<&'static str> {
    take_page(&state.page)
}

fn show_running_window(app: &tauri::AppHandle, arguments: Vec<String>) {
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
    *settings = AppConfig::try_read();
    settings.clone()
}

fn keep_dictionary_sync(mut new_config: AppConfig, current: AppConfig) -> AppConfig {
    new_config.dictionary_sync = current.dictionary_sync;
    new_config
}

#[tauri::command]
async fn update_config(app: tauri::AppHandle, new_config: AppConfig) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        let mut settings = state.settings.lock().unwrap();
        let config = keep_dictionary_sync(new_config, AppConfig::try_read()?);
        config.try_write()?;
        *settings = Ok(config);
        Ok::<_, String>(())
    })
    .await
    .map_err(|e| e.to_string())??;
    app.state::<AppState>().notify_server_async().await;
    Ok(())
}

fn dictionary_paths() -> Result<Paths, String> {
    Paths::from_env().ok_or_else(|| "ユーザー辞書の保存先が見つかりません".to_string())
}

#[tauri::command]
async fn get_user_dictionary() -> Result<shared::user_dictionary::UserDictionary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        store::read_dictionary(&dictionary_paths()?).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn user_dictionary_modified() -> Result<String, String> {
    let stamp = store::stamp(&dictionary_paths()?.dictionary());
    Ok(stamp.map_or_else(String::new, |(modified, size)| format!("{modified}-{size}")))
}

#[tauri::command]
fn check_user_word(
    word: shared::user_dictionary::UserWord,
) -> Result<shared::user_dictionary::UserWord, String> {
    word.sanitized().map_err(str::to_string)
}

#[tauri::command]
async fn edit_user_dictionary(
    state: tauri::State<'_, AppState>,
    remove: Option<shared::user_dictionary::UserWord>,
    add: Option<shared::user_dictionary::UserWord>,
) -> Result<shared::user_dictionary::UserDictionary, String> {
    let dictionary = tauri::async_runtime::spawn_blocking(move || {
        store::edit(
            &dictionary_paths()?,
            store::now_millis(),
            remove.as_ref(),
            add.as_ref(),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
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
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

#[tauri::command]
async fn read_user_dictionary_import(
    window: tauri::WebviewWindow,
) -> Result<Option<dictionary_transfer::ImportPreview>, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn find_words_in_documents(
    window: tauri::WebviewWindow,
) -> Result<Option<document_import::DocumentPreview>, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
            length += part.chars().count() + 1;
            document_import::check_length(length)?;
            text.push_str(&part);
            text.push('\n');
        }
        let current = store::read_dictionary(&dictionary_paths()?).map_err(|e| e.to_string())?;
        let install_dir = shared::install_dir().ok_or("KuzuKey の導入先が見つかりません")?;
        let dictionary = shared::bundled_dir(&install_dir, "Dictionary");
        document_import::preview(&text, unread, &current.entries, &dictionary).map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
struct AddResult {
    dictionary: shared::user_dictionary::UserDictionary,
    added: usize,
    already_registered: usize,
    over_limit: usize,
}

#[tauri::command]
async fn add_user_dictionary_words(
    state: tauri::State<'_, AppState>,
    words: Vec<shared::user_dictionary::UserWord>,
) -> Result<AddResult, String> {
    let (dictionary, summary) = tauri::async_runtime::spawn_blocking(move || {
        store::add_words(&dictionary_paths()?, store::now_millis(), &words)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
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

#[tauri::command]
async fn export_user_dictionary(
    window: tauri::WebviewWindow,
    format: dictionary_transfer::Format,
) -> Result<Option<ExportResult>, String> {
    use dictionary_transfer::Format;

    tauri::async_runtime::spawn_blocking(move || {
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
        shared::write_via_temporary(
            &path,
            &path.with_file_name(format!("~{file_name}.tmp")),
            &dictionary_transfer::generate(format, &words),
            false,
            |from, to| std::fs::rename(from, to),
        )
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
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn reset_learning(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || ipc.reset_learning())
        .await
        .map_err(|error| error.to_string())
        .and_then(|sent| sent.map_err(|error| error.to_string()))
        .map_err(|error| {
            shared::log_error!("Failed to reset learning: {error}");
            "変換サーバーに依頼できませんでした。Windows にサインインし直してから、もう一度消去してください。"
                .to_string()
        })
}

#[tauri::command]
async fn rewrite_status(
    state: tauri::State<'_, AppState>,
    retry: bool,
) -> Result<ipc::ModelStatus, String> {
    let mut ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || ipc.rewrite_status(retry))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn neural_model_status(
    state: tauri::State<'_, AppState>,
    retry: bool,
) -> Result<ipc::ModelStatus, String> {
    let mut ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || ipc.neural_model_status(retry))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn supports_liquid_glass() -> bool {
    shared::supports_liquid_glass()
}

#[tauri::command]
async fn list_fonts() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(fonts::system_font_families)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_apps() -> Result<Vec<apps::AppEntry>, String> {
    tauri::async_runtime::spawn_blocking(apps::list)
        .await
        .map_err(|error| error.to_string())
}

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

#[tauri::command]
async fn bundled_font(name: String) -> Result<tauri::ipc::Response, String> {
    fonts::bundled_font(&name).map(tauri::ipc::Response::new)
}

fn window_colors(theme: &str) -> (u32, u32) {
    match theme {
        "dark" => (0x001E_1C1C, 0x00F7_F5F5),
        "onedark" => (0x002B_2521, 0x00BF_B2AB),
        "claude-code-dark" => (0x001D_1E1F, 0x00F5_F9FA),
        "claude-code-light" => (0x00ED_F4F5, 0x001D_1E1F),
        "pastel-pink" => (0x00F9_F5FF, 0x0040_344A),
        "pastel-blue" => (0x00FD_FAF3, 0x004F_4024),
        "pastel-aurora" => (0x00FD_F7F8, 0x004A_3234),
        "xp" => (0x00E6_5800, 0x00FF_FFFF),
        _ => (0x00F7_F5F5, 0x001F_1D1D),
    }
}

fn window_scheme(theme: &str) -> Option<tauri::Theme> {
    match theme {
        "light" | "claude-code-light" | "pastel-pink" | "pastel-blue" | "pastel-aurora" | "xp" => {
            Some(tauri::Theme::Light)
        }
        "dark" | "onedark" | "claude-code-dark" => Some(tauri::Theme::Dark),
        _ => None,
    }
}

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

#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, mode: String, resolved: String) {
    let scheme = window_scheme(&mode);
    let _ = window.set_theme(scheme);
    apply_window_colors(&window, if scheme.is_some() { &mode } else { &resolved });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if pdf_process::run_if_requested() {
        return;
    }
    shared::log::init("settings");
    let app_state = AppState::new();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            show_running_window(app, arguments)
        }))
        .manage(app_state)
        .manage(support::Support::default())
        .setup(|app| {
            if let Ok(mut settings) = app.state::<AppState>().settings.lock() {
                *settings = load_settings();
            }
            dictionary_sync::forget_unused_google_drive();
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title(&format!("KuzuKey v{}", app.package_info().version));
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            initial_page,
            get_config,
            supports_liquid_glass,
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
            neural_model_status,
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
    fn the_last_requested_page_is_taken_only_once() {
        let page = Mutex::new(None);
        assert!(keep_page(&page, arguments("--page=dictionary")));
        assert!(!keep_page(&page, arguments("")));
        assert_eq!(take_page(&page), Some("/dictionary"));
        assert_eq!(take_page(&page), None);

        keep_page(&page, arguments("--page=dictionary"));
        keep_page(&page, arguments("--updated"));
        assert_eq!(take_page(&page), Some("/about?updated"));
    }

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
