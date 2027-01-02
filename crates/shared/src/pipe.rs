use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{GENERIC_READ, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenSessionId};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, FILE_WRITE_DATA, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerSessionId;

#[cfg(feature = "pipe-client")]
pub async fn connect(
    base: &str,
) -> io::Result<hyper_util::rt::TokioIo<tokio::net::windows::named_pipe::NamedPipeClient>> {
    use std::os::windows::io::IntoRawHandle;
    use std::time::{Duration, Instant};
    use tokio::net::windows::named_pipe::NamedPipeClient;
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

    const BUSY_LIMIT: Duration = Duration::from_secs(1);

    let started = Instant::now();
    let pipe = loop {
        match open(base) {
            Ok(pipe) => break pipe,
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && started.elapsed() < BUSY_LIMIT => {}
            Err(e) => return Err(e),
        }

        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    // SAFETY: open は overlapped のハンドルを返し、所有権をここで渡す。
    let client = unsafe { NamedPipeClient::from_raw_handle(pipe.into_raw_handle()) }?;

    Ok(hyper_util::rt::TokioIo::new(client))
}

#[cfg(feature = "pipe-server")]
mod server;
#[cfg(feature = "pipe-server")]
pub use server::{Caller, TonicNamedPipeServer};

pub const SERVER: &str = "kuzukey_server";
pub const UI: &str = "kuzukey_ui";

pub fn path(base: &str, session: u32) -> String {
    format!(r"\\.\pipe\{base}_{session}")
}

pub fn session_id() -> io::Result<u32> {
    let token = -4isize as HANDLE;
    let mut session = 0u32;
    let mut size = 0u32;
    // SAFETY: 出力は自分の変数で、大きさも渡している。
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenSessionId,
            (&mut session as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(session)
}

pub fn open(base: &str) -> io::Result<File> {
    let session = session_id()?;
    let pipe = OpenOptions::new()
        .access_mode(GENERIC_READ | FILE_WRITE_DATA)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OVERLAPPED)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(path(base, session))?;
    let mut server = 0u32;
    // SAFETY: ハンドルは pipe が持っている間有効で、出力は自分の変数。
    if unsafe { GetNamedPipeServerSessionId(pipe.as_raw_handle(), &mut server) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if server != session {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(pipe)
}

#[cfg(all(test, feature = "pipe-client", feature = "pipe-server"))]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

    #[tokio::test]
    async fn connect_gives_up_while_the_pipe_stays_busy() {
        let base = format!("kuzukey_test_busy_{}", std::process::id());
        let name = path(&base, session_id().unwrap());
        let _server = ServerOptions::new().max_instances(1).create(&name).unwrap();
        let _first = open(&base).unwrap();

        let result = tokio::time::timeout(Duration::from_secs(5), connect(&base)).await;
        let error = result.expect("connect did not return").err().unwrap();
        assert_eq!(error.raw_os_error(), Some(ERROR_PIPE_BUSY as i32));
    }
}
