use std::path::PathBuf;

use serde_json::json;

use crate::digits;

const CAPACITY: usize = 2000;

pub(crate) const FILENAME: &str = "corrections.jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    List,
    Clauses,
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

pub(crate) struct Record<'a> {
    pub kind: Kind,
    pub reading: &'a str,
    pub first: &'a str,
    pub committed: &'a str,
    pub position: Option<usize>,
    pub partial: bool,
    pub before: &'a str,
    pub after: &'a str,
}

impl Record<'_> {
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
    pending: Vec<String>,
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
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| shared::write_atomically(path, &contents));
        match written {
            Ok(()) => self.pending.clear(),
            Err(error) => shared::log_error!("Failed to save the corrections: {error}"),
        }
    }

    pub fn clear(&mut self) -> std::io::Result<()> {
        self.pending.clear();
        self.unreadable = false;
        self.path.as_deref().map_or(Ok(()), |path| {
            crate::remove_with_temporary(path, "jsonl.tmp")
        })
    }
}
