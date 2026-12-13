mod ipc;

use shared::AppConfig;
use std::{path::PathBuf, sync::Mutex};

#[derive(Debug)]
pub struct AppState {
    settings: Mutex<AppConfig>,
    ipc: ipc::IPCService,
}

impl AppState {
    fn new() -> Self {
        AppState {
            settings: Mutex::new(AppConfig::new()),
            ipc: ipc::IPCService::new().unwrap(),
        }
    }
}

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> AppConfig {
    let config = state.settings.lock().unwrap();
    config.clone()
}

#[tauri::command]
fn update_config(state: tauri::State<AppState>, new_config: AppConfig) {
    let mut config = state.settings.lock().unwrap();
    *config = new_config;
    config.write();

    state.ipc.clone().update_config().unwrap();
}

// Zenzai が使えるか。モデル（zenz.gguf）が `%APPDATA%\Kuzukey`（Inno の導入先で、server が読む場所）にあり、
// CPU が llama.cpp の前提の命令を持つこと。設定アプリは別のインストーラーで `%LOCALAPPDATA%` に入るので、自分の隣は見ない。
#[tauri::command]
fn zenzai_available() -> bool {
    shared::cpu_supports_zenzai()
        && std::env::var_os("APPDATA")
            .map(|appdata| {
                PathBuf::from(appdata)
                    .join("Kuzukey")
                    .join("zenz.gguf")
                    .is_file()
            })
            .unwrap_or(false)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new();

    tauri::Builder::default()
        .manage(app_state)
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            greet,
            get_config,
            update_config,
            zenzai_available
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
