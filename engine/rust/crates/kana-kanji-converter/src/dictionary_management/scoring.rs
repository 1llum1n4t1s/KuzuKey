//! 辞書ごとの点数の付け方（本家に無い。ADR-035）
//!
//! 辞書のフォルダーに `scoring.json` があるときだけ、本家と違う点数の付け方にする。

use std::path::Path;

use serde_json::Value;

use super::affinity::{Affinity, Weights};
use crate::PValue;

/// `scoring.json` の形式の版
const FORMAT: u64 = 3;

/// 点数の付け方。既定は本家と同じ
#[derive(Debug)]
pub struct Scoring {
    /// この値以下のスコアを持つエントリは積極的に無視する
    pub threshold: PValue,
    /// 文末につながる点数を足すか
    pub eos: bool,
    /// 単語どうしの相性
    pub affinity: Affinity,
    /// 学習した語に足す点数。文節を 1 語につないで覚えた語には、中の語どうしの相性の点数が付かないので、その分を補う
    pub learned: PValue,
}

impl Default for Scoring {
    fn default() -> Self {
        Self {
            threshold: -17.0,
            eos: false,
            affinity: Affinity::default(),
            learned: 0.0,
        }
    }
}

impl Scoring {
    /// 辞書のフォルダーから読む。ファイルが無いか壊れているときは本家の点数にする
    #[must_use]
    pub fn load(dictionary: &Path) -> Self {
        Self::load_with(dictionary, true)
    }

    /// [`Self::load`] の、読み取りの失敗を待って読み直すか（`wait`）を選ぶ版
    pub(super) fn load_with(dictionary: &Path, wait: bool) -> Self {
        let path = dictionary.join("scoring.json");
        let failures = crate::file_system::read_failures();
        let Ok(json) = crate::file_system::retry_read(wait, || std::fs::read(&path)) else {
            return Self::default();
        };
        Self::parse(&json, dictionary, wait).unwrap_or_else(|| {
            // `affinity.bin` を読めなかったときは、壊れてはいない
            if failures == crate::file_system::read_failures() {
                eprintln!("scoring.json is broken; using the default scoring");
            }
            Self::default()
        })
    }

    fn parse(json: &[u8], dictionary: &Path, wait: bool) -> Option<Self> {
        let json: Value = serde_json::from_slice(json).ok()?;
        if json.get("format")?.as_u64()? != FORMAT {
            return None;
        }
        let number = |value: &Value, key: &str| {
            let number = value.get(key)?.as_f64()? as PValue;
            number.is_finite().then_some(number)
        };
        let affinity = json.get("affinity")?;
        Some(Self {
            threshold: number(&json, "threshold")?,
            eos: json.get("eos")?.as_bool()?,
            affinity: Affinity::load_with(
                wait,
                &dictionary.join("affinity.bin"),
                Weights {
                    content: number(affinity, "content")?,
                    content_cap: number(affinity, "content_cap")?,
                    neighbor: number(affinity, "neighbor")?,
                    far: number(affinity, "far")?,
                    far_cap: number(affinity, "far_cap")?,
                },
            )?,
            learned: number(&json, "learned")?,
        })
    }
}
