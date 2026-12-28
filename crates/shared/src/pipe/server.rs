//! server と ui が、自分のパイプで tonic を受け付ける部品（feature `pipe-server`）。

use futures_util::stream::{self, Stream};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    ffi::c_void,
    ffi::OsString,
    path::PathBuf,
    pin::Pin,
    ptr::{addr_of_mut, null_mut},
    time::Duration,
};
use tokio::{
    io::{self, AsyncRead, AsyncWrite},
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
};
use tonic::transport::server::Connected;
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::{LocalFree, HANDLE, HLOCAL},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION,
            },
            GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_USER,
        },
    },
};

use windows_sys::Win32::Security as sys;
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows_sys::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

#[allow(dead_code)]
struct UnsafeSecurityAttributes(SECURITY_ATTRIBUTES);

unsafe impl Send for UnsafeSecurityAttributes {}
unsafe impl Sync for UnsafeSecurityAttributes {}

pub struct TonicNamedPipeServer {
    inner: NamedPipeServer,
}

/// パイプにつないだプロセス。要求の `extensions` から取り出せる。
#[derive(Debug, Clone, Copy)]
pub struct Caller {
    process: u32,
}

impl Caller {
    pub fn new(process: u32) -> Self {
        Self { process }
    }

    /// 動いている exe のパス。
    ///
    /// # Errors
    /// 終わったプロセスと、調べる権限の無いプロセス。
    pub fn executable(self) -> io::Result<PathBuf> {
        // `\\?\` を付けずに返るパスの上限
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        let process = self.open()?;
        // SAFETY: ハンドルは process が持っている間有効。書き込み先の大きさを渡している。
        unsafe {
            if QueryFullProcessImageNameW(
                process.as_raw_handle(),
                PROCESS_NAME_WIN32,
                path.as_mut_ptr(),
                &mut length,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        path.truncate(length as usize);
        Ok(OsString::from_wide(&path).into())
    }

    /// AppContainer の中か、整合性が中より低いプロセスか。
    ///
    /// # Errors
    /// 終わったプロセスと、調べる権限の無いプロセス（昇格したものなど）。
    pub fn is_low_privileged(self) -> io::Result<bool> {
        let process = self.open()?;
        let mut token = null_mut();
        // SAFETY: ハンドルは process が持っている間有効で、開けたトークンは OwnedHandle が閉じる。
        let token = unsafe {
            if OpenProcessToken(process.as_raw_handle(), sys::TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(token)
        };
        token_is_low_privileged(&token)
    }

    fn open(self) -> io::Result<OwnedHandle> {
        // SAFETY: 開けたハンドルは OwnedHandle が閉じる。
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, self.process);
            if process.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(OwnedHandle::from_raw_handle(process))
        }
    }
}

fn token_is_low_privileged(token: &OwnedHandle) -> io::Result<bool> {
    const MEDIUM_INTEGRITY: u32 = 0x2000;
    let token = token.as_raw_handle();
    let mut in_container = 0u32;
    // TOKEN_MANDATORY_LABEL と、その後ろに続く SID が入る大きさ
    let mut label = [0usize; 16];
    let mut length = 0;
    // SAFETY: ハンドルは token が持っている間有効で、書き込み先の大きさを渡している。label は
    // ポインターの境界にそろい、成功したときは正しい SID を指す。
    unsafe {
        if sys::GetTokenInformation(
            token,
            sys::TokenIsAppContainer,
            (&raw mut in_container).cast(),
            size_of::<u32>() as u32,
            &mut length,
        ) == 0
            || sys::GetTokenInformation(
                token,
                sys::TokenIntegrityLevel,
                label.as_mut_ptr().cast(),
                size_of_val(&label) as u32,
                &mut length,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sid = (*label.as_ptr().cast::<sys::TOKEN_MANDATORY_LABEL>())
            .Label
            .Sid;
        let last = u32::from(*sys::GetSidSubAuthorityCount(sid)) - 1;
        Ok(in_container != 0 || *sys::GetSidSubAuthority(sid, last) < MEDIUM_INTEGRITY)
    }
}

impl Connected for TonicNamedPipeServer {
    /// 分からなければ `None`
    type ConnectInfo = Option<Caller>;

    fn connect_info(&self) -> Self::ConnectInfo {
        let mut process = 0;
        // SAFETY: ハンドルは inner が持っている間有効で、出力は自分の変数。
        let found =
            unsafe { GetNamedPipeClientProcessId(self.inner.as_raw_handle(), &mut process) };
        (found != 0).then(|| Caller::new(process))
    }
}

impl AsyncRead for TonicNamedPipeServer {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for TonicNamedPipeServer {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<Result<usize, std::io::Error>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl TonicNamedPipeServer {
    /// `base` に自分のセッションの番号を付けた名前でパイプを作る（`shared::pipe`）。
    pub fn new(base: &str) -> impl Stream<Item = io::Result<TonicNamedPipeServer>> {
        let setup = super::session_id().and_then(|session| {
            Ok(Instances {
                name: super::path(base, session),
                security_attributes: security_attributes()?,
            })
        });
        accept(setup)
    }
}

/// 受け付けに使うパイプのインスタンスの作成と接続待ち。
trait Listener {
    type Instance;
    type Client;

    fn create(&mut self, first: bool) -> io::Result<Self::Instance>;
    async fn connect(&mut self, instance: &Self::Instance) -> io::Result<()>;
    fn client(instance: Self::Instance) -> Self::Client;
}

struct Instances {
    name: String,
    /// stream が持つので、パイプを作る呼び出しの間生きている
    security_attributes: UnsafeSecurityAttributes,
}

impl Listener for Instances {
    type Instance = NamedPipeServer;
    type Client = TonicNamedPipeServer;

    fn create(&mut self, first: bool) -> io::Result<NamedPipeServer> {
        // SAFETY: ポインターは self が持つ SECURITY_ATTRIBUTES を指し、呼び出しの間生きている。
        unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .create_with_security_attributes_raw(
                    &self.name,
                    addr_of_mut!(self.security_attributes) as *mut c_void,
                )
        }
    }

    async fn connect(&mut self, instance: &NamedPipeServer) -> io::Result<()> {
        instance.connect().await
    }

    fn client(inner: NamedPipeServer) -> TonicNamedPipeServer {
        TonicNamedPipeServer { inner }
    }
}

/// 次のインスタンスを作れないときと接続待ちに失敗したときに、やり直すまで待つ時間
const RETRY_DELAY: Duration = Duration::from_millis(150);

/// 受け付けの状態。最初に stream を進めるまで、パイプは作らない。
enum Accepting<L: Listener> {
    Setup(io::Result<L>),
    Listening {
        listener: L,
        instance: L::Instance,
        /// 失敗が続いている間は、理由を 1 回だけ出す
        failing: bool,
    },
}

/// 接続を受け付け続ける。tonic は stream のエラーを捨てて serve を正常終了させるので、
/// エラーで終えるのは、用意の失敗と最初のインスタンスを作れないときだけにする。
fn accept<L: Listener>(setup: io::Result<L>) -> impl Stream<Item = io::Result<L::Client>> {
    stream::try_unfold(Accepting::Setup(setup), |state| async move {
        let (mut listener, mut instance, mut failing) = match state {
            Accepting::Setup(setup) => {
                let mut listener = setup.inspect_err(report)?;
                let instance = listener.create(true).inspect_err(report)?;
                (listener, instance, false)
            }
            Accepting::Listening {
                listener,
                instance,
                failing,
            } => (listener, instance, failing),
        };

        loop {
            let connected = listener.connect(&instance).await;
            match &connected {
                Ok(()) => failing = false,
                Err(error) => report_once(&mut failing, error),
            }

            // 次のインスタンスを作ってから今のものを手放し、パイプの名前を空けない
            let next = loop {
                match listener.create(false) {
                    Ok(next) => break next,
                    Err(error) => report_once(&mut failing, &error),
                }
                tokio::time::sleep(RETRY_DELAY).await;
            };

            let current = std::mem::replace(&mut instance, next);
            if connected.is_ok() {
                let state = Accepting::Listening {
                    listener,
                    instance,
                    failing,
                };
                return Ok(Some((L::client(current), state)));
            }
            // 失敗が続いても、CPU を使い続けない
            tokio::time::sleep(RETRY_DELAY).await;
        }
    })
}

fn report_once(failing: &mut bool, error: &io::Error) {
    if !std::mem::replace(failing, true) {
        report(error);
    }
}

/// パイプを作れない理由を出す。tonic は stream のエラーを捨てて serve を正常終了させる。
fn report(error: &io::Error) {
    crate::log_error!("named pipe: {error}");
}

/// サンドボックス内のアプリからも接続できる権利の指定。
/// see https://nathancorvussolis.blogspot.com/2018/05/windows-ime-security.html
///
/// 全権は、このプロセスの利用者・SYSTEM・管理者だけに与える。AppContainer と制限トークンには接続に要る権利だけを
/// 与え（0x12008b = 読み取りと書き込み）、パイプの追加作成（他のアプリの接続の横取り）を許さない。
fn security_attributes() -> io::Result<UnsafeSecurityAttributes> {
    let sddl = format!(
        "D:(A;;GA;;;{})(A;;0x12008b;;;AC)(A;;0x12008b;;;RC)(A;;GA;;;SY)(A;;GA;;;BA)S:(ML;;NW;;;LW)",
        user_sid()?
    );
    let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut security_descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: sddl は NUL 終端。返る記述子は、パイプを作り続けるのでプロセスの終了まで解放しない。
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION,
            &mut security_descriptor,
            None,
        )?;
    }
    Ok(UnsafeSecurityAttributes(SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security_descriptor.0,
        bInheritHandle: false.into(),
    }))
}

/// このプロセスの利用者の SID（文字列）。
fn user_sid() -> io::Result<String> {
    // 現在のトークンの擬似ハンドル（GetCurrentProcessToken）
    let token = HANDLE(-4isize as _);
    // TOKEN_USER と SID が入る大きさ。u64 で境界をそろえる
    let mut buffer = [0u64; 32];
    let mut size = 0u32;
    // SAFETY: buffer の大きさを渡し、成功したら先頭は TOKEN_USER。文字列は LocalFree で解放する。
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            std::mem::size_of_val(&buffer) as u32,
            &mut size,
        )?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = text.to_string().map_err(io::Error::other);
        LocalFree(Some(HLOCAL(text.0.cast())));
        sid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::future::poll_fn;

    /// 決めた順に接続と作成を失敗させる偽のパイプ。インスタンスは作った順の番号。
    struct Fake {
        connects: VecDeque<bool>,
        creates: VecDeque<bool>,
        created: u32,
    }

    impl Listener for Fake {
        type Instance = u32;
        type Client = u32;

        fn create(&mut self, _first: bool) -> io::Result<u32> {
            if !self.creates.pop_front().unwrap_or(true) {
                return Err(io::Error::other("create"));
            }
            self.created += 1;
            Ok(self.created)
        }

        async fn connect(&mut self, _instance: &u32) -> io::Result<()> {
            match self.connects.pop_front() {
                Some(true) => Ok(()),
                Some(false) => Err(io::Error::other("connect")),
                None => std::future::pending().await,
            }
        }

        fn client(instance: u32) -> u32 {
            instance
        }
    }

    async fn next<S: Stream>(stream: Pin<&mut S>) -> Option<S::Item> {
        let mut stream = stream;
        tokio::time::timeout(
            Duration::from_secs(5),
            poll_fn(|cx| stream.as_mut().poll_next(cx)),
        )
        .await
        .expect("the stream did not yield")
    }

    #[tokio::test]
    async fn keeps_accepting_after_a_failed_connect_and_create() {
        let stream = accept(Ok(Fake {
            connects: [true, false, true, true].into(),
            // 最初の作成の後、2 回目の作成だけが失敗する
            creates: [true, false].into(),
            created: 0,
        }));
        let mut stream = std::pin::pin!(stream);
        for expected in [1, 3, 4] {
            let client = next(stream.as_mut()).await;
            assert_eq!(client.unwrap().unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn ends_when_the_first_instance_cannot_be_created() {
        let stream = accept(Ok(Fake {
            connects: VecDeque::new(),
            creates: [false].into(),
            created: 0,
        }));
        let mut stream = std::pin::pin!(stream);
        assert!(next(stream.as_mut()).await.unwrap().is_err());
        assert!(next(stream.as_mut()).await.is_none());
    }

    #[tokio::test]
    async fn accepts_three_clients_in_a_row() {
        let base = format!("kuzukey_test_accept_{}", std::process::id());
        let stream = TonicNamedPipeServer::new(&base);
        let mut stream = std::pin::pin!(stream);
        // 最初の poll で 1 つ目のインスタンスができる
        let pending = poll_fn(|cx| std::task::Poll::Ready(stream.as_mut().poll_next(cx))).await;
        assert!(pending.is_pending());

        let mut connected = Vec::new();
        for _ in 0..3 {
            let client = super::super::open(&base).unwrap();
            let server = next(stream.as_mut()).await.unwrap().unwrap();
            let caller = server.connect_info().unwrap();
            assert_eq!(
                caller.executable().unwrap(),
                std::env::current_exe().unwrap()
            );
            connected.push((client, server));
        }
    }
}
