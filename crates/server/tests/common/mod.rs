//! 配布するものと同じ辞書を使うための共通部分。

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kuzukey_server::engine::{Engine, EnginePaths};

/// 設定と学習データを置く一時フォルダー。終わったら消す。
/// 使う Engine やサービスより先に変数を宣言する（先に落としてから、フォルダーを消すため）。
#[allow(dead_code)]
pub struct Home(PathBuf);

#[allow(dead_code)]
impl Home {
    /// `settings` は settings.json の中身。
    pub fn new(name: &str, settings: &str) -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("kuzukey-{name}-{}-{serial}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let home = Self(directory);
        std::fs::write(home.settings_file(), settings).unwrap();
        home
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn settings_file(&self) -> PathBuf {
        self.0.join("settings.json")
    }

    pub fn engine(&self) -> Engine {
        Engine::new(paths("", Some(self.settings_file()))).unwrap()
    }

    /// `model`（モデルのフォルダー）を指定した、このフォルダーを持つ Engine。
    pub fn into_engine(self, model: impl Into<PathBuf>) -> TempEngine {
        let engine = Engine::new(paths(model, Some(self.settings_file()))).unwrap();
        TempEngine { engine, home: self }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 一時フォルダーの設定を使う Engine。欄の順に、Engine を落としてからフォルダーを消す。
#[allow(dead_code)]
pub struct TempEngine {
    engine: Engine,
    pub home: Home,
}

impl Deref for TempEngine {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.engine
    }
}

impl DerefMut for TempEngine {
    fn deref_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

/// リポジトリのフォルダー。別の PC で測るときは、必要なファイルを同じ配置で置いた場所を `KUZUKEY_TEST_ROOT` で渡す。
pub fn root() -> PathBuf {
    std::env::var_os("KUZUKEY_TEST_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    )
}

/// `scripts/Build-Dictionary.ps1` が作った辞書。
pub fn dictionary_directory() -> PathBuf {
    let directory = root().join("target/dictionary/Dictionary");
    assert!(
        directory.join("scoring.json").is_file(),
        "変換辞書がありません。先に scripts/Build-Dictionary.ps1 を実行してください"
    );
    directory
}

#[allow(dead_code)]
pub fn paths(model_directory: impl Into<PathBuf>, settings_file: Option<PathBuf>) -> EnginePaths {
    EnginePaths {
        dictionary_directory: dictionary_directory(),
        emoji_dictionary_file: root().join(
            "engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt",
        ),
        model_directory: model_directory.into(),
        history_file: settings_file
            .as_deref()
            .map(|file| file.with_file_name("history.json")),
        settings_file,
    }
}
