//! 文書から、ユーザー辞書に足す言葉を探す。言葉の拾い方と読みの付け方は `crates/document-words`。
//!
//! ここはファイルの選択と読み込みには触れない（変換辞書は読む）。それは lib.rs のコマンドが行う。

use std::collections::HashSet;
use std::path::Path;

use document_words::{docx, pdf, pptx, xlsx, Finder, FoundWord};
use serde::Serialize;
use shared::user_dictionary::UserWord;

use crate::dictionary_transfer::decode;

/// 1 度に調べる文字数の上限。多いと待ち時間が長くなる
const MAX_CHARS: usize = 1_000_000;
/// 画面に出す言葉の数の上限。回数の多い順
const MAX_WORDS: usize = 300;

/// 追加する前に、画面で確かめる内容。
#[derive(Debug, Serialize)]
pub struct DocumentPreview {
    pub words: Vec<DocumentWord>,
    /// `words` に出す数の上限。
    pub max: usize,
    /// 読めなかったページがある文書。
    pub unread: Vec<UnreadPages>,
}

#[derive(Debug, Serialize)]
pub struct UnreadPages {
    pub name: String,
    /// 1 から数えたページ
    pub pages: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct DocumentWord {
    pub word: String,
    pub reading: String,
    pub count: usize,
    /// 読みが違うかもしれない。
    pub uncertain: bool,
}

/// 選べるファイルの拡張子。
pub const EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "pdf", "docx", "pptx", "xlsx", "xlsm",
];

/// ファイルの中身を文章にする。PDF と Office の文書は拡張子で見分け、ほかはテキストとして読む。
/// 読めなかったページは `unread` に足す。
pub fn text(name: &str, bytes: Vec<u8>, unread: &mut Vec<UnreadPages>) -> Result<String, String> {
    let lower = name.to_ascii_lowercase();
    let text = match lower.rsplit('.').next().unwrap_or_default() {
        "pdf" => pdf::text(bytes, MAX_CHARS).map(|pdf| {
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

/// 調べる文章の長さ（字数）を確かめる。ファイルを読み足すたびにも呼ぶ。
pub fn check_length(chars: usize) -> Result<(), String> {
    if chars > MAX_CHARS {
        return Err(format!(
            "文章が長すぎます。1 度に調べられるのは {} 万字までです",
            MAX_CHARS / 10_000
        ));
    }
    Ok(())
}

/// 文章から言葉を探す。登録済みの言葉は除く。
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
