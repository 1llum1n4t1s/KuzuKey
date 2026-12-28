//! server と ui が、自分のパイプで tonic を受け付ける部品（feature `pipe-server`）。

use futures_util::stream::{self, Stream};
use std::{ffi::c_void, pin::Pin, ptr::addr_of_mut, time::Duration};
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

#[allow(dead_code)]
struct UnsafeSecurityAttributes(SECURITY_ATTRIBUTES);

unsafe impl Send for UnsafeSecurityAttributes {}
unsafe impl Sync for UnsafeSecurityAttributes {}

pub struct TonicNamedPipeServer {
    inner: NamedPipeServer,
}

impl Connected for TonicNamedPipeServer {
    type ConnectInfo = ();

    fn connect_info(&self) -> Self::ConnectInfo {}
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
            connected.push((client, server));
        }
    }
}
