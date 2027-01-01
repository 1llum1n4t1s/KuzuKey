//! ニューラル変換のモデルの取得（docs/agents/mitsume-model.md）。有効にした利用者の PC が、配布元から取得する。
//! 全部のファイルがそろうまでは `<名前>.part` のフォルダーに置き、検証してから名前を変える。変換エンジンは、
//! フォルダーがあれば使える物とみなす。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rewrite::download::{self, FetchError, Progress};
use rewrite::model::{self, Spec};
use shared::proto::GetRewriteStatusResponse;

use crate::model_fetch::ModelFetch;
use crate::settings::neural_enabled;

/// モデルを置くフォルダーの名前。取得する物を変えたら、名前も変える
const FOLDER: &str = "mitsume-v1";

macro_rules! file {
    ($repository:literal, $folder:literal, $name:literal, $size:literal, $sha256:literal) => {
        (
            $folder,
            Spec {
                url: concat!("https://huggingface.co/sizumita/", $repository, "/", $name),
                file_name: $name,
                size: $size,
                sha256: $sha256,
                retry_wait: Duration::from_secs(2),
            },
        )
    };
}

/// 置くフォルダーと、取得するファイル（Apache License 2.0。リビジョンを固定する）。
/// `scripts/Build-Model.ps1` と合わせる。空き容量は 1 つずつ確かめるので、いちばん大きいものを先に取る。
const FILES: [(&str, Spec); 7] = [
    file!(
        "mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8",
        "medium",
        "model.safetensors",
        442_977_872,
        "672ab473614efece38238f03e98df313440d09c7c424b7c693aba9372316f85b"
    ),
    file!(
        "mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8",
        "",
        "lexicon.dict",
        157_521_310,
        "d4bc2913c05dc6ef3133aea5f803853003175331b14c408ed58cc01d8feec583"
    ),
    file!(
        "mitsume-v1-nano/resolve/439969321d08f1a198bb0ce77cb933d98b35bd3f",
        "nano",
        "model.safetensors",
        19_763_268,
        "1033a6026f485999dbfff62eac9aed7956bcdbcb2ab6f8a6eace09eb7d6f9a79"
    ),
    file!(
        "mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8",
        "",
        "english.dat",
        5_660_506,
        "53247a324f0baeb0da71999aabc991f364fc407209b1587fc9ab28263114e7e3"
    ),
    file!(
        "mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8",
        "",
        "vocab.json",
        51_838,
        "14cc2904402d95ee037070133d0964663d34145d189dbc9997950d4d8c577bb7"
    ),
    file!(
        "mitsume-v1-nano/resolve/439969321d08f1a198bb0ce77cb933d98b35bd3f",
        "nano",
        "config.json",
        5_399,
        "4eb058ebef9c0089b3802c73b163e7cd06eeaf9b7590e7e19475766f7349f2ca"
    ),
    file!(
        "mitsume-v1-medium/resolve/45bda2ec1a10bc71b407940744a03b692f7b5fe8",
        "medium",
        "config.json",
        5_219,
        "f01c1af6daf9289586228464d5ac788912e57901ae71af11856d1b3ec7d75aec"
    ),
];

/// モデルの置き場所（`%LOCALAPPDATA%\KuzuKey\models\mitsume-v1`）。
pub fn directory() -> Option<PathBuf> {
    model::directory().map(|models| models.join(FOLDER))
}

/// この実行ファイルと CPU で変換できる。
fn supported() -> bool {
    cfg!(feature = "zenzai") && shared::cpu_supports_zenzai()
}

/// 次に確かめるとき、ハッシュを取り直させる。
#[cfg(feature = "zenzai")]
pub(crate) fn distrust(directory: &Path) {
    for (folder, spec) in &FILES {
        model::distrust(spec, &directory.join(folder));
    }
}

/// `directory` のファイルの大きさと更新日時。取り直したかを見分ける。
#[cfg(feature = "zenzai")]
pub(crate) fn stamp(directory: &Path) -> Vec<Option<(u64, std::time::SystemTime)>> {
    FILES
        .iter()
        .map(|(folder, spec)| {
            let file = std::fs::metadata(directory.join(folder).join(spec.file_name)).ok()?;
            Some((file.len(), file.modified().ok()?))
        })
        .collect()
}

/// `directory` に全部のファイルがあり、どれも正しいか。違うファイルは消す。
fn complete(
    files: &[(&str, Spec)],
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<bool, FetchError> {
    if !directory.is_dir() {
        return Ok(false);
    }
    let mut complete = true;
    for (folder, spec) in files {
        complete &= download::verify(spec, &directory.join(folder), cancelled, progress)?;
    }
    Ok(complete)
}

/// `files` を全部そろえて検証し、`directory` に置く。
fn fetch(
    files: &[(&str, Spec)],
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<(), FetchError> {
    if complete(files, directory, cancelled, progress)? {
        return Ok(());
    }
    let storage = |_: io::Error| FetchError::Storage;
    let staging = directory.with_extension("part");
    if directory.exists() {
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(storage)?;
        }
        rename(directory, &staging, cancelled)?;
    }
    let mut done = 0;
    for (folder, spec) in files {
        download::fetch(
            spec,
            &staging.join(folder),
            cancelled,
            &|current| match current {
                Progress::Resuming(received) => progress(Progress::Resuming(done + received)),
                Progress::Downloading(received) => progress(Progress::Downloading(done + received)),
                Progress::Verifying => progress(Progress::Verifying),
            },
        )?;
        done += spec.size;
    }
    rename(&staging, directory, cancelled)
}

/// フォルダーの名前を変える。取得した直後のファイルをウイルス対策ソフトなどが開いていると失敗するので、少し待って
/// やり直す。
fn rename(from: &Path, to: &Path, cancelled: &dyn Fn() -> bool) -> Result<(), FetchError> {
    for _ in 0..20 {
        if std::fs::rename(from, to).is_ok() {
            return Ok(());
        }
        if cancelled() {
            return Err(FetchError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    std::fs::rename(from, to).map_err(|_| FetchError::Storage)
}

/// モデルの取得を受け持つ。
pub struct NeuralModel {
    settings_file: Option<PathBuf>,
    /// モデルのフォルダー。無ければ取得できない
    directory: Option<PathBuf>,
    model: Arc<ModelFetch>,
}

impl NeuralModel {
    /// 取得のスレッドを始める。有効ならすぐ、モデルを確かめて、無ければ取得する。`arrived` は、モデルがそろう
    /// たびに、そのスレッドで呼ぶ。読み込めなければ `false` を返す。
    pub fn start(
        settings_file: Option<PathBuf>,
        arrived: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        let enabled = neural_enabled(settings_file.as_deref()).unwrap_or(false);
        let total = FILES.iter().map(|(_, spec)| spec.size).sum();
        let model = Arc::new(ModelFetch::new("conversion", total, enabled));
        let directory = directory();
        match &directory {
            None => model.fail_without_a_place(),
            Some(directory) if supported() => {
                let (model, file, directory) =
                    (Arc::clone(&model), settings_file.clone(), directory.clone());
                let spawned = std::thread::Builder::new()
                    .name("neural-model".to_string())
                    .spawn(move || {
                        model.run(
                            &|| {
                                model.apply_setting(|| neural_enabled(file.as_deref()));
                            },
                            &|cancelled, progress| fetch(&FILES, &directory, cancelled, progress),
                            &arrived,
                        );
                    });
                if let Err(error) = spawned {
                    shared::log_error!("Failed to start the model download thread: {error}");
                }
            }
            Some(_) => {}
        }
        Self {
            settings_file,
            directory,
            model,
        }
    }

    /// 設定が変わったかもしれない。無効なら取得をやめる。
    pub fn config_changed(&self) {
        self.model
            .apply_setting(|| neural_enabled(self.settings_file.as_deref()));
        self.model.wake();
    }

    /// `retry` は、失敗した取得をもう一度始める。
    pub fn status(&self, retry: bool) -> GetRewriteStatusResponse {
        #[cfg(feature = "zenzai")]
        if self
            .directory
            .as_deref()
            .is_some_and(crate::sentence_model::failed)
        {
            self.model.mark_broken();
        }
        #[cfg(not(feature = "zenzai"))]
        let _ = &self.directory;
        self.model.status(supported(), retry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::cell::RefCell;

    fn spec(name: &'static str, content: &[u8]) -> Spec {
        let hex: String = Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Spec {
            // つながらない宛先。手元にそろったファイルは取りに行かないことも確かめる
            url: "http://127.0.0.1:1/model",
            file_name: name,
            size: content.len() as u64,
            sha256: hex.leak(),
            retry_wait: Duration::from_millis(1),
        }
    }

    fn files() -> [(&'static str, Spec); 2] {
        [
            ("large", spec("model.bin", b"0123456789")),
            ("", spec("words.bin", b"abc")),
        ]
    }

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kuzukey-neural-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn model(&self) -> PathBuf {
            self.0.join("model-v1")
        }

        fn write(&self, folder: &str, path: &str, content: &[u8]) {
            let path = self.0.join(folder).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run(place: &Place) -> Result<(), FetchError> {
        fetch(&files(), &place.model(), &|| false, &|_| {})
    }

    #[test]
    fn the_folder_appears_only_when_every_file_is_there() {
        let place = Place::new("staging");
        place.write("model-v1.part", "large/model.bin", b"0123456789");
        assert_eq!(run(&place), Err(FetchError::Network));
        assert!(!place.model().exists());

        place.write("model-v1.part", "words.bin", b"abc");
        assert_eq!(run(&place), Ok(()));
        assert!(place.model().join("large/model.bin").is_file());
        assert!(place.model().join("words.bin").is_file());
        assert!(!place.0.join("model-v1.part").exists());
        assert_eq!(run(&place), Ok(()));
    }

    #[test]
    fn a_broken_file_is_fetched_again_and_the_others_are_kept() {
        let place = Place::new("broken");
        place.write("model-v1", "large/model.bin", b"0123456789");
        place.write("model-v1", "words.bin", b"abd");
        assert_eq!(run(&place), Err(FetchError::Network));
        assert!(!place.model().exists());
        let staging = place.0.join("model-v1.part");
        assert!(staging.join("large/model.bin").is_file());
        assert!(!staging.join("words.bin").exists());

        place.write("model-v1.part", "words.bin", b"abc");
        assert_eq!(run(&place), Ok(()));
        assert!(place.model().join("words.bin").is_file());
    }

    #[test]
    fn the_progress_counts_the_files_already_there() {
        let place = Place::new("progress");
        place.write("model-v1.part", "large/model.bin", b"0123456789");
        place.write("model-v1.part", "words.bin.part", b"ab");
        let seen = RefCell::new(Vec::new());
        let result = fetch(&files(), &place.model(), &|| false, &|progress| {
            seen.borrow_mut().push(progress);
        });
        assert_eq!(result, Err(FetchError::Network));
        assert!(seen.borrow().contains(&Progress::Resuming(12)));
    }

    #[test]
    #[ignore = "配布元から約 630 MB を取得する"]
    fn the_real_files_are_fetched() {
        let directory = PathBuf::from(std::env::var("KUZUKEY_FETCH_TO").expect("KUZUKEY_FETCH_TO"));
        assert_eq!(fetch(&FILES, &directory, &|| false, &|_| {}), Ok(()));
        assert_eq!(complete(&FILES, &directory, &|| false, &|_| {}), Ok(true));
    }
}
