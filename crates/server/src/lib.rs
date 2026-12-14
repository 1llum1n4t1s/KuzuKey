pub mod candidate;
pub mod clauses;
pub mod engine;
pub mod service;
pub mod settings;
pub mod settings_app;
pub mod typo;
pub mod user_words;

use async_stream::stream;
use futures_core::stream::Stream;
use std::{ffi::c_void, pin::Pin, ptr::addr_of_mut};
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
        let setup = shared::pipe::session_id()
            .and_then(|session| Ok((shared::pipe::path(base, session), security_attributes()?)));

        // SAFETY: security_attributes は stream が持ち、パイプを作る呼び出しの間生きている。
        unsafe {
            stream! {
                let (name, mut security_attributes) = setup.inspect_err(report)?;
                let mut server = ServerOptions::new()
                    .first_pipe_instance(true)
                    .create_with_security_attributes_raw(
                        &name,
                        addr_of_mut!(security_attributes) as *mut c_void
                    )
                    .inspect_err(report)?;

                loop {
                    server.connect().await.inspect_err(report)?;

                    let client = TonicNamedPipeServer {
                        inner: server,
                    };

                    yield Ok(client);

                    server = ServerOptions::new()
                        .create_with_security_attributes_raw(
                            &name,
                            addr_of_mut!(security_attributes) as *mut c_void
                        )
                        .inspect_err(report)?;
                }
            }
        }
    }
}

/// パイプを作れない理由を出す。tonic は stream のエラーを捨てて serve を正常終了させる。
fn report(error: &io::Error) {
    eprintln!("named pipe: {error}");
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
