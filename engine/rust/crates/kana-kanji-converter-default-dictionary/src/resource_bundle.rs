use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub const RESOURCE_BUNDLE_NAME: &str =
    "AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle";

pub const DICTIONARY_DIRECTORY_NAME: &str = "Dictionary";

pub const EMOJI_DICTIONARY_DIRECTORY_NAME: &str = "EmojiDictionary";

pub const EMOJI_DICTIONARY_FILE_NAME: &str = "emoji_all_E16.0.txt";

#[derive(Debug)]
pub enum DefaultDictionaryError {
    ExecutablePathUnavailable(io::Error),
    ResourceBundleNotFound { searched: Vec<PathBuf> },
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceBundle {
    root: PathBuf,
}

impl ResourceBundle {
    pub fn locate() -> Result<Self, DefaultDictionaryError> {
        let executable =
            std::env::current_exe().map_err(DefaultDictionaryError::ExecutablePathUnavailable)?;
        let directories: Vec<PathBuf> = executable
            .parent()
            .map(|directory| vec![directory.to_path_buf()])
            .unwrap_or_default();
        Self::locate_in(&directories)
    }

    pub fn locate_next_to(main_bundle_directory: &Path) -> Result<Self, DefaultDictionaryError> {
        Self::locate_in(&[main_bundle_directory.to_path_buf()])
    }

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

    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn dictionary_directory(&self) -> PathBuf {
        self.root.join(DICTIONARY_DIRECTORY_NAME)
    }

    #[must_use]
    pub fn emoji_dictionary_file(&self) -> PathBuf {
        self.root
            .join(EMOJI_DICTIONARY_DIRECTORY_NAME)
            .join(EMOJI_DICTIONARY_FILE_NAME)
    }
}
