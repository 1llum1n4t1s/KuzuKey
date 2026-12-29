//! 候補ウィンドウの×で、覚えた候補の記憶を server に消してもらう。

use shared::pipe::connect;
use shared::proto::{
    kuzukey_service_client::KuzukeyServiceClient, ForgetCandidateRequest, ForgetCandidateResponse,
};
use tonic::transport::Endpoint;
use tower::service_fn;

/// いま出している一覧の `index` 番目（文字列が `text`）の記憶を消し、結果を返す。
/// 失敗しても入力は続けられるので、記録だけ残す。
pub async fn forget(index: i32, text: String) -> ForgetCandidateResponse {
    let result = async {
        let channel = Endpoint::try_from("http://[::]:50051")?
            .connect_with_connector(service_fn(|_| connect(shared::pipe::SERVER)))
            .await?;
        let response = KuzukeyServiceClient::new(channel)
            .forget_candidate(ForgetCandidateRequest {
                index,
                text,
                // client の一覧には反映できないので、外さない
                remove: false,
            })
            .await?;
        anyhow::Ok(response.into_inner())
    }
    .await;
    result.unwrap_or_else(|error| {
        shared::log_error!("Failed to forget the candidate: {error:?}");
        ForgetCandidateResponse {
            forgotten: false,
            failed: true,
            learned: Vec::new(),
            removed: 0,
        }
    })
}
