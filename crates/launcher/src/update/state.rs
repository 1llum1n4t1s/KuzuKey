//! 更新の状態（`state.json`）。利用者が書けない Program Files の下に置く。

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use update_feed::version::Version;

const SCHEMA: u32 = 1;
const MAX_FAILED: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// 取得と検証が済み、次の起動で入れ替える。
    Ready,
    /// インストーラーを起動した。次の起動で結果を確かめる。
    Applying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Signature,
    Publisher,
    Product,
    Version,
    Install,
    Spawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Installed,
    Failed,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub version: String,
    pub sha256: String,
    pub stage: Stage,
    pub at: u64,
    /// この版のインストーラーを適用した回数。
    #[serde(default)]
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub version: String,
    pub reason: Reason,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastResult {
    pub version: String,
    pub outcome: Outcome,
    pub detail: String,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub schema: u32,
    pub last_checked_at: u64,
    pub pending: Option<Pending>,
    /// 新しい順。ここにある版は、取得も適用もしない。
    pub failed: Vec<Failure>,
    pub last_result: Option<LastResult>,
}

impl Default for State {
    fn default() -> Self {
        State {
            schema: SCHEMA,
            last_checked_at: 0,
            pending: None,
            failed: Vec::new(),
            last_result: None,
        }
    }
}

impl State {
    /// 読めない・壊れている・形の版が違うときは、既定値。
    pub fn parse(bytes: &[u8]) -> State {
        serde_json::from_slice::<State>(bytes)
            .ok()
            .filter(|state| state.schema == SCHEMA)
            .unwrap_or_default()
    }

    /// ファイルが無ければ既定値。読めないときはエラー（既定値を書き戻すと、失敗の記録と取得の記録が消える）。
    pub fn load(path: &Path) -> io::Result<State> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(State::parse(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(State::default()),
            Err(error) => Err(error),
        }
    }

    /// 書き途中の状態を残さないように、一時ファイルに書いて同期してから置き換える。
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let temporary = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)?;
        let mut file = File::create(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    }

    pub fn has_failed(&self, version: Version) -> bool {
        let version = version.to_string();
        self.failed.iter().any(|failure| failure.version == version)
    }

    /// 失敗した版を覚えて、結果を残す。検証で弾いたものは `rejected`、導入の失敗は `failed`。
    pub fn record_failure(&mut self, version: &str, reason: Reason, detail: &str, at: u64) {
        self.failed.insert(
            0,
            Failure {
                version: version.to_string(),
                reason,
                at,
            },
        );
        self.failed.truncate(MAX_FAILED);
        let outcome = match reason {
            Reason::Install | Reason::Spawn => Outcome::Failed,
            Reason::Signature | Reason::Publisher | Reason::Product | Reason::Version => {
                Outcome::Rejected
            }
        };
        self.last_result = Some(LastResult {
            version: version.to_string(),
            outcome,
            detail: detail.to_string(),
            at,
        });
    }

    pub fn record_installed(&mut self, version: &str, at: u64) {
        self.last_result = Some(LastResult {
            version: version.to_string(),
            outcome: Outcome::Installed,
            detail: String::new(),
            at,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_or_foreign_state_becomes_default() {
        for bad in [
            &b""[..],
            b"{",
            b"[]",
            br#"{"schema":2,"last_checked_at":5}"#,
            br#"{"schema":1,"pending":{"version":"0.1.1"}}"#,
        ] {
            assert_eq!(State::parse(bad), State::default(), "{bad:?}");
        }
        assert_eq!(State::parse(br#"{"schema":1}"#), State::default());
    }

    #[test]
    fn round_trips_through_the_documented_shape() {
        let json = br#"{"schema":1,"last_checked_at":7,
            "pending":{"version":"0.1.1","sha256":"ab","stage":"applying","at":8},
            "failed":[{"version":"0.1.0","reason":"publisher","at":3}],
            "last_result":{"version":"0.1.0","outcome":"rejected","detail":"d","at":3}}"#;
        let state = State::parse(json);
        assert_eq!(state.last_checked_at, 7);
        assert_eq!(state.pending.as_ref().unwrap().stage, Stage::Applying);
        assert_eq!(state.failed[0].reason, Reason::Publisher);
        // 回数の無い（旧版が書いた）記録は 0 回
        assert_eq!(state.pending.as_ref().unwrap().attempts, 0);
        let mut counted = state.clone();
        counted.pending.as_mut().unwrap().attempts = 2;
        let written = serde_json::to_vec(&counted).unwrap();
        assert_eq!(State::parse(&written), counted);
        assert_eq!(
            state.last_result.as_ref().unwrap().outcome,
            Outcome::Rejected
        );

        let dir = std::env::temp_dir().join(format!("kuzukey-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        state.save(&path).unwrap();
        // 2 回目は、既にあるファイルを置き換える。
        state.save(&path).unwrap();
        let loaded = State::load(&path).unwrap();
        // 読めないファイルは、既定値にしない
        let held = {
            use std::os::windows::fs::OpenOptionsExt as _;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap()
        };
        assert!(State::load(&path).is_err());
        drop(held);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, state);
    }

    #[test]
    fn keeps_the_newest_sixteen_failures() {
        let mut state = State::default();
        for patch in 0..20 {
            state.record_failure(&format!("0.0.{patch}"), Reason::Install, "x", patch);
        }
        assert_eq!(state.failed.len(), MAX_FAILED);
        assert_eq!(state.failed[0].version, "0.0.19");
        assert!(state.has_failed(Version(0, 0, 4)));
        assert!(!state.has_failed(Version(0, 0, 3)));
        assert_eq!(state.last_result.unwrap().outcome, Outcome::Failed);
    }
}
