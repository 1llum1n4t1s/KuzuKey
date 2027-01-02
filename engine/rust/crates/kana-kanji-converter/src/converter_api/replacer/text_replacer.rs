use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use swift_utils::character::swift_lowercased;
use swift_utils::{StringUtils, characters};

use super::super::converter_behavior_semantics::ReplacementTarget;
use super::super::util::{count_of, join, key_of, same_string, split_characters};
use crate::file_system::{read_to_string_utf8, retry_read};
use crate::input_management::input_style_manager::components_by_newlines;

#[derive(Clone, Debug)]
struct EmojiGroup {
    base: String,
    variations: Vec<String>,
}

impl EmojiGroup {
    fn all(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.base).chain(self.variations.iter())
    }

    fn contains(&self, emoji: &str) -> bool {
        self.all().any(|item| same_string(item, emoji))
    }
}

#[derive(Clone, Debug, Default)]
pub struct TextReplacer {
    data: Arc<OnceLock<EmojiData>>,
    unread: Option<Arc<Unread>>,
}

#[derive(Debug, Default)]
struct EmojiData {
    emoji_search_dict: HashMap<String, Vec<String>>,
    emoji_groups: Vec<EmojiGroup>,
    non_base_emojis: HashSet<String>,
}

#[derive(Debug)]
struct Unread {
    path: PathBuf,
    reread_after: Mutex<Option<Instant>>,
}

const REREAD_INTERVAL: Duration = Duration::from_secs(5);

fn is_transient(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
    )
}

impl TextReplacer {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        let data = self.data();
        data.is_none_or(|data| {
            data.emoji_search_dict.is_empty()
                && data.emoji_groups.is_empty()
                && data.non_base_emojis.is_empty()
        })
    }

    #[must_use]
    pub fn new(emoji_data_provider: impl FnOnce() -> PathBuf) -> Self {
        let path = emoji_data_provider();
        match retry_read(true, || read_to_string_utf8(&path)) {
            Ok(string) => Self {
                data: Arc::new(OnceLock::from(Self::parse(&string))),
                unread: None,
            },
            Err(error) => {
                swift_utils::debug!(
                    "Error: 絵文字データを読み込めませんでした。このエラーは深刻ではありません。"
                );
                Self {
                    data: Arc::default(),
                    unread: is_transient(&error).then(|| {
                        Arc::new(Unread {
                            path,
                            reread_after: Mutex::new(None),
                        })
                    }),
                }
            }
        }
    }

    fn data(&self) -> Option<&EmojiData> {
        if let Some(data) = self.data.get() {
            return Some(data);
        }
        let unread = self.unread.as_deref()?;
        let mut reread_after = unread
            .reread_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if reread_after.is_some_and(|after| Instant::now() < after) {
            return None;
        }
        match read_to_string_utf8(&unread.path) {
            Ok(string) => return Some(self.data.get_or_init(|| Self::parse(&string))),
            Err(error) if is_transient(&error) => {
                *reread_after = Some(Instant::now() + REREAD_INTERVAL);
            }
            Err(_) => return Some(self.data.get_or_init(EmojiData::default)),
        }
        None
    }

    fn parse(string: &str) -> EmojiData {
        let mut data = EmojiData::default();
        for line in components_by_newlines(string) {
            if line.is_empty() {
                continue;
            }
            let splited = split_characters(line, "\t", false);
            let [base, queries, variations] = splited.as_slice() else {
                swift_utils::debug!("error", line);
                return data;
            };
            let base = base.clone();
            let variations: Vec<String> = split_characters(variations, ",", true);
            for query in split_characters(queries, ",", true) {
                let entry = data.emoji_search_dict.entry(key_of(&query)).or_default();
                entry.push(base.clone());
                entry.extend(variations.iter().cloned());
            }
            for variation in &variations {
                data.non_base_emojis.insert(key_of(variation));
            }
            data.emoji_groups.push(EmojiGroup { base, variations });
        }
        data
    }

    #[must_use]
    pub fn get_search_result(
        &self,
        query: &str,
        target: &[ReplacementTarget],
        ignore_non_base_emoji: bool,
    ) -> Vec<SearchResultItem> {
        let query = swift_lowercased(query).to_hiragana();
        let mut results: Vec<SearchResultItem> = Vec::new();
        let Some(data) = self.data() else {
            return results;
        };
        if target.contains(&ReplacementTarget::Emoji)
            && let Some(candidates) = data.emoji_search_dict.get(&key_of(&query))
        {
            for candidate in candidates {
                results.push(SearchResultItem {
                    query: query.clone(),
                    text: candidate.clone(),
                });
            }
        }
        if ignore_non_base_emoji {
            results
                .into_iter()
                .filter(|item| !data.non_base_emojis.contains(&key_of(&item.text)))
                .collect()
        } else {
            results
        }
    }

    #[must_use]
    pub fn get_replacement_candidate(
        &self,
        left: &str,
        center: &str,
        _right: &str,
        target: &[ReplacementTarget],
    ) -> Vec<ReplacementCandidate> {
        let mut results: Vec<ReplacementCandidate> = Vec::new();
        let Some(data) = self.data() else {
            return results;
        };
        if target.contains(&ReplacementTarget::Emoji) {
            let center_group = if count_of(center) == 1 {
                data.emoji_groups
                    .iter()
                    .find(|group| group.contains(center))
            } else {
                None
            };
            if let Some(item) = center_group {
                for emoji in item.all().filter(|emoji| !same_string(emoji, center)) {
                    results.push(ReplacementCandidate {
                        target: center.to_owned(),
                        replace: emoji.clone(),
                        base: item.base.clone(),
                        target_type: ReplacementTarget::Emoji,
                    });
                }
            } else if let Some(last) = characters(left)
                .last()
                .map(|c| join(std::slice::from_ref(c)))
                && let Some(item) = data.emoji_groups.iter().find(|group| group.contains(&last))
            {
                for emoji in item.all().filter(|emoji| !same_string(emoji, &last)) {
                    results.push(ReplacementCandidate {
                        target: last.clone(),
                        replace: emoji.clone(),
                        base: item.base.clone(),
                        target_type: ReplacementTarget::Emoji,
                    });
                }
            }
        }
        results
    }
}

#[derive(Clone, Debug)]
pub struct SearchResultItem {
    pub query: String,
    pub text: String,
}

impl PartialEq for SearchResultItem {
    fn eq(&self, other: &Self) -> bool {
        same_string(&self.query, &other.query) && same_string(&self.text, &other.text)
    }
}

impl SearchResultItem {
    #[must_use]
    pub const fn inputable(&self) -> bool {
        true
    }

    #[must_use]
    pub fn get_debug_information(&self) -> String {
        format!("SearchResultItem({})", self.text)
    }
}

#[derive(Clone, Debug)]
pub struct ReplacementCandidate {
    pub target: String,
    pub replace: String,
    pub base: String,
    pub target_type: ReplacementTarget,
}

impl ReplacementCandidate {
    #[must_use]
    pub fn text(&self) -> &str {
        &self.replace
    }

    #[must_use]
    pub const fn inputable(&self) -> bool {
        true
    }

    #[must_use]
    pub fn get_debug_information(&self) -> String {
        format!("ReplacementCandidate({}->{})", self.target, self.replace)
    }
}
