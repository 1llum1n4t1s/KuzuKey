use anyhow::Result;
use shared::pipe::connect;
use shared::proto::{
    kuzukey_service_client::KuzukeyServiceClient, window_service_client::WindowServiceClient,
};
use std::{sync::Arc, time::Duration};
use tonic::transport::Endpoint;
use tower::service_fn;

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
}

impl Candidates {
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

        let server_channel = runtime.block_on(
            Endpoint::try_from("http://[::]:50051")?
                .connect_with_connector(service_fn(|_| connect(shared::pipe::SERVER))),
        )?;

        let ui_channel = runtime.block_on(
            Endpoint::try_from("http://[::]:50052")?
                .connect_with_connector(service_fn(|_| connect(shared::pipe::UI))),
        )?;

        let kuzukey_client = KuzukeyServiceClient::new(server_channel);
        let window_client = WindowServiceClient::new(ui_channel);
        tracing::debug!("Connected to server: {:?}", kuzukey_client);

        Ok(Self {
            kuzukey_client,
            window_client,
            runtime: Arc::new(runtime),
        })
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

    pub fn set_context(&mut self, context: String, right_context: String) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetContextRequest {
            context,
            right_context,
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

    #[tracing::instrument]
    pub fn set_selection(&mut self, index: i32) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetSelectionRequest { index });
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
