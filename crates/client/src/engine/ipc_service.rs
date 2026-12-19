use anyhow::Result;
use shared::pipe::connect;
use shared::proto::{
    kuzukey_service_client::KuzukeyServiceClient, window_service_client::WindowServiceClient,
};
use std::{
    error::Error as _,
    sync::Arc,
    time::{Duration, Instant},
};
use tonic::transport::Endpoint;
use tower::service_fn;

use super::{input_mode::InputMode, settings, state::IMEState};

/// server と ui の両方につなぐのを待つ時間
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
/// つながらなかったときに、次に試すまでの時間
const RETRY_INTERVAL: Duration = Duration::from_secs(2);

// connect to kkc server
#[derive(Debug, Clone)]
pub struct IPCService {
    // kkc server client
    kuzukey_client: KuzukeyServiceClient<tonic::transport::channel::Channel>,
    // candidate window server client
    window_client: WindowServiceClient<tonic::transport::channel::Channel>,
    runtime: Arc<tokio::runtime::Runtime>,
}

#[derive(Debug, Clone, Default)]
pub struct Candidates {
    pub texts: Vec<String>,
    pub sub_texts: Vec<String>,
    pub hiragana: String,
    pub corresponding_count: Vec<i32>,
    /// 学習で覚えた語を含むか（texts と同じ順）
    pub learned: Vec<bool>,
    /// 各候補が表す読み（texts と同じ順。ひらがな。分からなければ空）
    pub readings: Vec<String>,
    /// 校正支援が足した候補の説明（texts と同じ順。無ければ空）
    pub notes: Vec<String>,
    /// カーソルより後の読み。空ならカーソルは末尾
    pub after_cursor: String,
    /// 打った文字
    pub input: String,
    /// 先頭の何件が予測か
    pub prediction_count: usize,
}

impl Candidates {
    /// 入力中に表示する候補（予測のすぐ後）の位置。予測しか無ければ 0。
    pub fn live_index(&self) -> usize {
        if self.prediction_count < self.texts.len() {
            self.prediction_count
        } else {
            0
        }
    }

    /// 文節変換の応答の候補へ詰め替える（先頭の候補以外に続きは無い）。
    pub fn set_clause_candidates(
        &mut self,
        texts: Vec<String>,
        learned: Vec<bool>,
        notes: Vec<String>,
        reading: &str,
    ) {
        self.sub_texts = vec![String::new(); texts.len()];
        self.corresponding_count = vec![0; texts.len()];
        self.readings = vec![reading.to_string(); texts.len()];
        self.learned = learned;
        self.notes = notes;
        self.texts = texts;
        self.prediction_count = 0;
    }
}

pub fn candidates_from(
    composing_text: Option<shared::proto::ComposingText>,
) -> anyhow::Result<Candidates> {
    let Some(composing_text) = composing_text else {
        anyhow::bail!("composing_text is None");
    };
    let suggestions = &composing_text.suggestions;
    Ok(Candidates {
        texts: suggestions.iter().map(|s| s.text.clone()).collect(),
        sub_texts: suggestions.iter().map(|s| s.subtext.clone()).collect(),
        corresponding_count: suggestions.iter().map(|s| s.corresponding_count).collect(),
        learned: suggestions.iter().map(|s| s.learned).collect(),
        readings: suggestions.iter().map(|s| s.reading.clone()).collect(),
        notes: suggestions.iter().map(|s| s.note.clone()).collect(),
        hiragana: composing_text.hiragana,
        after_cursor: composing_text.after_cursor,
        input: composing_text.input,
        prediction_count: usize::try_from(composing_text.prediction_count).unwrap_or(0),
    })
}

/// RPC の失敗が、server・ui とのつながりが切れたことによるものか。
///
/// つながりの失敗は、`Status` の `source` に tonic の通信のエラー（`transport::Error`）を持つ。
/// つながっている間に切れたときは `Unknown`、つなぎ直しに失敗したときは `Unavailable` で返る。
/// server が返したエラー（`source` が無い `Status`）や、こちらの待ち時間切れは、アプリケーションの失敗なので含めない。
pub fn is_disconnected(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.is::<tonic::transport::Error>()
            || cause.downcast_ref::<tonic::Status>().is_some_and(|status| {
                status.code() == tonic::Code::Unavailable && status.source().is_some()
            })
    })
}

impl IPCService {
    pub fn new() -> Result<Self> {
        // この DLL は全アプリに読み込まれるので、ワーカーは 1 つにする。
        // current_thread にすると、server の再起動後の最初の呼び出しが失敗する
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;

        let server = Endpoint::try_from("http://[::]:50051")?;
        let ui = Endpoint::try_from("http://[::]:50052")?;
        // timeout() は runtime の中で作らないと panic するので、async の中で呼ぶ
        let (server_channel, ui_channel) = runtime.block_on(async {
            tokio::time::timeout(CONNECT_TIMEOUT, async {
                let server = server
                    .connect_with_connector(service_fn(|_| connect(shared::pipe::SERVER)))
                    .await?;
                let ui = ui
                    .connect_with_connector(service_fn(|_| connect(shared::pipe::UI)))
                    .await?;
                Ok::<_, tonic::transport::Error>((server, ui))
            })
            .await
        })??;

        let kuzukey_client = KuzukeyServiceClient::new(server_channel);
        let window_client = WindowServiceClient::new(ui_channel);
        tracing::debug!("Connected to server: {:?}", kuzukey_client);

        Ok(Self {
            kuzukey_client,
            window_client,
            runtime: Arc::new(runtime),
        })
    }

    /// つないであれば複製を返す。まだなら、前の試行から時間が経ったときだけつなぎ直す。
    pub fn connected() -> Option<Self> {
        // IMEState は try_lock なので、接続の間は持たない
        {
            let mut state = IMEState::get().ok()?;
            if let Some(ipc_service) = &state.ipc_service {
                return Some(ipc_service.clone());
            }
            if !state.retry.begin(Instant::now(), RETRY_INTERVAL) {
                return None;
            }
        }
        match Self::new() {
            Ok(ipc_service) => ipc_service.keep(false),
            Err(error) => {
                tracing::debug!("Failed to connect to the server: {error:?}");
                None
            }
        }
    }

    /// 間隔に関係なくつなぎ直す（Activate 用）。失敗したら、今の接続を残す。
    pub fn reconnect() {
        if let Ok(mut state) = IMEState::get() {
            state.retry.reset();
            state.retry.begin(Instant::now(), RETRY_INTERVAL);
        }
        match Self::new() {
            Ok(ipc_service) => {
                ipc_service.keep(true);
            }
            Err(error) => tracing::error!("Failed to initialize IPC service: {error:?}"),
        }
    }

    /// 保存した接続を捨てる。次のキーからは、`connected()` の間隔でつなぎ直す（その間のキーはアプリに通す）。
    pub fn discard() {
        let previous = {
            let Ok(mut state) = IMEState::get() else {
                return;
            };
            // 捨てた直後のキーで、すぐにはつなぎ直さない
            state.retry.reset();
            state.retry.begin(Instant::now(), RETRY_INTERVAL);
            state.ipc_service.take()
        };
        // runtime の停止を待つことがあるので、ロックの外で手放す
        drop(previous);
    }

    /// つないだ直後の処理をして保存し、使う接続を返す。
    /// `replace` でなければ、別のスレッドが先につないだものを残す。
    fn keep(mut self, replace: bool) -> Option<Self> {
        // server に尋ねるので、ロックの外で呼ぶ
        let config = settings::get(&mut self);
        let previous = {
            let mut state = IMEState::get().ok()?;
            // アプリ（プロセス）で最初の 1 回だけ。以後は利用者が切り替えたモードを保つ
            // server に尋ねられなかったときは、次の接続でもう一度尋ねる
            if !state.initial_mode_applied && config.from_server {
                state.initial_mode_applied = true;
                if config.start_in_kana {
                    state.input_mode = InputMode::Kana;
                }
            }
            match &state.ipc_service {
                Some(existing) if !replace => return Some(existing.clone()),
                _ => state.ipc_service.replace(self.clone()),
            }
        };
        // runtime の停止を待つことがあるので、ロックの外で手放す
        drop(previous);
        Some(self)
    }
}

// implement methods to interact with kkc server
impl IPCService {
    #[tracing::instrument]
    pub fn append_text(&mut self, text: String) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::AppendTextRequest {
            text_to_append: text,
        });

        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.append_text(request))?;
        candidates_from(response.into_inner().composing_text)
    }

    /// server から、client が使う設定（ライブ変換を使うか、`keys` の JSON）を受け取る。
    pub fn get_client_config(&mut self) -> anyhow::Result<shared::proto::GetClientConfigResponse> {
        let request = tonic::Request::new(shared::proto::GetClientConfigRequest {
            app: super::settings::app_name(),
        });
        // 全アプリのキー入力を止めないよう、待つのは短い時間だけにする（切れたら設定ファイルを読む）
        // timeout() は runtime の中で作らないと panic するので、async の中で呼ぶ
        let response = self.runtime.clone().block_on(async {
            tokio::time::timeout(
                Duration::from_millis(300),
                self.kuzukey_client.get_client_config(request),
            )
            .await
        })??;
        Ok(response.into_inner())
    }

    /// server に設定アプリを開かせる。古い server は知らないので失敗する。
    pub fn open_settings(
        &mut self,
        page: shared::proto::open_settings_request::Page,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::OpenSettingsRequest { page: page.into() });
        // 呼び出したアプリの画面を止め続けないよう、待つ時間を区切る
        self.runtime.clone().block_on(async {
            tokio::time::timeout(
                Duration::from_secs(1),
                self.kuzukey_client.open_settings(request),
            )
            .await
        })??;
        Ok(())
    }

    #[tracing::instrument]
    pub fn remove_text(&mut self) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::RemoveTextRequest {});
        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.remove_text(request))?;
        candidates_from(response.into_inner().composing_text)
    }

    #[tracing::instrument]
    pub fn move_cursor(&mut self, offset: i32) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::MoveCursorRequest { offset });
        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.move_cursor(request))?;
        candidates_from(response.into_inner().composing_text)
    }

    #[tracing::instrument]
    pub fn edit_clauses(
        &mut self,
        action: shared::proto::edit_clauses_request::Action,
        value: i32,
        text: String,
    ) -> anyhow::Result<shared::proto::EditClausesResponse> {
        let request = tonic::Request::new(shared::proto::EditClausesRequest {
            action: action.into(),
            value,
            text,
        });
        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.edit_clauses(request))?;
        Ok(response.into_inner())
    }

    /// 確定済みの文字列を文節変換し直す。古い server は知らないので失敗する。
    /// `text` は文書の本文なので、記録（`instrument`）しない
    pub fn reconvert(
        &mut self,
        text: String,
    ) -> anyhow::Result<shared::proto::EditClausesResponse> {
        let request = tonic::Request::new(shared::proto::ReconvertRequest { text });
        // 呼び出したアプリの画面を止め続けないよう、待つ時間を区切る。server が推定を待つ時間より長くする
        let response = self.runtime.clone().block_on(async {
            tokio::time::timeout(
                Duration::from_secs(3),
                self.kuzukey_client.reconvert(request),
            )
            .await
        })??;
        Ok(response.into_inner())
    }

    /// 候補一覧の `index` 番目（文字列が `text`）の、学習で覚えた語を忘れる。忘れたら true。
    #[tracing::instrument]
    pub fn forget_candidate(&mut self, index: i32, text: String) -> anyhow::Result<bool> {
        let request = tonic::Request::new(shared::proto::ForgetCandidateRequest { index, text });
        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.forget_candidate(request))?;
        Ok(response.into_inner().forgotten)
    }

    #[tracing::instrument]
    /// `unknown_text` は、候補に無い文字列を確定したとき（`committed_text` は空）だけ真にする。
    pub fn clear_text(
        &mut self,
        committed_text: String,
        index: i32,
        unknown_text: bool,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::ClearTextRequest {
            committed_text,
            committed_index: index,
            unknown_text,
        });
        let _response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.clear_text(request))?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn shrink_text(
        &mut self,
        offset: i32,
        committed_text: String,
        index: i32,
    ) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::ShrinkTextRequest {
            offset,
            committed_text,
            committed_index: index,
        });
        let response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.shrink_text(request))?;
        candidates_from(response.into_inner().composing_text)
    }

    pub fn set_context(
        &mut self,
        context: String,
        right_context: String,
        private_input: bool,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetContextRequest {
            context,
            right_context,
            // この DLL は、予測の付いた一覧を扱える
            predictions: true,
            private_input,
        });
        let _response = self
            .runtime
            .clone()
            .block_on(self.kuzukey_client.set_context(request))?;

        Ok(())
    }
}

// implement methods to interact with candidate window server
impl IPCService {
    #[tracing::instrument]
    pub fn show_window(&mut self) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::EmptyResponse {});
        self.runtime
            .clone()
            .block_on(self.window_client.show_window(request))?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn hide_window(&mut self) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::EmptyResponse {});
        self.runtime
            .clone()
            .block_on(self.window_client.hide_window(request))?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn set_window_position(
        &mut self,
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetPositionRequest {
            position: Some(shared::proto::WindowPosition {
                top,
                left,
                bottom,
                right,
            }),
        });
        self.runtime
            .clone()
            .block_on(self.window_client.set_window_position(request))?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn set_candidates(
        &mut self,
        candidates: Vec<String>,
        learned: Vec<bool>,
        readings: Vec<String>,
        notes: Vec<String>,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetCandidateRequest {
            candidates,
            learned,
            readings,
            notes,
        });
        self.runtime
            .clone()
            .block_on(self.window_client.set_candidate(request))?;

        Ok(())
    }

    pub fn set_selection(&mut self, index: i32) -> anyhow::Result<()> {
        self.set_selection_view(index, false)
    }

    /// `expanded` なら、候補一覧を横に広げて出す。
    #[tracing::instrument]
    pub fn set_selection_view(&mut self, index: i32, expanded: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetSelectionRequest { index, expanded });
        self.runtime
            .clone()
            .block_on(self.window_client.set_selection(request))?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn set_input_mode(&mut self, mode: &str) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetInputModeRequest {
            mode: mode.to_string(),
        });
        self.runtime
            .clone()
            .block_on(self.window_client.set_input_mode(request))?;

        Ok(())
    }
}

/// 接続が切れたときの RPC の失敗を、実際の tonic の channel で作る（テスト用）。
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use hyper_util::rt::TokioIo;

    /// `connector_fails` なら、つなぎ直しに失敗する（パイプが無い）。
    /// そうでなければ、つながった相手がすぐに閉じる（server が終了した）。
    pub fn lost_connection(connector_fails: bool) -> anyhow::Error {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let endpoint = Endpoint::try_from("http://[::]:50051").expect("endpoint");
            let channel = endpoint.connect_with_connector_lazy(service_fn(move |_| async move {
                if connector_fails {
                    return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
                }
                let (client, server) = tokio::io::duplex(1024);
                drop(server);
                Ok(TokioIo::new(client))
            }));
            let mut client = KuzukeyServiceClient::new(channel);
            let request = tonic::Request::new(shared::proto::ClearTextRequest {
                committed_text: String::new(),
                committed_index: 0,
                unknown_text: false,
            });
            let error = client.clear_text(request).await.expect_err("fails");
            anyhow::Error::from(error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::lost_connection;
    use super::*;

    #[test]
    fn a_lost_connection_is_disconnected() {
        // つながっていた相手が閉じた（server が終了した）
        assert!(is_disconnected(&lost_connection(false)));
        // つなぎ直しも失敗する（パイプが無い）
        assert!(is_disconnected(&lost_connection(true)));
        // 文脈を足しても判定は変わらない
        assert!(is_disconnected(
            &lost_connection(false).context("clear the text")
        ));
    }

    #[test]
    fn errors_that_are_not_a_lost_connection_keep_the_connection() {
        // server が返したエラー（source が無い）
        for status in [
            tonic::Status::internal("server error"),
            tonic::Status::unavailable("server says so"),
            tonic::Status::unknown("unknown"),
            tonic::Status::invalid_argument("bad"),
        ] {
            assert!(!is_disconnected(&anyhow::Error::from(status)));
        }
        // こちらの待ち時間切れや、client 側の失敗
        assert!(!is_disconnected(&anyhow::anyhow!("composing_text is None")));
    }
}
