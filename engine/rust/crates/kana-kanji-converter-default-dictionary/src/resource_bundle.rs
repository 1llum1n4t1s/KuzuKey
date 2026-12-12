//! `Bundle.module`（`KanaKanjiConverterModuleWithDefaultDictionary` の資源バンドル）の解決。
//!
//! Swift 6.4.3 の Windows で実測した SwiftPM（`swift build`、ビルドは `.build/out`）の
//! `resource_bundle_accessor.swift` と同じ探し方にする。
//!
//! - バンドル名は `AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle`
//!   （パッケージ名と対象名を `_` でつなぎ、`.bundle` を付ける。`.resources` ではない）。
//! - 探す場所は `Bundle.main.resourceURL`、`Bundle(for:).resourceURL`、`Bundle.main.bundleURL` の順。
//!   Windows の実行ファイルでは3つとも実行ファイルのあるフォルダー（`Bundle.main.bundleURL` は
//!   `GetModuleFileName` から決まり、作業フォルダーや起動の仕方に左右されない）。
//! - 各場所の直下の `<バンドル名>.bundle` が **フォルダーなら** 採用する（中身は見ない。空のフォルダーでも採用、
//!   同名のファイルは不採用）。ビルド時の絶対パスへの退避は無い。環境変数 `PACKAGE_RESOURCE_BUNDLE_PATH` は
//!   `DEBUG` ビルドだけで、release では無視される。
//! - どこにも無いと `fatalError`（Windows では終了コード `0xC000001D`）。Rust は [`DefaultDictionaryError`]。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// 資源バンドルのフォルダー名。
pub const RESOURCE_BUNDLE_NAME: &str =
    "AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle";

/// 標準辞書のフォルダー名（資源バンドルの直下）。
pub const DICTIONARY_DIRECTORY_NAME: &str = "Dictionary";

/// 絵文字辞書のフォルダー名（資源バンドルの直下）。
pub const EMOJI_DICTIONARY_DIRECTORY_NAME: &str = "EmojiDictionary";

/// 絵文字辞書のファイル名（Windows の分岐は常にこれ。iOS・macOS の OS 版による切り替えは移していない）。
pub const EMOJI_DICTIONARY_FILE_NAME: &str = "emoji_all_E16.0.txt";

/// 標準辞書・絵文字辞書を探せなかったとき（元の Swift では `fatalError`）。
#[derive(Debug)]
pub enum DefaultDictionaryError {
    /// 実行ファイルの場所を取れなかった（`Bundle.main` を決められない）。
    ExecutablePathUnavailable(io::Error),
    /// どの探す場所の直下にも資源バンドルのフォルダーが無い。
    ResourceBundleNotFound {
        /// 探した場所（バンドル名を付ける前のフォルダー）。
        searched: Vec<PathBuf>,
    },
}

impl fmt::Display for DefaultDictionaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExecutablePathUnavailable(error) => {
                write!(f, "could not get the executable path: {error}")
            }
            Self::ResourceBundleNotFound { searched } => {
                write!(f, "unable to find bundle named {RESOURCE_BUNDLE_NAME} in:")?;
                for directory in searched {
                    write!(f, " {}", directory.display())?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for DefaultDictionaryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ExecutablePathUnavailable(error) => Some(error),
            Self::ResourceBundleNotFound { .. } => None,
        }
    }
}

/// 資源バンドルのフォルダー（`Bundle.module.resourceURL` に当たる。Windows ではバンドルのフォルダーそのもの）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceBundle {
    root: PathBuf,
}

impl ResourceBundle {
    /// `Bundle.module`: 実行中の実行ファイルのあるフォルダーから資源バンドルを探す。
    ///
    /// # Errors
    /// 実行ファイルの場所を取れないとき、またはバンドルが無いとき。
    pub fn locate() -> Result<Self, DefaultDictionaryError> {
        let executable =
            std::env::current_exe().map_err(DefaultDictionaryError::ExecutablePathUnavailable)?;
        // 親が無い（ルート）なら探す場所が無いので、空の候補にして「見つからない」にする。
        let directories: Vec<PathBuf> = executable
            .parent()
            .map(|directory| vec![directory.to_path_buf()])
            .unwrap_or_default();
        Self::locate_in(&directories)
    }

    /// 実行ファイルのあるフォルダーを指定して探す（`Bundle.main.bundleURL` に当たる）。
    ///
    /// # Errors
    /// バンドルが無いとき。
    pub fn locate_next_to(main_bundle_directory: &Path) -> Result<Self, DefaultDictionaryError> {
        Self::locate_in(&[main_bundle_directory.to_path_buf()])
    }

    /// 探す場所を順に調べ、直下の `<バンドル名>` がフォルダーである最初のものを返す
    /// （`Bundle.init(url:)` と同じく、中身は見ない）。
    ///
    /// # Errors
    /// どこにも無いとき。
    pub fn locate_in(directories: &[PathBuf]) -> Result<Self, DefaultDictionaryError> {
        for directory in directories {
            let candidate = directory.join(RESOURCE_BUNDLE_NAME);
            if candidate.is_dir() {
                return Ok(Self { root: candidate });
            }
        }
        Err(DefaultDictionaryError::ResourceBundleNotFound {
            searched: directories.to_vec(),
        })
    }

    /// 資源バンドルのフォルダーを直接指定する（配布物での置き場所を呼び出し側が決めるとき）。
    /// 存在は確かめない。
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 資源バンドルのフォルダー。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 標準辞書のフォルダー（`<バンドル>/Dictionary`。存在は確かめない。元も確かめない）。
    #[must_use]
    pub fn dictionary_directory(&self) -> PathBuf {
        self.root.join(DICTIONARY_DIRECTORY_NAME)
    }

    /// 絵文字辞書のファイル（`<バンドル>/EmojiDictionary/emoji_all_E16.0.txt`。存在は確かめない）。
    #[must_use]
    pub fn emoji_dictionary_file(&self) -> PathBuf {
        self.root
            .join(EMOJI_DICTIONARY_DIRECTORY_NAME)
            .join(EMOJI_DICTIONARY_FILE_NAME)
    }
}
