pub mod candidate;
pub mod charset;
mod choices;
pub mod clauses;
mod corrections;
mod counts;
mod dates;
pub mod dictionary_sync;
mod digits;
pub mod engine;
mod history;
#[cfg(feature = "zenzai")]
mod idle_release;
mod model_fetch;
pub mod neural_model;
pub mod proofread;
pub mod reading;
pub mod rewrite;
mod selections;
#[cfg(feature = "zenzai")]
pub mod sentence_model;
pub mod service;
pub mod settings;
pub mod settings_app;
pub mod typo;
pub mod user_dictionary_cache;
pub mod user_words;

/// `path` と、書きかけの一時ファイル（拡張子が `temporary`）を消す。無いファイルは消えたとみなし、
/// 片方が消せなくても残りを消して、最初の失敗を返す。
fn remove_with_temporary(path: &std::path::Path, temporary: &str) -> std::io::Result<()> {
    let mut removed = Ok(());
    for path in [path.to_path_buf(), path.with_extension(temporary)] {
        if let Err(error) = std::fs::remove_file(path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                removed = removed.and(Err(error));
            }
        }
    }
    removed
}
