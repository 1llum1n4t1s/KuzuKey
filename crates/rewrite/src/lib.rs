//! 選択した文章の言い換え。固定の指示、案の検査、モデルの取得と検証、推論の子プロセス（`worker`）。
//!
//! server はこの推論を自分のプロセスでは動かさない。llama.cpp の異常終了で IME が使えなくならないようにし、
//! 使わないときはプロセスごと終わらせてメモリを返すため。入力した文章と案は、ログに書かない。

pub mod check;
pub mod download;
mod http;
// 使うのは推論だけだが、テストは推論なしで動かす
#[cfg(any(feature = "llama", test))]
mod lines;
#[cfg(feature = "llama")]
pub mod llama;
pub mod model;
pub mod prompt;
pub mod worker;

/// 子プロセスとして起動するときの、server の引数。
pub const WORKER_ARGUMENT: &str = "--rewrite-worker";

/// この実行ファイルと CPU で推論できる。
pub fn supported() -> bool {
    cfg!(feature = "llama") && shared::cpu_supports_zenzai()
}
