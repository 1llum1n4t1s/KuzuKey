use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use serde_json::Value;
use swift_utils::string_utils::replacing_occurrences;
use swift_utils::swift_unicode;
use unicode_segmentation::UnicodeSegmentation;

const TOKENIZER_JSON: &[u8] = include_bytes!("../tokenizer/tokenizer.json");
const TOKENIZER_CONFIG_JSON: &[u8] = include_bytes!("../tokenizer/tokenizer_config.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenizerError(pub String);

impl std::fmt::Display for TokenizerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tokenizer data error: {}", self.0)
    }
}

impl std::error::Error for TokenizerError {}

fn err(message: &str) -> TokenizerError {
    TokenizerError(message.to_string())
}

fn byte_encoder_table() -> [char; 256] {
    let mut table = ['\0'; 256];
    let mut next_extra: u32 = 256;
    for byte in 0u8..=255 {
        let printable = (33..=126).contains(&byte)
            || (161..=172).contains(&byte)
            || (174..=255).contains(&byte);
        let code = if printable {
            u32::from(byte)
        } else {
            let code = next_extra;
            next_extra += 1;
            code
        };
        if let (Some(slot), Some(c)) = (table.get_mut(usize::from(byte)), char::from_u32(code)) {
            *slot = c;
        }
    }
    table
}

fn is_letter(c: char) -> bool {
    swift_unicode::icu_is_letter(c)
}

fn is_number(c: char) -> bool {
    swift_unicode::icu_is_number(c)
}

fn is_space(c: char) -> bool {
    swift_unicode::icu_is_space(c)
}

fn pre_tokenize(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let at = |i: usize| chars.get(i).copied();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let end = match_at(&chars, i, &at);
        let end = end.max(i + 1);
        out.push(chars.iter().skip(i).take(end - i).collect());
        i = end;
    }
    out
}

fn match_at(chars: &[char], i: usize, at: &impl Fn(usize) -> Option<char>) -> usize {
    let n = chars.len();
    if at(i) == Some('\'') {
        for suffix in ["s", "t", "re", "ve", "m", "ll", "d"] {
            let len = suffix.chars().count();
            let matches = suffix
                .chars()
                .enumerate()
                .all(|(k, sc)| at(i + 1 + k) == Some(sc));
            if matches {
                return i + 1 + len;
            }
        }
    }
    let classes: [&dyn Fn(char) -> bool; 3] = [&is_letter, &is_number, &|c| {
        !is_space(c) && !is_letter(c) && !is_number(c)
    }];
    for class in classes {
        let start = if at(i) == Some(' ') && at(i + 1).is_some_and(class) {
            i + 1
        } else {
            i
        };
        let mut j = start;
        while at(j).is_some_and(class) {
            j += 1;
        }
        if j > start {
            return j;
        }
    }
    let mut k = i;
    while at(k).is_some_and(is_space) {
        k += 1;
    }
    if k > i {
        if k == n {
            return k;
        }
        if k - 1 > i {
            return k - 1;
        }
        return k;
    }
    i
}

struct AddedToken {
    content: String,
    id: i64,
}

pub struct ZenzTokenizer {
    token_to_id: HashMap<String, i64>,
    id_to_token: HashMap<i64, String>,
    merge_ranks: HashMap<(String, String), usize>,
    added_tokens: Vec<AddedToken>,
    byte_encoder: [char; 256],
    byte_decoder: HashMap<char, u8>,
    unknown_token_id: i64,
    bos_token_id: i64,
    eos_token_id: i64,
    clean_up_tokenization_spaces: bool,
    fast_path_enabled: bool,
    scalar_token_cache: Mutex<HashMap<u32, Vec<i64>>>,
}

impl ZenzTokenizer {
    pub fn new(enable_fast_tokenizer_path: bool) -> Result<Self, TokenizerError> {
        let data: Value =
            serde_json::from_slice(TOKENIZER_JSON).map_err(|_| err("tokenizer.json"))?;
        let config: Value = serde_json::from_slice(TOKENIZER_CONFIG_JSON)
            .map_err(|_| err("tokenizer_config.json"))?;

        let mut added: Vec<AddedToken> = Vec::new();
        for token in data
            .get("added_tokens")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(content)) = (
                token.get("id").and_then(Value::as_i64),
                token.get("content").and_then(Value::as_str),
            ) else {
                continue;
            };
            added.push(AddedToken {
                content: content.to_string(),
                id,
            });
        }

        let model = data.get("model").ok_or_else(|| err("model"))?;
        let vocab = model
            .get("vocab")
            .and_then(Value::as_object)
            .ok_or_else(|| err("vocab"))?;
        let mut token_to_id: HashMap<String, i64> = HashMap::new();
        for (token, id) in vocab {
            token_to_id.insert(token.clone(), id.as_i64().ok_or_else(|| err("vocab id"))?);
        }
        for token in &added {
            token_to_id.insert(token.content.clone(), token.id);
        }
        let id_to_token: HashMap<i64, String> =
            token_to_id.iter().map(|(t, id)| (*id, t.clone())).collect();

        let mut merge_ranks = HashMap::new();
        for (rank, merge) in model
            .get("merges")
            .and_then(Value::as_array)
            .ok_or_else(|| err("merges"))?
            .iter()
            .enumerate()
        {
            let pair = match merge {
                Value::Array(items) => match (
                    items.first().and_then(Value::as_str),
                    items.get(1).and_then(Value::as_str),
                ) {
                    (Some(a), Some(b)) => (a.to_string(), b.to_string()),
                    _ => return Err(err("merge pair")),
                },
                Value::String(s) => {
                    let mut parts = s.split(' ');
                    match (parts.next(), parts.next()) {
                        (Some(a), Some(b)) => (a.to_string(), b.to_string()),
                        _ => return Err(err("merge string")),
                    }
                }
                _ => return Err(err("merge")),
            };
            merge_ranks.insert(pair, rank);
        }

        added.sort_by_key(|t| std::cmp::Reverse(t.content.chars().count()));

        let config_token = |key: &str| {
            config
                .get(key)
                .and_then(Value::as_str)
                .and_then(|s| token_to_id.get(s))
                .copied()
        };
        let unknown_token_id = config_token("unk_token").ok_or_else(|| err("unk_token"))?;
        let bos_token_id = config_token("bos_token").ok_or_else(|| err("bos_token"))?;
        let eos_token_id = config_token("eos_token").ok_or_else(|| err("eos_token"))?;
        let clean_up = config
            .get("clean_up_tokenization_spaces")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        let byte_encoder = byte_encoder_table();
        let byte_decoder: HashMap<char, u8> = byte_encoder
            .iter()
            .enumerate()
            .filter_map(|(b, c)| u8::try_from(b).ok().map(|b| (*c, b)))
            .collect();

        for token in token_to_id.keys() {
            let is_added = added.iter().any(|t| t.content == *token);
            if !is_added && token.chars().any(|c| !byte_decoder.contains_key(&c)) {
                return Err(err("vocab token has a character outside the byte table"));
            }
        }

        Ok(Self {
            token_to_id,
            id_to_token,
            merge_ranks,
            added_tokens: added,
            byte_encoder,
            byte_decoder,
            unknown_token_id,
            bos_token_id,
            eos_token_id,
            clean_up_tokenization_spaces: clean_up,
            fast_path_enabled: enable_fast_tokenizer_path,
            scalar_token_cache: Mutex::new(HashMap::new()),
        })
    }

    #[must_use]
    pub fn encode(&self, text: &str) -> Vec<i64> {
        if !self.fast_path_enabled {
            return self.encode_slow(text);
        }
        self.encode_fast_by_unicode_scalar(text)
    }

    #[must_use]
    pub fn encode_slow(&self, text: &str) -> Vec<i64> {
        let mut ids = Vec::new();
        for section in self.split_by_added_tokens(text) {
            match section {
                Section::Added(id) => ids.push(id),
                Section::Text(text) => {
                    if let Some(token) = self.added_tokens.iter().find(|t| t.content == text) {
                        ids.push(token.id);
                        continue;
                    }
                    for piece in pre_tokenize(text) {
                        self.model_ids(&piece, &mut ids);
                    }
                }
            }
        }
        ids
    }

    fn encode_fast_by_unicode_scalar(&self, text: &str) -> Vec<i64> {
        let mut output = Vec::with_capacity(text.chars().count());
        for scalar in text.chars() {
            let key = u32::from(scalar);
            let cached = self
                .scalar_token_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
                .cloned();
            if let Some(cached) = cached {
                output.extend(cached);
                continue;
            }
            let encoded = self.encode_slow(scalar.encode_utf8(&mut [0u8; 4]));
            self.scalar_token_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(key)
                .or_insert_with(|| encoded.clone());
            output.extend(encoded);
        }
        output
    }

    fn split_by_added_tokens<'a>(&self, text: &'a str) -> Vec<Section<'a>> {
        let bounds: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let count = bounds.len().saturating_sub(1);
        let byte_at = |k: usize| bounds.get(k.min(count)).copied().unwrap_or(text.len());
        let mut sections = Vec::new();
        let mut start = 0;
        let mut pos = 0;
        let mut utf16_pos = 0;
        while pos < text.len() {
            let rest = text.get(pos..).unwrap_or("");
            if let Some(token) = self
                .added_tokens
                .iter()
                .find(|t| rest.starts_with(t.content.as_str()))
            {
                let location = utf16_pos;
                let end = location + token.content.encode_utf16().count();
                let safe_prefix_end = byte_at(location);
                if start < safe_prefix_end
                    && let Some(plain) = text.get(start..safe_prefix_end)
                {
                    sections.push(Section::Text(plain));
                }
                start = byte_at(end);
                sections.push(Section::Added(token.id));
                pos += token.content.len();
                utf16_pos = end;
            } else {
                let c = rest.chars().next();
                pos += c.map_or(1, char::len_utf8);
                utf16_pos += c.map_or(1, char::len_utf16);
            }
        }
        if start < text.len()
            && let Some(plain) = text.get(start..)
        {
            sections.push(Section::Text(plain));
        } else if sections.is_empty() {
            sections.push(Section::Text(text));
        }
        sections
    }

    fn model_ids(&self, piece: &str, ids: &mut Vec<i64>) {
        let encoded: String = piece.bytes().map(|b| self.encode_byte(b)).collect();
        for token in self.bpe(&encoded) {
            let id = self
                .token_to_id
                .get(&token)
                .copied()
                .unwrap_or(self.unknown_token_id);
            if id == self.unknown_token_id {
                for byte in token.bytes() {
                    let hex = format!("<0x{byte:02X}>");
                    ids.push(
                        self.token_to_id
                            .get(&hex)
                            .copied()
                            .unwrap_or(self.unknown_token_id),
                    );
                }
            } else {
                ids.push(id);
            }
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "INFALLIBLE: u8 は 0..=255 で、表は 256 個"
    )]
    fn encode_byte(&self, byte: u8) -> char {
        self.byte_encoder[usize::from(byte)]
    }

    fn bpe(&self, token: &str) -> Vec<String> {
        let mut word: Vec<String> = token.chars().map(String::from).collect();
        if word.len() <= 1 {
            return word;
        }
        loop {
            let best = word
                .windows(2)
                .filter_map(|pair| {
                    let (a, b) = (pair.first()?, pair.get(1)?);
                    let rank = self.merge_ranks.get(&(a.clone(), b.clone()))?;
                    Some((*rank, a.clone(), b.clone()))
                })
                .min_by_key(|(rank, _, _)| *rank);
            let Some((_, first, second)) = best else {
                break;
            };
            let mut new_word = Vec::with_capacity(word.len());
            let mut i = 0;
            while i < word.len() {
                let Some(current) = word.get(i) else { break };
                if *current == first && word.get(i + 1) == Some(&second) {
                    new_word.push(format!("{first}{second}"));
                    i += 2;
                } else {
                    new_word.push(current.clone());
                    i += 1;
                }
            }
            word = new_word;
            if word.len() == 1 {
                break;
            }
        }
        word
    }

    #[must_use]
    pub fn decode(&self, tokens: &[i64]) -> String {
        let token_strings: Vec<&str> = tokens
            .iter()
            .filter_map(|id| self.id_to_token.get(id).map(String::as_str))
            .collect();
        let mut decoded = String::new();
        let mut current: Vec<&str> = Vec::new();
        for token in token_strings {
            if self.added_tokens.iter().any(|t| t.content == token) {
                if !current.is_empty() {
                    decoded.push_str(&self.byte_level_decode(&current));
                    current.clear();
                }
                decoded.push_str(token);
            } else {
                current.push(token);
            }
        }
        if !current.is_empty() {
            decoded.push_str(&self.byte_level_decode(&current));
        }
        self.clean_up(&decoded)
    }

    fn byte_level_decode(&self, tokens: &[&str]) -> String {
        let bytes: Vec<u8> = tokens
            .concat()
            .chars()
            .filter_map(|c| self.byte_decoder.get(&c).copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn clean_up(&self, text: &str) -> String {
        if !self.clean_up_tokenization_spaces {
            return text.to_string();
        }
        let mut result = text.to_string();
        for (from, to) in [
            (" .", "."),
            (" ?", "?"),
            (" !", "!"),
            (" ,", ","),
            (" ' ", "'"),
            (" n't", "n't"),
            (" 'm", "'m"),
            (" 's", "'s"),
            (" 've", "'ve"),
            (" 're", "'re"),
        ] {
            result = replacing_occurrences(&result, from, to);
        }
        result
    }

    #[must_use]
    pub const fn start_token_id(&self) -> i64 {
        self.bos_token_id
    }

    #[must_use]
    pub const fn end_token_id(&self) -> i64 {
        self.eos_token_id
    }

    #[must_use]
    pub const fn vocab_size(&self) -> usize {
        6000
    }
}

enum Section<'a> {
    Added(i64),
    Text(&'a str),
}
