use shared::proto::{
    window_service_server::WindowService as WindowServiceProto, EmptyResponse, SetCandidateRequest,
    SetInputModeRequest, SetPositionRequest, SetSelectionRequest,
};
use tokio::sync::mpsc;
use tonic::{Request, Response, Status};

#[derive(Debug, Clone)]
pub struct WindowController {
    sender: mpsc::Sender<WindowAction>,
}

impl WindowController {
    pub fn new(sender: mpsc::Sender<WindowAction>) -> Self {
        Self { sender }
    }

    /// ウィンドウ側が閉じていれば、panic せずエラーを返す（どのアプリからもつながるパイプの先なので）。
    async fn send(&self, action: WindowAction) -> Result<(), Status> {
        self.sender
            .send(action)
            .await
            .map_err(|_| Status::unavailable("the window is closed"))
    }
}

// ウィンドウ操作コマンド
#[derive(Debug, serde::Serialize)]
pub enum WindowAction {
    Show,
    Hide,
    SetPosition {
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
        /// 位置の上に出す（言い換えの一覧）。
        above: bool,
    },
    SetSelection {
        index: i32,
        expanded: bool,
    },
    SetCandidate {
        candidates: Vec<String>,
        learned: Vec<bool>,
        readings: Vec<String>,
        notes: Vec<String>,
        /// クリックで選べる一覧のときの、選んだことを知らせる先。
        choice: Option<Choice>,
        /// 一覧の右に、語釈の代わりに出す箱（言い換えの結果）。
        detail: Option<Detail>,
        /// ×を押したことを知らせる先。
        forget: Option<Choice>,
    },
    SetInputMode(String),
}

/// 一覧の右に出す箱（`window.proto` の `CandidateDetail`）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Detail {
    pub title: String,
    pub text: String,
    /// 「置き換える」ボタンを出す。
    pub acceptable: bool,
}

/// 候補をクリックで選んだことと、×を押したことを知らせる先（`window.proto` の `CandidateChoice`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Choice {
    /// client の窓の HWND の下位 32bit。
    pub window: u32,
    pub generation: u32,
}

#[derive(Debug)]
pub struct WindowService {
    pub controller: WindowController,
}

#[tonic::async_trait]
impl WindowServiceProto for WindowService {
    async fn show_window(
        &self,
        _request: Request<EmptyResponse>,
    ) -> Result<Response<EmptyResponse>, Status> {
        self.controller.send(WindowAction::Show).await?;
        Ok(Response::new(EmptyResponse {}))
    }

    async fn hide_window(
        &self,
        _request: Request<EmptyResponse>,
    ) -> Result<Response<EmptyResponse>, Status> {
        self.controller.send(WindowAction::Hide).await?;
        Ok(Response::new(EmptyResponse {}))
    }
    async fn set_window_position(
        &self,
        request: Request<SetPositionRequest>,
    ) -> Result<Response<EmptyResponse>, Status> {
        let request = request.into_inner();
        let above = request.above;
        let position = request
            .position
            .ok_or_else(|| Status::invalid_argument("position is required"))?;
        let top = position.top;
        let left = position.left;
        let bottom = position.bottom;
        let right = position.right;
        self.controller
            .send(WindowAction::SetPosition {
                top,
                left,
                bottom,
                right,
                above,
            })
            .await?;

        Ok(Response::new(EmptyResponse {}))
    }

    async fn set_candidate(
        &self,
        request: Request<SetCandidateRequest>,
    ) -> Result<Response<EmptyResponse>, Status> {
        let request = request.into_inner();

        self.controller
            .send(WindowAction::SetCandidate {
                candidates: request.candidates,
                learned: request.learned,
                readings: request.readings,
                notes: request.notes,
                choice: request.choice.map(|choice| Choice {
                    window: choice.window,
                    generation: choice.generation,
                }),
                detail: request.detail.map(|detail| Detail {
                    title: detail.title,
                    text: detail.text,
                    acceptable: detail.acceptable,
                }),
                forget: request.forget.map(|forget| Choice {
                    window: forget.window,
                    generation: forget.generation,
                }),
            })
            .await?;

        Ok(Response::new(EmptyResponse {}))
    }

    async fn set_selection(
        &self,
        request: Request<SetSelectionRequest>,
    ) -> Result<Response<EmptyResponse>, Status> {
        let SetSelectionRequest { index, expanded } = request.into_inner();
        self.controller
            .send(WindowAction::SetSelection { index, expanded })
            .await?;

        Ok(Response::new(EmptyResponse {}))
    }

    async fn set_input_mode(
        &self,
        request: Request<SetInputModeRequest>,
    ) -> Result<Response<EmptyResponse>, Status> {
        let mode = request.into_inner().mode;
        self.controller
            .send(WindowAction::SetInputMode(mode))
            .await?;

        Ok(Response::new(EmptyResponse {}))
    }
}
