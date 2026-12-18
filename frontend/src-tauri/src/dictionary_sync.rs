//! ユーザー辞書の同期の設定アプリ側。フォルダーを選んで設定に保存し、server に知らせる。
//! 同期フォルダーを読み書きして他の PC の変更を取り込むのは server だけ（ここは選んだ場所を確かめるだけ）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tauri::State;
use tauri_plugin_dialog::DialogExt;
use user_dictionary_sync::folder;
use user_dictionary_sync::status::{self, Status};
use user_dictionary_sync::store::{self, Paths};

use crate::AppState;

/// 「今すぐ同期」が、server の同期を待つ長さ。
const SYNC_WAIT: Duration = Duration::from_secs(30);

fn paths() -> Result<Paths, String> {
    Paths::from_env().ok_or_else(|| "同期の保存先が見つかりません".to_string())
}

/// 同期の置き場にしてはいけない場所（KuzuKey 自身の保存先と導入先）。
fn forbidden(paths: &Paths) -> Vec<PathBuf> {
    let mut places = vec![paths.data_dir.clone(), paths.local_dir.clone()];
    places.extend(shared::install_dir());
    places
}

/// 設定ファイルを読み直して `change` を当て、書いて、持っている設定も入れ替える。
/// 今のファイルが読めない（壊れている）間は、上書きしない。
fn save_sync_config(
    state: &AppState,
    change: impl FnOnce(&mut shared::DictionarySyncConfig) -> Result<(), String>,
) -> Result<(), String> {
    let mut settings = state.settings.lock().map_err(|e| e.to_string())?;
    let mut config = shared::AppConfig::try_read()?;
    change(&mut config.dictionary_sync)?;
    config.try_write()?;
    *settings = Ok(config);
    Ok(())
}

/// 同期のフォルダーを選んで、同期を始める。取り消したら `None`、選べたら選んだ（直した）フォルダーを返す。
/// ダイアログを開いたまま待つので、`async`（メインスレッドの外）で動かす。
#[tauri::command]
pub async fn choose_dictionary_sync_folder(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let picked = picked.into_path().map_err(|e| e.to_string())?;
    let paths = paths()?;
    let base = folder::normalize_choice(&picked, &forbidden(&paths)).map_err(|e| e.to_string())?;
    folder::prepare(&base).map_err(|e| e.to_string())?;
    let chosen = base
        .to_str()
        .ok_or("このフォルダーの名前は使えません")?
        .to_string();
    // フォルダーが変わるときは、前のフォルダーで見た記録と公開した記録を忘れる。
    // 書き込みのロックを待つので、設定を持つ Mutex を取る前に済ませる
    if shared::AppConfig::try_read()?.dictionary_sync.folder != chosen {
        store::forget_folder(&paths).map_err(|e| e.to_string())?;
    }
    save_sync_config(&state, |config| {
        config.enable = true;
        config.folder = chosen.clone();
        Ok(())
    })?;
    state.notify_server_async().await;
    Ok(Some(chosen))
}

/// 止めていた同期を、同じフォルダーで再開する。
#[tauri::command]
pub async fn resume_dictionary_sync(state: State<'_, AppState>) -> Result<(), String> {
    save_sync_config(&state, |config| {
        if config.folder.is_empty() {
            return Err("同期するフォルダーが選ばれていません".to_string());
        }
        config.enable = true;
        Ok(())
    })?;
    state.notify_server_async().await;
    Ok(())
}

/// 同期を止める。フォルダーのファイルは消さない。
#[tauri::command]
pub async fn stop_dictionary_sync(state: State<'_, AppState>) -> Result<(), String> {
    save_sync_config(&state, |config| {
        config.enable = false;
        Ok(())
    })?;
    state.notify_server_async().await;
    Ok(())
}

/// 同期の状態（server が書く）。まだ一度も動いていなければ `None`。
#[tauri::command]
pub fn get_dictionary_sync_status() -> Result<Option<Status>, String> {
    Ok(status::read(&paths()?))
}

/// server に同期を頼み、終わるのを待つ（最大 30 秒）。結果は `get_dictionary_sync_status` で読む。
/// server に頼めないときは、理由を返す。
#[tauri::command]
pub async fn sync_dictionary_now(state: State<'_, AppState>) -> Result<(), String> {
    let paths = paths()?;
    let requested = store::now_millis();
    let ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ipc.clone().update_config().map_err(|error| {
            eprintln!("Failed to ask the server to sync: {error}");
            "変換サーバーに依頼できませんでした。Windows にサインインし直してから、もう一度同期してください。"
                .to_string()
        })?;
        let started = Instant::now();
        while started.elapsed() < SYNC_WAIT {
            if status::read(&paths).is_some_and(|status| status.checked_at >= requested) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err("同期がまだ終わっていません。しばらくしてから、状態を確かめてください".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
