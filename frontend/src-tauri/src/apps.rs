//! 「入力モード」で選ぶアプリの一覧（開いているアプリと、スタートメニューのアプリ）。
//! 設定は exe の名前で照合するので（crates/server の settings）、同じ名前の exe は 1 つにまとめる。

use base64::Engine;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::ApplicationInstallationAndServicing::{
    MsiGetComponentPathW, MsiGetShortcutTargetW, INSTALLSTATE_LOCAL,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHGetFileInfoW, ShellLink, SHFILEINFOW, SHGFI_EXETYPE, SHGFI_FLAGS, SHGFI_ICON,
    SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, EnumChildWindows, EnumWindows, GetClassNameW, GetWindow,
    GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, DI_NORMAL,
    GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

const ICON_SIZE: i32 = 32;

#[derive(serde::Serialize)]
pub struct AppEntry {
    /// exe の名前（設定に書く値）。
    app: String,
    name: String,
    /// アイコンの PNG（data URL）。取り出せなければ `None`。
    icon: Option<String>,
    running: bool,
}

/// このスレッドで COM を使う間だけ持つ。
struct Com(bool);

impl Com {
    fn start() -> Self {
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// 選べるアプリ。開いているものを先に、それぞれ名前の順に並べる。時間がかかるので、画面のスレッドで呼ばない。
pub fn list() -> Vec<AppEntry> {
    let _com = Com::start();
    let mut found: HashMap<String, (PathBuf, String, bool)> = HashMap::new();
    for (path, name) in start_menu_apps() {
        if let Some(app) = exe_name(&path) {
            found
                .entry(app.to_lowercase())
                .or_insert((path, name, false));
        }
    }
    for path in running_apps() {
        let Some(app) = exe_name(&path) else {
            continue;
        };
        let name = found
            .remove(&app.to_lowercase())
            .map_or_else(|| display_name(&path), |(_, name, _)| name);
        found.insert(app.to_lowercase(), (path, name, true));
    }
    // 設定アプリ自身は、選ぶ相手にならない
    if let Some(own) = std::env::current_exe()
        .ok()
        .and_then(|path| exe_name(&path))
    {
        found.remove(&own.to_lowercase());
    }
    let mut apps: Vec<_> = found
        .into_values()
        .filter_map(|(path, name, running)| entry(&path, name, running))
        .collect();
    apps.sort_by_key(|app| (!app.running, app.name.to_lowercase()));
    apps
}

/// ファイルとして選んだ exe。
pub fn from_file(path: &Path) -> Option<AppEntry> {
    let _com = Com::start();
    entry(path, display_name(path), false)
}

fn entry(path: &Path, name: String, running: bool) -> Option<AppEntry> {
    Some(AppEntry {
        app: exe_name(path)?,
        name,
        icon: icon(path),
        running,
    })
}

fn exe_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    name.to_lowercase()
        .ends_with(".exe")
        .then(|| name.to_string())
}

/// exe の説明（「Google Chrome」など）。無ければファイル名。
fn display_name(path: &Path) -> String {
    file_description(path).unwrap_or_else(|| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    })
}

fn file_description(path: &Path) -> Option<String> {
    let path = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()) }.ok()?;
    let query = |key: PCWSTR| {
        let mut value = std::ptr::null_mut();
        let mut length = 0u32;
        let found = unsafe { VerQueryValueW(data.as_ptr().cast(), key, &mut value, &mut length) };
        (found.as_bool() && !value.is_null() && length > 0).then_some((value, length as usize))
    };
    // 言語とコードページの組。長さはバイト数
    let (languages, bytes) = query(w!("\\VarFileInfo\\Translation"))?;
    if bytes < 4 {
        return None;
    }
    let [language, codepage] = unsafe { languages.cast::<[u16; 2]>().read_unaligned() };
    let key = HSTRING::from(format!(
        "\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription"
    ));
    let (text, length) = query(PCWSTR(key.as_ptr()))?;
    let text = unsafe { std::slice::from_raw_parts(text.cast::<u16>(), length) };
    let text = from_wide(text).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn from_wide(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// 窓を開いているアプリの exe。
fn running_apps() -> Vec<PathBuf> {
    unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut Vec<PathBuf>) };
        if is_app_window(window) {
            found.extend(window_exe(window));
        }
        TRUE
    }
    let mut found: Vec<PathBuf> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut found as isize)) };
    found
}

/// タスクバーに並ぶような窓か。
fn is_app_window(window: HWND) -> bool {
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        IsWindowVisible(window).as_bool()
            && cloaked == 0
            && GetWindowTextLengthW(window) > 0
            && !GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
            && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            && class_name(window) != "Progman"
    }
}

fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    from_wide(&buffer[..length.max(0) as usize])
}

/// 窓で文字を受け取るプロセスの exe。
fn window_exe(window: HWND) -> Option<PathBuf> {
    match class_name(window).as_str() {
        // コンソールの窓の持ち主は中のプログラム（cmd.exe など）と報告されるが、IME が動くのは conhost
        "ConsoleWindowClass" => {
            Some(PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\conhost.exe"))
        }
        // ストアのアプリの枠は ApplicationFrameHost が持ち、中身の窓がアプリのもの
        "ApplicationFrameWindow" => process_exe(core_window(window)?),
        _ => process_exe(window),
    }
}

fn core_window(frame: HWND) -> Option<HWND> {
    unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
        if class_name(window) != "Windows.UI.Core.CoreWindow" {
            return TRUE;
        }
        unsafe { *(found.0 as *mut Option<HWND>) = Some(window) };
        BOOL(0)
    }
    let mut found: Option<HWND> = None;
    let _ = unsafe { EnumChildWindows(Some(frame), Some(find), LPARAM(&raw mut found as isize)) };
    found
}

fn process_exe(window: HWND) -> Option<PathBuf> {
    let mut id = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    let read = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    read.ok()?;
    Some(PathBuf::from(from_wide(&buffer[..length as usize])))
}

/// スタートメニューのショートカットが指すアプリの exe と、ショートカットの名前。
fn start_menu_apps() -> Vec<(PathBuf, String)> {
    let mut links = Vec::new();
    for root in ["ProgramData", "APPDATA"] {
        if let Some(root) = std::env::var_os(root) {
            let programs = Path::new(&root).join(r"Microsoft\Windows\Start Menu\Programs");
            collect_links(&programs, 0, &mut links);
        }
    }
    links.sort();
    links
        .into_iter()
        .filter_map(|link| {
            let name = link.file_stem()?.to_str()?.to_string();
            let (target, arguments) = read_link(&link)?;
            let exe = link_exe(&target, &arguments)?;
            let usable = !is_uninstaller(&exe, &name) && exe.is_file() && has_window(&exe);
            usable.then_some((exe, name))
        })
        .collect()
}

fn collect_links(folder: &Path, depth: usize, links: &mut Vec<PathBuf>) {
    for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = item.path();
        // file_type はリンクをたどらないので、輪になったフォルダーにも入らない
        if item.file_type().is_ok_and(|kind| kind.is_dir()) {
            if depth < 4 {
                collect_links(&path, depth + 1, links);
            }
        } else if path
            .extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("lnk"))
        {
            links.push(path);
        }
    }
}

fn read_link(path: &Path) -> Option<(String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut arguments = [0u16; 1024];
        link.GetArguments(&mut arguments).ok()?;
        let target = installed_target(path).unwrap_or_else(|| from_wide(&target));
        Some((target, from_wide(&arguments)))
    }
}

/// Windows Installer のショートカットが指す本体。そのようなショートカットは、対象にアイコン用のファイルを返す。
/// 普通のショートカットと、本体が入っていないときは `None`（導入は始めない）。
fn installed_target(link: &Path) -> Option<String> {
    let mut product = [0u16; 39];
    let mut feature = [0u16; 39];
    let mut component = [0u16; 39];
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    let state = unsafe {
        let found = MsiGetShortcutTargetW(
            &HSTRING::from(link),
            Some(PWSTR(product.as_mut_ptr())),
            Some(PWSTR(feature.as_mut_ptr())),
            Some(PWSTR(component.as_mut_ptr())),
        );
        if found != 0 {
            return None;
        }
        MsiGetComponentPathW(
            PCWSTR(product.as_ptr()),
            PCWSTR(component.as_ptr()),
            Some(PWSTR(path.as_mut_ptr())),
            Some(&mut length),
        )
    };
    (state == INSTALLSTATE_LOCAL).then(|| from_wide(&path))
}

/// ショートカットで動くアプリの exe。引数つき（文書やウェブアプリを開くものなど）は、別のアプリの名前で
/// 並んでしまうので使わない。Squirrel で入れたアプリ（Discord など）は、起動役の引数にある本体を使う。
fn link_exe(target: &str, arguments: &str) -> Option<PathBuf> {
    // つながらない共有フォルダーを待たない
    if target.starts_with(r"\\") {
        return None;
    }
    let target = Path::new(target);
    let name = exe_name(target)?;
    let arguments = arguments.trim();
    if arguments.is_empty() {
        return Some(target.to_path_buf());
    }
    if !name.eq_ignore_ascii_case("update.exe") {
        return None;
    }
    newest_squirrel_app(target.parent()?, process_start_app(arguments)?)
}

/// `--processStart` の後の exe の名前。空白を含む名前は `"` で囲まれている。
fn process_start_app(arguments: &str) -> Option<&str> {
    let rest = arguments.strip_prefix("--processStart")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map(|(app, _)| app),
        None => rest.split_whitespace().next(),
    }
}

/// `app-1.2.3` の形のフォルダーのうち、最後に入れたものの中の `app`。
fn newest_squirrel_app(folder: &Path, app: &str) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|item| item.file_name().to_string_lossy().starts_with("app-"))
        .map(|item| item.path().join(app))
        .filter(|exe| exe.is_file())
        .max_by_key(|exe| exe.metadata().and_then(|data| data.modified()).ok())
}

fn is_uninstaller(exe: &Path, name: &str) -> bool {
    let file = exe
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let name = name.to_lowercase();
    file.contains("unins") || name.contains("uninstall") || name.contains("アンインストール")
}

/// 窓を持つ種類の exe か（コンソールのプログラムは、名前を選んでも IME の動くプロセスと合わない）。
fn has_window(exe: &Path) -> bool {
    let kind = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(exe),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
            0,
            SHGFI_EXETYPE,
        )
    };
    // 上位の 16 ビットは、窓を持つ exe のときだけ 0 でない
    kind >> 16 != 0
}

fn icon(path: &Path) -> Option<String> {
    let mut info = SHFILEINFOW::default();
    let found = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_FLAGS(SHGFI_ICON.0 | SHGFI_LARGEICON.0),
        )
    };
    if found == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let mut pixels = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
    let drawn = unsafe {
        let dc = CreateCompatibleDC(None);
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ICON_SIZE,
                biHeight: -ICON_SIZE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let drawn = match CreateDIBSection(Some(dc), &header, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bitmap) => {
                let old = SelectObject(dc, bitmap.into());
                let drawn = DrawIconEx(
                    dc, 0, 0, info.hIcon, ICON_SIZE, ICON_SIZE, 0, None, DI_NORMAL,
                )
                .is_ok();
                let _ = GdiFlush();
                let size = pixels.len();
                pixels.copy_from_slice(std::slice::from_raw_parts(bits.cast(), size));
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                drawn
            }
            Err(_) => false,
        };
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(info.hIcon);
        drawn
    };
    if !drawn {
        return None;
    }
    to_rgba(&mut pixels);
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, ICON_SIZE as u32, ICON_SIZE as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&file);
    Some(format!("data:image/png;base64,{encoded}"))
}

/// GDI の画素（BGRA。色は透明度を掛けた値）を、PNG の画素（RGBA）にする。
fn to_rgba(pixels: &mut [u8]) {
    // 透明度を持たない古いアイコンは、透明度がすべて 0 のまま描かれる
    let opaque = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = if pixel[..3] == [0, 0, 0] { 0 } else { 255 };
        } else if pixel[3] > 0 {
            let alpha = u32::from(pixel[3]);
            for color in &mut pixel[..3] {
                *color = (u32::from(*color) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_to_the_app_that_receives_the_text() {
        let folder = std::env::temp_dir().join(format!("kuzukey-apps-{}", std::process::id()));
        let app = folder.join("app-1.0.0").join("Discord.exe");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "").unwrap();
        let update = folder.join("Update.exe");
        let update = update.to_str().unwrap();
        let squirrel = link_exe(update, "--processStart Discord.exe");
        let missing = link_exe(update, "--processStart Other.exe");
        let spaced = app.with_file_name("My App.exe");
        std::fs::write(&spaced, "").unwrap();
        let quoted = link_exe(
            update,
            r#"--processStart "My App.exe" --process-start-args "--a b""#,
        );
        let followed = link_exe(
            update,
            "--processStart Discord.exe --process-start-args --x",
        );
        let unclosed = link_exe(update, r#"--processStart "Discord.exe"#);
        let other_option = link_exe(update, "--process-start-args Discord.exe");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(squirrel.as_ref(), Some(&app));
        assert_eq!(missing, None);
        assert_eq!(quoted, Some(spaced));
        assert_eq!(followed, Some(app));
        assert_eq!(unclosed, None);
        assert_eq!(other_option, None);

        assert_eq!(
            link_exe(r"C:\Apps\Code.exe", ""),
            Some(PathBuf::from(r"C:\Apps\Code.exe"))
        );
        assert_eq!(link_exe(r"C:\Apps\chrome_proxy.exe", "--app-id=x"), None);
        assert_eq!(link_exe(r"C:\Apps\readme.txt", ""), None);
        assert_eq!(link_exe(r"\\server\share\app.exe", ""), None);
    }

    #[test]
    fn icon_colors_are_restored() {
        let mut pixels = [10, 20, 30, 128, 0, 0, 0, 0];
        to_rgba(&mut pixels);
        assert_eq!(pixels, [59, 39, 19, 128, 0, 0, 0, 0]);
        let mut masked = [1, 2, 3, 0, 0, 0, 0, 0];
        to_rgba(&mut masked);
        assert_eq!(masked, [3, 2, 1, 255, 0, 0, 0, 0]);
    }
}
