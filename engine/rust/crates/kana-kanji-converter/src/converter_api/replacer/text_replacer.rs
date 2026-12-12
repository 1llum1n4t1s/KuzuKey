//! `ConverterAPI/Replacer/TextReplacer.swift`
//!
//! 前後の文脈に基づいて、現在のカーソル位置の語の置き換えを提案する。現在の機能は「絵文字」のバリエーションを表示することに限る。
//!
//! 移していない: 非推奨の引数なしの `init()`（`Bundle.main` の `emoji_all_E15.0.txt.gen` を読む。Windows に `Bundle.main` の資源は無い）。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use swift_utils::character::swift_lowercased;
use swift_utils::{StringUtils, characters};

use super::super::converter_behavior_semantics::ReplacementTarget;
use super::super::util::{count_of, join, key_of, same_string, split_characters};
use crate::file_system::read_to_string_utf8;

/// 「同一」の絵文字のグループ
#[derive(Clone, Debug)]
struct EmojiGroup {
    base: String,
    variations: Vec<String>,
}

impl EmojiGroup {
    /// `all`
    fn all(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.base).chain(self.variations.iter())
    }

    fn contains(&self, emoji: &str) -> bool {
        self.all().any(|item| same_string(item, emoji))
    }
}

/// `struct TextReplacer`
#[derive(Clone, Debug, Default)]
pub struct TextReplacer {
    // キーは `String` の `==`（正規等価）に合わせて NFC にそろえる
    emoji_search_dict: Arc<HashMap<String, Vec<String>>>,
    emoji_groups: Arc<Vec<EmojiGroup>>,
    non_base_emojis: Arc<HashSet<String>>,
}

/// `components(separatedBy: .newlines)`: U+000A〜U+000D・U+0085・U+2028・U+2029 の 1 文字ごとの区切り
fn is_newline_scalar(c: char) -> bool {
    matches!(
        c,
        '\u{000A}'..='\u{000D}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

impl TextReplacer {
    /// `static var empty`: 動作しない `TextReplacer`
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// データを正しく持てているかを確認するためのプロパティ
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.emoji_search_dict.is_empty()
            && self.emoji_groups.is_empty()
            && self.non_base_emojis.is_empty()
    }

    /// `init(emojiDataProvider:)`
    #[must_use]
    pub fn new(emoji_data_provider: impl FnOnce() -> std::path::PathBuf) -> Self {
        let mut emoji_search_dict: HashMap<String, Vec<String>> = HashMap::new();
        let mut emoji_groups: Vec<EmojiGroup> = Vec::new();
        // `nonBaseEmojis` は元でも `self` のプロパティで、途中の失敗でもそこまでの内容が残る
        let mut non_base_emojis: HashSet<String> = HashSet::new();
        let path = emoji_data_provider();
        let Ok(string) = read_to_string_utf8(Path::new(&path)) else {
            swift_utils::debug!(
                "Error: 絵文字データを読み込めませんでした。このエラーは深刻ではありません。"
            );
            return Self::assemble(emoji_search_dict, emoji_groups, non_base_emojis);
        };
        for line in string.split(is_newline_scalar) {
            if line.is_empty() {
                continue;
            }
            let splited = split_characters(line, "\t", false);
            let [base, queries, variations] = splited.as_slice() else {
                swift_utils::debug!("error", line);
                return Self::assemble(emoji_search_dict, emoji_groups, non_base_emojis);
            };
            let base = base.clone();
            let variations: Vec<String> = split_characters(variations, ",", true);
            // 検索クエリを登録
            for query in split_characters(queries, ",", true) {
                let entry = emoji_search_dict.entry(key_of(&query)).or_default();
                entry.push(base.clone());
                entry.extend(variations.iter().cloned());
            }
            for variation in &variations {
                non_base_emojis.insert(key_of(variation));
            }
            emoji_groups.push(EmojiGroup { base, variations });
        }
        Self::assemble(emoji_search_dict, emoji_groups, non_base_emojis)
    }

    fn assemble(
        emoji_search_dict: HashMap<String, Vec<String>>,
        emoji_groups: Vec<EmojiGroup>,
        non_base_emojis: HashSet<String>,
    ) -> Self {
        Self {
            emoji_search_dict: Arc::new(emoji_search_dict),
            emoji_groups: Arc::new(emoji_groups),
            non_base_emojis: Arc::new(non_base_emojis),
        }
    }

    /// `getSearchResult(query:target:ignoreNonBaseEmoji:)`
    #[must_use]
    pub fn get_search_result(
        &self,
        query: &str,
        target: &[ReplacementTarget],
        ignore_non_base_emoji: bool,
    ) -> Vec<SearchResultItem> {
        // 正規化する
        let query = swift_lowercased(query).to_hiragana();
        let mut results: Vec<SearchResultItem> = Vec::new();
        if target.contains(&ReplacementTarget::Emoji)
            && let Some(candidates) = self.emoji_search_dict.get(&key_of(&query))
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
                .filter(|item| !self.non_base_emojis.contains(&key_of(&item.text)))
                .collect()
        } else {
            results
        }
    }

    /// `getReplacementCandidate(left:center:right:target:)`
    #[must_use]
    pub fn get_replacement_candidate(
        &self,
        left: &str,
        center: &str,
        _right: &str,
        target: &[ReplacementTarget],
    ) -> Vec<ReplacementCandidate> {
        let mut results: Vec<ReplacementCandidate> = Vec::new();
        if target.contains(&ReplacementTarget::Emoji) {
            let center_group = if count_of(center) == 1 {
                self.emoji_groups
                    .iter()
                    .find(|group| group.contains(center))
            } else {
                None
            };
            if let Some(item) = center_group {
                // 選択部分の置換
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
                && let Some(item) = self.emoji_groups.iter().find(|group| group.contains(&last))
            {
                // 左側の置換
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

/// `TextReplacer.SearchResultItem`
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
    /// `inputable`
    #[must_use]
    pub const fn inputable(&self) -> bool {
        true
    }

    /// `getDebugInformation()`
    #[must_use]
    pub fn get_debug_information(&self) -> String {
        format!("SearchResultItem({})", self.text)
    }
}

/// `struct ReplacementCandidate`
#[derive(Clone, Debug)]
pub struct ReplacementCandidate {
    pub target: String,
    pub replace: String,
    pub base: String,
    pub target_type: ReplacementTarget,
}

impl ReplacementCandidate {
    /// `text`
    #[must_use]
    pub fn text(&self) -> &str {
        &self.replace
    }

    /// `inputable`
    #[must_use]
    pub const fn inputable(&self) -> bool {
        true
    }

    /// `getDebugInformation()`
    #[must_use]
    pub fn get_debug_information(&self) -> String {
        format!("ReplacementCandidate({}->{})", self.target, self.replace)
    }
}

#[cfg(test)]
mod swift_newlines_tests {
    /// `tests/golden/newlines.json`（Swift 6.4.3 の実測）: `[入力, components(separatedBy: .newlines)]`
    #[test]
    fn components_separated_by_newlines_match_swift() {
        let cases: Vec<(String, Vec<String>)> =
            serde_json::from_str(include_str!("../../../tests/golden/newlines.json")).unwrap();
        assert!(cases.len() > 50);
        let bad: Vec<_> = cases
            .iter()
            .filter_map(|(input, want)| {
                let got: Vec<String> = input
                    .split(super::is_newline_scalar)
                    .map(str::to_owned)
                    .collect();
                (got != *want).then(|| format!("{input:?}: swift={want:?} rust={got:?}"))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{} 件が不一致:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }
}
