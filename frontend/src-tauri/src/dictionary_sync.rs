use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use google_drive::drive::Drive;
use google_drive::http::WinHttp;
use google_drive::{auth, sync, token, Failure};
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use user_dictionary_sync::folder;
use user_dictionary_sync::status::{self, Status};
use user_dictionary_sync::store::{self, Paths};

use crate::AppState;

const SYNC_WAIT: Duration = Duration::from_secs(30);

static SIGN_IN: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn pending_sign_in() -> MutexGuard<'static, Option<Arc<AtomicBool>>> {
    SIGN_IN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn cancel_sign_in() {
    if let Some(cancelled) = pending_sign_in().take() {
        cancelled.store(true, Ordering::SeqCst);
    }
}

struct SignIn(Arc<AtomicBool>);

impl SignIn {
    fn start() -> SignIn {
        cancel_sign_in();
        let cancelled = Arc::new(AtomicBool::new(false));
        *pending_sign_in() = Some(cancelled.clone());
        SignIn(cancelled)
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        let mut pending = pending_sign_in();
        if pending
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.0))
        {
            *pending = None;
        }
    }
}

fn paths() -> Result<Paths, String> {
    Paths::from_env().ok_or_else(|| "同期の保存先が見つかりません".to_string())
}

fn forbidden(paths: &Paths) -> Vec<PathBuf> {
    let mut places = vec![paths.data_dir.clone(), paths.local_dir.clone()];
    places.extend(shared::install_dir());
    places
}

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

async fn forget_google_drive(paths: Paths) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || sync::forget(&paths))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

pub fn forget_unused_google_drive() {
    tauri::async_runtime::spawn_blocking(|| {
        let Ok(paths) = paths() else {
            return;
        };
        let forgotten = sync::forget_unused(&paths, || {
            let pending = pending_sign_in();
            shared::AppConfig::try_read()
                .is_ok_and(|config| config.dictionary_sync.drive_connection.is_empty())
                .then_some(pending)
        });
        if forgotten.is_err() {
            shared::log_error!("Failed to remove the unused Google Drive data");
        }
    });
}

#[tauri::command]
pub async fn choose_dictionary_sync_folder(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    let handle = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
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
        let base =
            folder::normalize_choice(&picked, &forbidden(&paths)).map_err(|e| e.to_string())?;
        folder::prepare(&base).map_err(|e| e.to_string())?;
        let chosen = base
            .to_str()
            .ok_or("このフォルダーの名前は使えません")?
            .to_string();
        cancel_sign_in();
        let current = shared::AppConfig::try_read()?.dictionary_sync;
        if current.folder != chosen || !current.drive_connection.is_empty() {
            store::forget_folder(&paths).map_err(|e| e.to_string())?;
        }
        let mut connected = false;
        save_sync_config(&handle.state::<AppState>(), |config| {
            connected = !config.drive_connection.is_empty();
            config.enable = true;
            config.folder = chosen.clone();
            config.drive_account.clear();
            config.drive_connection.clear();
            Ok(())
        })?;
        Ok::<_, String>(Some((chosen, paths, connected)))
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some((chosen, paths, connected)) = saved else {
        return Ok(None);
    };
    if connected && forget_google_drive(paths).await.is_err() {
        shared::log_error!("Failed to remove the Google Drive data");
    }
    app.state::<AppState>().notify_server_async().await;
    Ok(Some(chosen))
}

#[tauri::command]
pub fn google_drive_available() -> bool {
    auth::client_secret().is_some()
}

#[tauri::command]
pub fn google_drive_signing_in() -> bool {
    pending_sign_in().is_some()
}

#[tauri::command]
pub fn cancel_google_drive_sign_in() {
    cancel_sign_in();
}

fn sign_in(
    attempt: &auth::Attempt,
    secret: &str,
    cancelled: &AtomicBool,
) -> Result<Option<(String, String)>, Failure> {
    let Some(code) = attempt.wait(cancelled, auth::SIGN_IN_TIMEOUT)? else {
        return Ok(None);
    };
    let token = attempt.finish(&WinHttp, secret, &code)?;
    let account = Drive::new(Arc::new(WinHttp), secret, &token)
        .account()
        .unwrap_or_default();
    Ok(Some((token, account)))
}

#[tauri::command]
pub async fn connect_google_drive(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    const FAILED: &str =
        "Google にログインできませんでした。通信の状態を確かめて、もう一度お試しください。";
    let secret = auth::client_secret().ok_or("このビルドでは Google ドライブを使えません")?;
    let attempt = auth::Attempt::new().map_err(|_| FAILED.to_string())?;
    let current = SignIn::start();
    app.opener()
        .open_url(attempt.url(), None::<&str>)
        .map_err(|_| "ブラウザーを開けませんでした".to_string())?;
    let cancelled = current.0.clone();
    let signed_in =
        tauri::async_runtime::spawn_blocking(move || sign_in(&attempt, secret, &cancelled))
            .await
            .map_err(|e| e.to_string())?;
    {
        let pending = pending_sign_in();
        if !pending
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(pending, &current.0))
        {
            return Ok(false);
        }
        let Some((refresh_token, account)) = signed_in.map_err(|_| FAILED.to_string())? else {
            return Ok(false);
        };
        let connection = google_drive::random_text(16).map_err(|e| e.to_string())?;
        token::save_with(&paths()?, &refresh_token, || {
            save_sync_config(&state, |config| {
                config.enable = true;
                config.folder.clear();
                config.drive_account = account;
                config.drive_connection = connection;
                Ok(())
            })
        })
        .map_err(|_| "Google ドライブを使う許可を保存できませんでした".to_string())??;
    }
    state.notify_server_async().await;
    Ok(true)
}

#[tauri::command]
pub async fn refresh_google_drive_account(state: State<'_, AppState>) -> Result<bool, String> {
    let config = shared::AppConfig::try_read()?.dictionary_sync;
    let connection = config.drive_connection;
    if connection.is_empty() || !config.drive_account.is_empty() {
        return Ok(false);
    }
    let paths = paths()?;
    let Some((secret, refresh_token)) = auth::client_secret().zip(token::load(&paths)) else {
        return Ok(false);
    };
    let account = tauri::async_runtime::spawn_blocking(move || {
        Drive::new(Arc::new(WinHttp), secret, &refresh_token).account()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let _pending = pending_sign_in();
    let mut saved = false;
    save_sync_config(&state, |config| {
        if config.drive_connection == connection {
            config.drive_account = account;
            saved = true;
        }
        Ok(())
    })?;
    Ok(saved)
}

#[tauri::command]
pub async fn resume_dictionary_sync(state: State<'_, AppState>) -> Result<(), String> {
    cancel_sign_in();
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

#[tauri::command]
pub async fn stop_dictionary_sync(state: State<'_, AppState>) -> Result<bool, String> {
    let paths = paths()?;
    cancel_sign_in();
    let mut connected = false;
    save_sync_config(&state, |config| {
        connected = !config.drive_connection.is_empty();
        config.enable = false;
        config.drive_account.clear();
        config.drive_connection.clear();
        Ok(())
    })?;
    let forgotten = !connected || forget_google_drive(paths).await.is_ok();
    state.notify_server_async().await;
    Ok(forgotten)
}

#[tauri::command]
pub fn get_dictionary_sync_status() -> Result<Option<Status>, String> {
    Ok(status::read(&paths()?))
}

#[tauri::command]
pub async fn sync_dictionary_now(state: State<'_, AppState>) -> Result<(), String> {
    let paths = paths()?;
    let requested = store::now_millis();
    let ipc = state.ipc.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ipc.clone().update_config().map_err(|error| {
            shared::log_error!("Failed to ask the server to sync: {error}");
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
