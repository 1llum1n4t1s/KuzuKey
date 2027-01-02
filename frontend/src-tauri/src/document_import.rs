use std::collections::HashSet;
use std::path::Path;

use document_words::{docx, pptx, xlsx, Finder, FoundWord};
use serde::Serialize;
use shared::user_dictionary::UserWord;

use crate::dictionary_transfer::decode;

const MAX_CHARS: usize = 1_000_000;
const MAX_WORDS: usize = 300;

#[derive(Debug, Serialize)]
pub struct DocumentPreview {
    pub words: Vec<DocumentWord>,
    pub max: usize,
    pub unread: Vec<UnreadPages>,
}

#[derive(Debug, Serialize)]
pub struct UnreadPages {
    pub name: String,
    pub pages: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct DocumentWord {
    pub word: String,
    pub reading: String,
    pub count: usize,
    pub uncertain: bool,
}

pub const EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "pdf", "docx", "pptx", "xlsx", "xlsm",
];

pub fn text(name: &str, bytes: Vec<u8>, unread: &mut Vec<UnreadPages>) -> Result<String, String> {
    let lower = name.to_ascii_lowercase();
    let text = match lower.rsplit('.').next().unwrap_or_default() {
        "pdf" => crate::pdf_process::text(&bytes, MAX_CHARS).map(|pdf| {
            if !pdf.unread.is_empty() {
                unread.push(UnreadPages {
                    name: name.to_string(),
                    pages: pdf.unread,
                });
            }
            pdf.text
        }),
        "docx" => docx::text(&bytes),
        "pptx" => pptx::text(&bytes),
        "xlsx" | "xlsm" => xlsx::text(&bytes, MAX_CHARS),
        _ => decode(&bytes).map(|(text, _)| text).ok_or_else(|| {
            "文字コードを判別できませんでした。UTF-8・UTF-16（BOM 付き）・Shift_JIS のファイルを選んでください"
                .to_string()
        }),
    };
    text.map_err(|reason| format!("{name}: {reason}"))
}

pub fn check_length(chars: usize) -> Result<(), String> {
    if chars > MAX_CHARS {
        return Err(format!(
            "文章が長すぎます。1 度に調べられるのは {} 万字までです",
            MAX_CHARS / 10_000
        ));
    }
    Ok(())
}

pub fn preview(
    text: &str,
    unread: Vec<UnreadPages>,
    current: &[UserWord],
    dictionary: &Path,
) -> Result<DocumentPreview, String> {
    check_length(text.chars().count())?;
    let mut finder = Finder::load(dictionary).map_err(|error| {
        shared::log_error!("Failed to load the dictionary: {error}");
        "変換辞書を読めませんでした。KuzuKey をインストールし直してください".to_string()
    })?;
    let registered: HashSet<&str> = current.iter().map(|word| word.word.as_str()).collect();
    let words = finder
        .find(text, MAX_WORDS, |word| !registered.contains(word))
        .into_iter()
        .map(|found| {
            let FoundWord {
                word,
                reading,
                count,
                uncertain,
            } = found;
            DocumentWord {
                word,
                reading,
                count,
                uncertain,
            }
        })
        .collect();
    Ok(DocumentPreview {
        words,
        max: MAX_WORDS,
        unread,
    })
}
