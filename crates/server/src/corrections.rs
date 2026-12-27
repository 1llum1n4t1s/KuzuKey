//! 訂正の記録。最初に出した変換と違うものを確定した入力を、`corrections.jsonl`（1 行 1 件の JSON。
//! 新しいものほど後ろ）に残す。誤変換を後から調べるためのもので、変換には使わない。

use std::path::PathBuf;

use serde_json::json;

use crate::digits;

/// 覚えておく件数。超えたら古いものから捨てる
const CAPACITY: usize = 2000;

pub(crate) const FILENAME: &str = "corrections.jsonl";

/// どの操作で確定したか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// 入力全体の候補の一覧
    List,
    /// 文節の変換
    Clauses,
    /// 確定済みの文字列の再変換
    Reconversion,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Clauses => "clauses",
            Self::Reconversion => "reconversion",
        }
    }
}

/// 確定した入力と、その最初の変換。
pub(crate) struct Record<'a> {
    pub kind: Kind,
    pub reading: &'a str,
    /// 最初に出した変換
    pub first: &'a str,
    pub committed: &'a str,
    /// 通常の候補の中での位置（1 から）。分からなければ None
    pub position: Option<usize>,
    /// `committed` が、入力の先頭の一部だけか
    pub partial: bool,
    /// 変換に使った、入力のすぐ左と右の文章（`Engine::set_context`）
    pub before: &'a str,
    pub after: &'a str,
}

impl Record<'_> {
    /// 最初の変換と違うものを確定したか。数字の幅だけの違いは数えない。
    fn corrected(&self) -> bool {
        let (first, committed) = (digits::half(self.first), digits::half(self.committed));
        if committed.is_empty() || first.is_empty() {
            return false;
        }
        if self.partial {
            !first.starts_with(&committed)
        } else {
            first != committed
        }
    }
}

#[derive(Default)]
pub(crate) struct Corrections {
    path: Option<PathBuf>,
    /// まだファイルに書いていない行
    pending: Vec<String>,
    /// 読めない状態が続いている（ログは続きにつき 1 回）
    unreadable: bool,
}

impl Corrections {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    pub fn unsaved(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn record(&mut self, correction: &Record) {
        if self.path.is_none() || !correction.corrected() {
            return;
        }
        let line = json!({
            "at": shared::log::local_time(),
            "version": env!("CARGO_PKG_VERSION"),
            "kind": correction.kind.name(),
            "reading": correction.reading,
            "first": correction.first,
            "committed": correction.committed,
            "position": correction.position,
            "partial": correction.partial,
            "before": correction.before,
            "after": correction.after,
        });
        self.pending.push(line.to_string());
        // 書けない状態が続いても、増え続けないようにする
        if self.pending.len() > CAPACITY {
            self.pending.remove(0);
        }
    }

    pub fn save(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        let earlier = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            // 読めないファイルを、少ない件数で上書きしない。次の予約で書き直す
            Err(error) => {
                if !std::mem::replace(&mut self.unreadable, true) {
                    shared::log_error!("Failed to read the corrections: {error}");
                }
                return;
            }
        };
        self.unreadable = false;
        let lines: Vec<&str> = earlier
            .lines()
            .filter(|line| !line.is_empty())
            .chain(self.pending.iter().map(String::as_str))
            .collect();
        let kept = lines.get(lines.len().saturating_sub(CAPACITY)..);
        let mut contents = kept.unwrap_or_default().join("\n");
        contents.push('\n');
        // 書いている途中で終わっても、前の内容を失わない。失敗したときは、書きかけを残さない
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| shared::write_atomically(path, &contents));
        match written {
            Ok(()) => self.pending.clear(),
            Err(error) => shared::log_error!("Failed to save the corrections: {error}"),
        }
    }

    /// 全部消す。書きかけの一時ファイル（`write_atomically`）も消す。
    ///
    /// # Errors
    /// 消せないファイルがあるとき（残りも消す）。
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.pending.clear();
        self.unreadable = false;
        self.path.as_deref().map_or(Ok(()), |path| {
            crate::remove_with_temporary(path, "jsonl.tmp")
        })
    }
}
