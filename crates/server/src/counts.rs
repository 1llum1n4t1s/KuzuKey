//! 回数つきの (読み, 語) の表を JSON のファイル（`[[読み, 語, 回数], …]`。新しいものほど後ろ）に残す。
//! 入力の履歴（`history`）と、覚えるまでの確定の回数（`selections`）が使う。

use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct Counts {
    path: Option<PathBuf>,
    /// ログに出すファイルの呼び名
    name: &'static str,
    /// 覚えておく件数
    capacity: usize,
    pub entries: Vec<(String, String, u32)>,
    loaded: bool,
    pub unsaved: bool,
    /// 読めない状態が続いている（ログは続きにつき 1 回）
    unreadable: bool,
    /// 読めない間に忘れた (読み, 語)。None は、どの読み・どの語でも。読めたときに戻さない
    forgotten: Vec<(Option<String>, Option<String>)>,
}

impl Counts {
    pub fn new(path: Option<PathBuf>, name: &'static str, capacity: usize) -> Self {
        Self {
            path,
            name,
            capacity,
            ..Self::default()
        }
    }

    /// ファイルは最初に使うときに読む。壊れているときは、空から覚え直す。
    /// 読めないときは未読込のままにして、次に使うときに読み直す（その間は保存しない）。
    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        if let Some(path) = &self.path {
            match std::fs::read(path) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(entries) => self.merge(entries),
                    // 本文は入力した文字を含むので、ログには出さない
                    Err(_) => shared::log_error!("Failed to parse {}", self.name),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    if !std::mem::replace(&mut self.unreadable, true) {
                        shared::log_error!("Failed to read {}: {error}", self.name);
                    }
                    return;
                }
            }
        }
        self.loaded = true;
        self.unreadable = false;
        self.forgotten.clear();
    }

    /// ファイルの中身を、読めなかった間に数えた分の前に置く。両方にある件は、回数を足して後ろに残す。
    fn merge(&mut self, mut entries: Vec<(String, String, u32)>) {
        // 読めなかった間に忘れたものは戻さない
        let before = entries.len();
        entries.retain(|(r, w, _)| {
            !self.forgotten.iter().any(|(reading, word)| {
                word.as_ref().is_none_or(|word| w == word)
                    && reading.as_ref().is_none_or(|reading| r == reading)
            })
        });
        self.unsaved |= entries.len() != before;
        for (reading, word, count) in &mut self.entries {
            let earlier = entries
                .iter()
                .find(|(r, w, _)| r == reading && w == word)
                .map_or(0, |(_, _, count)| *count);
            *count = count.saturating_add(earlier);
        }
        entries.retain(|(r, w, _)| !self.entries.iter().any(|(r2, w2, _)| r == r2 && w == w2));
        entries.append(&mut self.entries);
        self.entries = entries;
        self.truncate();
    }

    /// 容量を超えた分を、古いものから捨てる。
    pub fn truncate(&mut self) {
        let excess = self.entries.len().saturating_sub(self.capacity);
        self.entries.drain(..excess);
    }

    /// 語を消す。`reading` が None なら、読みによらず消す。無ければ false。
    pub fn forget(&mut self, reading: Option<&str>, word: &str) -> bool {
        self.forget_matching(reading, Some(word))
    }

    /// 読み `reading` の語を全部消す。無ければ false。
    pub fn forget_reading(&mut self, reading: &str) -> bool {
        self.forget_matching(Some(reading), None)
    }

    fn forget_matching(&mut self, reading: Option<&str>, word: Option<&str>) -> bool {
        self.load();
        if !self.loaded {
            self.forgotten
                .push((reading.map(str::to_string), word.map(str::to_string)));
        }
        let before = self.entries.len();
        self.entries.retain(|(r, w, _)| {
            reading.is_some_and(|reading| r != reading) || word.is_some_and(|word| w != word)
        });
        let removed = self.entries.len() != before;
        self.unsaved |= removed;
        removed
    }

    pub fn save(&mut self) {
        // 読めていないファイルを、少ない件数で上書きしない
        if !self.loaded || !std::mem::take(&mut self.unsaved) {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
        // 書いている途中で終わっても、前の内容を失わない。入力した語を含むので、書きかけは残さない
        let temporary = path.with_extension("tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| serde_json::to_vec(&self.entries).map_err(std::io::Error::from))
            .and_then(|bytes| {
                shared::write_via_temporary(path, &temporary, &bytes, true, |from, to| {
                    std::fs::rename(from, to)
                })
            });
        if let Err(error) = written {
            shared::log_error!("Failed to save {}: {error}", self.name);
            // 次の予約で書き直す
            self.unsaved = true;
        }
    }

    /// 全部消す。ファイルを消せなければ、最初の失敗を返す（残りも消す）。
    pub fn clear(&mut self) -> std::io::Result<()> {
        self.entries.clear();
        self.loaded = true;
        self.unsaved = false;
        self.unreadable = false;
        self.forgotten.clear();
        self.path
            .as_deref()
            .map_or(Ok(()), |path| crate::remove_with_temporary(path, "tmp"))
    }
}
