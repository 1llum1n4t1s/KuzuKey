use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct Counts {
    path: Option<PathBuf>,
    name: &'static str,
    capacity: usize,
    pub entries: Vec<(String, String, u32)>,
    loaded: bool,
    pub unsaved: bool,
    unreadable: bool,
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

    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        if let Some(path) = &self.path {
            match std::fs::read(path) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(entries) => self.merge(entries),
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

    fn merge(&mut self, mut entries: Vec<(String, String, u32)>) {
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

    pub fn truncate(&mut self) {
        let excess = self.entries.len().saturating_sub(self.capacity);
        self.entries.drain(..excess);
    }

    pub fn forget(&mut self, reading: Option<&str>, word: &str) -> bool {
        self.forget_matching(reading, Some(word))
    }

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
        if !self.loaded || !std::mem::take(&mut self.unsaved) {
            return;
        }
        let Some(path) = &self.path else {
            return;
        };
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
            self.unsaved = true;
        }
    }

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
