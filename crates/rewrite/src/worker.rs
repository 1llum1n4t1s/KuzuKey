//! 推論の子プロセス。stdin の 1 行の JSON で要求を受け、stdout に 1 行の JSON で案を返す。
//!
//! 同時に扱うのは 1 件で、新しい要求か取り消しが来たら前の生成をやめる。stdin が閉じたら（server が
//! 終わったら）すぐに終わる。入力した文章と案は、どこにも記録しない。

#[cfg(feature = "llama")]
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::prompt::Style;

/// server から子プロセスへ。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Request {
    Rewrite { id: u64, text: String, style: Style },
    Cancel { cancel: u64 },
}

/// 子プロセスから server へ。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Reply {
    Candidate {
        id: u64,
        text: String,
    },
    /// この要求は終わった。`done` が false なら、取り消されて終えた。受けた要求には必ず返すので、server は
    /// 子プロセスが応答できることの確認にも使う。
    Done {
        id: u64,
        done: bool,
    },
    Failed {
        id: u64,
        error: Failure,
    },
    /// モデルを読み終えた。
    Loaded {
        loaded: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// モデルを読めない
    Load,
    Inference,
}

/// server の実行ファイルが子プロセスとして起動されたときの本体。モデルの場所は固定で、外から受け取らない。
#[cfg(feature = "llama")]
pub fn main() {
    let Some(directory) = crate::model::directory().filter(|_| crate::supported()) else {
        std::process::exit(1);
    };
    run(
        &directory.join(crate::model::MODEL.file_name),
        std::io::BufReader::new(std::io::stdin()),
        std::io::stdout(),
    );
}

#[cfg(not(feature = "llama"))]
pub fn main() {
    std::process::exit(1);
}

#[cfg(feature = "llama")]
pub fn run(
    model: &Path,
    input: impl std::io::BufRead + Send + 'static,
    mut output: impl std::io::Write,
) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{mpsc, Arc};

    use crate::llama::Generator;

    let latest = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicU64::new(0));
    let (sender, requests) = mpsc::channel();
    let (read_latest, read_cancelled) = (Arc::clone(&latest), Arc::clone(&cancelled));
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else {
                break;
            };
            match serde_json::from_str(&line) {
                Ok(Request::Rewrite { id, text, style }) => {
                    read_latest.store(id, Ordering::Release);
                    if sender.send((id, text, style)).is_err() {
                        break;
                    }
                }
                Ok(Request::Cancel { cancel }) => read_cancelled.store(cancel, Ordering::Release),
                Err(_) => {}
            }
        }
        // 生成の途中でも終わる
        std::process::exit(0);
    });

    let mut send = move |reply: Reply| {
        let written = serde_json::to_writer(&mut output, &reply)
            .map_err(std::io::Error::from)
            .and_then(|()| output.write_all(b"\n"))
            .and_then(|()| output.flush());
        if written.is_err() {
            std::process::exit(0);
        }
    };
    let mut generator = None;
    for (id, text, style) in requests {
        let stale =
            || latest.load(Ordering::Acquire) != id || cancelled.load(Ordering::Acquire) == id;
        if stale() {
            send(Reply::Done { id, done: false });
            continue;
        }
        if generator.is_none() {
            match Generator::load(model) {
                Ok(loaded) => {
                    generator = Some(loaded);
                    send(Reply::Loaded { loaded: true });
                }
                Err(_) => {
                    send(Reply::Failed {
                        id,
                        error: Failure::Load,
                    });
                    return;
                }
            }
        }
        let Some(generator) = generator.as_mut() else {
            return;
        };
        let written = crate::lines::rewrite(style, &text, |line| {
            let tokens = generator.generate(style, line, &stale)?;
            Ok::<_, String>(tokens.map(|tokens| generator.text(&tokens)))
        });
        match written {
            Ok(text) => {
                // 取り消された後の案は、途中の行が原文のまま残っていることがある
                if let Some(text) = text.filter(|_| !stale()) {
                    send(Reply::Candidate { id, text });
                }
            }
            Err(_) => {
                send(Reply::Failed {
                    id,
                    error: Failure::Inference,
                });
                // 推論に失敗した context は使い続けない
                return;
            }
        }
        send(Reply::Done { id, done: !stale() });
    }
}
