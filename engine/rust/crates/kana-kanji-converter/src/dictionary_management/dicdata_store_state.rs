//! `DictionaryManagement/DicdataStoreState.swift`
//!
//! 元は参照型（`final class`）で、`DicdataStore` のメソッドが引数に取って書き換える。
//! Rust では `&mut DicdataStoreState` で受ける。
//!
//! 移していない: 非推奨の `updateIfRequired(options:)`（`ConvertRequestOptions` が ConverterAPI にあり、
//! 引数で個別の更新関数を呼ぶだけなので、同じ更新は `update_*` を直接呼べば足りる）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use swift_utils::nfc;

use super::data_structure::Louds;
use super::entry::{DicdataElement, DicdataElementMetadata};
use super::learning_memory::{Clock, LearningConfig, LearningManager, LearningMemoryError};
use super::learning_type::LearningType;
use crate::conversion_algorithms::{PostCompositionPredictionCandidate, PredictionType};
use crate::converter_api::{Candidate, KeyboardLanguage};

/// `final class DicdataStoreState`
pub struct DicdataStoreState {
    pub keyboard_language: KeyboardLanguage,
    dynamic_user_dictionary: Vec<DicdataElement>,
    /// `dynamic_user_dictionary` の各要素の `ruby` を NFC にしたもの（同じ並び）。照合のたびに正規化しないため。
    dynamic_user_dictionary_nfc_rubies: Vec<String>,
    dynamic_user_shortcuts: Vec<DicdataElement>,
    pub learning_memory_manager: LearningManager,

    pub user_dictionary_url: Option<PathBuf>,

    user_dictionary_has_loaded: bool,
    user_dictionary_louds: Option<Arc<Louds>>,
    /// ユーザー辞書のシャードのバイト列。`user_dictionary_louds` と同じ寿命で捨てる。
    user_dictionary_shards: Mutex<HashMap<String, Arc<[u8]>>>,

    // user_shortcuts 辞書
    user_shortcuts_has_loaded: bool,
    user_shortcuts_louds: Option<Arc<Louds>>,

    memory_has_loaded: bool,
    memory_louds: Option<Arc<Louds>>,
    /// 学習記憶のシャード（`memory{N}.loudstxt3`）のバイト列。`memory_louds` と同じ寿命で捨てる。
    memory_shards: Mutex<HashMap<String, Arc<[u8]>>>,
    static_conversion_cache_eligibility: Option<bool>,
    /// [`ConvertRequestOptions::weak_one_off_katakana`](crate::converter_api::ConvertRequestOptions)
    pub(crate) weak_one_off_katakana: bool,
}

impl DicdataStoreState {
    /// `init(dictionaryURL:)`（時計は実際の時刻）
    #[must_use]
    pub fn new(dictionary_url: &Path) -> Self {
        Self::with_learning_memory_manager(LearningManager::new(dictionary_url))
    }

    /// `init(dictionaryURL:)`（学習の時計を指定する）
    #[must_use]
    pub fn with_clock(dictionary_url: &Path, clock: Clock) -> Self {
        Self::with_learning_memory_manager(LearningManager::with_clock(dictionary_url, clock))
    }

    fn with_learning_memory_manager(learning_memory_manager: LearningManager) -> Self {
        Self {
            keyboard_language: KeyboardLanguage::JaJP,
            dynamic_user_dictionary: Vec::new(),
            dynamic_user_dictionary_nfc_rubies: Vec::new(),
            dynamic_user_shortcuts: Vec::new(),
            learning_memory_manager,
            user_dictionary_url: None,
            user_dictionary_has_loaded: false,
            user_dictionary_louds: None,
            user_dictionary_shards: Mutex::new(HashMap::new()),
            user_shortcuts_has_loaded: false,
            user_shortcuts_louds: None,
            memory_has_loaded: false,
            memory_louds: None,
            memory_shards: Mutex::new(HashMap::new()),
            static_conversion_cache_eligibility: None,
            weak_one_off_katakana: true,
        }
    }

    #[must_use]
    pub fn dynamic_user_dictionary(&self) -> &[DicdataElement] {
        &self.dynamic_user_dictionary
    }

    /// 動的ユーザ辞書のうち、`ruby` と正規等価（NFC で一致）な読みを持つ要素（辞書の順）。
    pub fn dynamic_user_dictionary_matching(
        &self,
        ruby: &str,
    ) -> impl Iterator<Item = &DicdataElement> {
        let target = nfc(ruby).into_owned();
        self.dynamic_user_dictionary
            .iter()
            .zip(&self.dynamic_user_dictionary_nfc_rubies)
            .filter(move |(_, element_ruby)| **element_ruby == target)
            .map(|(element, _)| element)
    }

    #[must_use]
    pub fn dynamic_user_shortcuts(&self) -> &[DicdataElement] {
        &self.dynamic_user_shortcuts
    }

    /// `memoryURL`
    #[must_use]
    pub fn memory_url(&self) -> Option<PathBuf> {
        self.learning_memory_manager.config().memory_url.clone()
    }

    #[must_use]
    pub fn user_dictionary_has_loaded(&self) -> bool {
        self.user_dictionary_has_loaded
    }

    #[must_use]
    pub fn user_dictionary_louds(&self) -> Option<Arc<Louds>> {
        self.user_dictionary_louds.clone()
    }

    #[must_use]
    pub fn user_shortcuts_has_loaded(&self) -> bool {
        self.user_shortcuts_has_loaded
    }

    #[must_use]
    pub fn user_shortcuts_louds(&self) -> Option<Arc<Louds>> {
        self.user_shortcuts_louds.clone()
    }

    #[must_use]
    pub fn memory_has_loaded(&self) -> bool {
        self.memory_has_loaded
    }

    #[must_use]
    pub fn memory_louds(&self) -> Option<Arc<Louds>> {
        self.memory_louds.clone()
    }

    /// 学習記憶のシャード（`{file_id}.loudstxt3`）のバイト列。初回だけディスクから読み、
    /// `memory_louds` を捨てるとき（保存・リセット・忘却）に一緒に捨てる。
    /// 読めなかったときは何も覚えず `None` を返す（呼び出し側が従来どおりファイルを読み直す）。
    #[must_use]
    pub fn memory_shard(&self, file_id: &str) -> Option<Arc<[u8]>> {
        let memory_url = self.memory_url()?;
        let mut shards = self
            .memory_shards
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(shard) = shards.get(file_id) {
            return Some(Arc::clone(shard));
        }
        let data =
            crate::file_system::read(&memory_url.join(format!("{file_id}.loudstxt3"))).ok()?;
        let shard: Arc<[u8]> = Arc::from(data);
        shards.insert(file_id.to_owned(), Arc::clone(&shard));
        Some(shard)
    }

    /// ユーザー辞書のシャード（`user{N}.loudstxt3`・`user_shortcuts{N}.loudstxt3`）のバイト列。
    /// 初回だけディスクから読み、`update_user_dictionary_url` で LOUDS を捨てるときに一緒に捨てる。
    /// 読めなかったときは何も覚えず `None` を返す（呼び出し側が従来どおりファイルを読み直す）。
    #[must_use]
    pub fn user_dictionary_shard(&self, file_id: &str) -> Option<Arc<[u8]>> {
        let user_dictionary_url = self.user_dictionary_url.as_deref()?;
        let mut shards = self
            .user_dictionary_shards
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(shard) = shards.get(file_id) {
            return Some(Arc::clone(shard));
        }
        let path = user_dictionary_url.join(format!("{file_id}.loudstxt3"));
        let data = crate::file_system::read(&path).ok()?;
        let shard: Arc<[u8]> = Arc::from(data);
        shards.insert(file_id.to_owned(), Arc::clone(&shard));
        Some(shard)
    }

    /// `updateUserDictionaryURL(_:forceReload:)`
    pub fn update_user_dictionary_url(&mut self, new_url: &Path, force_reload: bool) {
        if self.user_dictionary_url.as_deref() != Some(new_url) || force_reload {
            self.user_dictionary_url = Some(new_url.to_path_buf());
            self.user_dictionary_shards
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            self.static_conversion_cache_eligibility = None;
            self.clear_reading_values();
            self.user_dictionary_louds = None;
            self.user_dictionary_has_loaded = false;
            self.user_shortcuts_louds = None;
            self.user_shortcuts_has_loaded = false;
        }
    }

    /// `updateKeyboardLanguage(_:)`
    pub fn update_keyboard_language(&mut self, new_language: KeyboardLanguage) {
        if self.keyboard_language != new_language {
            self.clear_reading_values();
        }
        self.keyboard_language = new_language;
    }

    pub(crate) fn update_weak_one_off_katakana(&mut self, weak: bool) {
        if self.weak_one_off_katakana != weak {
            self.clear_reading_values();
        }
        self.weak_one_off_katakana = weak;
    }

    /// 学習の外の、[`LearningManager`] が覚えた経路の点（ADR-053）に効くものが変わったときに捨てる
    fn clear_reading_values(&mut self) {
        self.learning_memory_manager.reading_values.clear();
    }

    /// `updateLearningConfig(_:)`
    pub fn update_learning_config(&mut self, new_config: LearningConfig) {
        if *self.learning_memory_manager.config() != new_config {
            self.static_conversion_cache_eligibility = None;
            let updated = self.learning_memory_manager.update_config(new_config);
            if updated {
                self.reset_memory_louds_cache();
            }
        }
    }

    /// `updateMemoryLOUDS(_:)`
    pub fn update_memory_louds(&mut self, new_louds: Option<Arc<Louds>>) {
        self.memory_louds = new_louds;
        self.memory_has_loaded = true;
        self.memory_shards
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// `updateUserDictionaryLOUDS(_:)`
    pub fn update_user_dictionary_louds(&mut self, new_louds: Option<Arc<Louds>>) {
        self.user_dictionary_louds = new_louds;
        self.user_dictionary_has_loaded = true;
    }

    /// `updateUserShortcutsLOUDS(_:)`
    pub fn update_user_shortcuts_louds(&mut self, new_louds: Option<Arc<Louds>>) {
        self.user_shortcuts_louds = new_louds;
        self.user_shortcuts_has_loaded = true;
    }

    /// `importDynamicUserDictionary(_:shortcuts:)`
    pub fn import_dynamic_user_dictionary(
        &mut self,
        dicdata: Vec<DicdataElement>,
        shortcuts: Vec<DicdataElement>,
    ) {
        self.static_conversion_cache_eligibility = None;
        self.clear_reading_values();
        self.dynamic_user_dictionary = dicdata;
        for element in &mut self.dynamic_user_dictionary {
            element.metadata = DicdataElementMetadata::IS_FROM_USER_DICTIONARY;
        }
        self.dynamic_user_dictionary_nfc_rubies = self
            .dynamic_user_dictionary
            .iter()
            .map(|element| nfc(&element.ruby).into_owned())
            .collect();
        self.dynamic_user_shortcuts = shortcuts;
        for element in &mut self.dynamic_user_shortcuts {
            element.metadata = DicdataElementMetadata::IS_FROM_USER_DICTIONARY;
        }
    }

    /// 辞書状態を跨いで変換結果を共有しても安全かを返す。
    ///
    /// 学習・動的辞書・永続ユーザ辞書のいずれかが有効な場合は、同じ入力でも
    /// 候補列が変わり得るため共有しない。
    pub fn can_share_static_conversion_results(&mut self) -> bool {
        if let Some(eligibility) = self.static_conversion_cache_eligibility {
            return eligibility;
        }
        if self.learning_memory_manager.config().learning_type != LearningType::Nothing
            || !self.dynamic_user_dictionary.is_empty()
            || !self.dynamic_user_shortcuts.is_empty()
        {
            self.static_conversion_cache_eligibility = Some(false);
            return false;
        }
        let Some(user_dictionary_url) = &self.user_dictionary_url else {
            self.static_conversion_cache_eligibility = Some(true);
            return true;
        };
        let user_dictionary_files = [
            "user.loudschars2",
            "user.louds",
            "user_shortcuts.loudschars2",
            "user_shortcuts.louds",
        ];
        let mut has_user_dictionary_file = false;
        for name in user_dictionary_files {
            match user_dictionary_url.join(name).try_exists() {
                Ok(exists) => has_user_dictionary_file |= exists,
                // あるかどうかを調べられないときは、共有せず、答えも覚えない
                Err(_) => return false,
            }
        }
        self.static_conversion_cache_eligibility = Some(!has_user_dictionary_file);
        !has_user_dictionary_file
    }

    fn reset_memory_louds_cache(&mut self) {
        self.memory_louds = None;
        self.memory_has_loaded = false;
        self.memory_shards
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// `saveMemory()`
    ///
    /// # Errors
    /// 保存できないとき。
    pub fn save_memory(&mut self) -> Result<(), LearningMemoryError> {
        let saved = self.learning_memory_manager.save();
        // 失敗しても、ファイルは書き換わっていることがある
        if !matches!(saved, Ok(false)) {
            self.reset_memory_louds_cache();
        }
        saved.map(|_| ())
    }

    /// 使わなくなった学習のファイルを消し、読み込み済みのシャードを捨てる（本家に無い。ADR-052）。
    ///
    /// # Errors
    /// 消せないとき。
    pub fn remove_stale_learning_files(&mut self) -> std::io::Result<()> {
        if self.learning_memory_manager.remove_stale_files()? {
            self.reset_memory_louds_cache();
        }
        Ok(())
    }

    /// `resetMemory()`
    ///
    /// # Errors
    /// 消せないとき。
    pub fn reset_memory(&mut self) -> std::io::Result<()> {
        let reset = self.learning_memory_manager.reset_memory();
        self.reset_memory_louds_cache();
        reset
    }

    /// `forgetMemory(_:)`
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき。
    pub fn forget_memory(&mut self, candidate: &Candidate) -> Result<(), LearningMemoryError> {
        let forgotten = self.learning_memory_manager.forget_memory(&candidate.data);
        self.reset_memory_louds_cache();
        forgotten
    }

    /// 読みも同じものだけを忘れる（本家に無い）
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき。
    pub fn forget_memory_of_reading(
        &mut self,
        candidate: &Candidate,
    ) -> Result<(), LearningMemoryError> {
        let forgotten = self
            .learning_memory_manager
            .forget_memory_of_reading(&candidate.data);
        self.reset_memory_louds_cache();
        forgotten
    }

    /// 学習を反映する（`updateLearningData(_:with: DicdataElement?)`）
    pub fn update_learning_data(
        &mut self,
        candidate: &Candidate,
        previous: Option<&DicdataElement>,
    ) {
        // 学習対象外の候補は無視
        if !candidate.is_learning_target {
            return;
        }
        if let Some(previous) = previous {
            if self.learning_memory_manager.counts_once {
                // 前の語はもう覚えているので、つないで覚えるときにだけ使う
                self.learning_memory_manager
                    .update_with_part(std::slice::from_ref(previous), &candidate.data);
                return;
            }
            let data: Vec<DicdataElement> = std::iter::once(previous.clone())
                .chain(candidate.data.iter().cloned())
                .collect();
            self.learning_memory_manager.update(&data);
        } else {
            self.learning_memory_manager.update(&candidate.data);
        }
    }

    /// 予測変換に基づいて学習を反映する（`updateLearningData(_:with: PostCompositionPredictionCandidate)`）
    pub fn update_learning_data_with_prediction(
        &mut self,
        candidate: &Candidate,
        prediction_candidate: &PostCompositionPredictionCandidate,
    ) {
        // 学習対象外の候補は無視
        if !candidate.is_learning_target {
            return;
        }
        match &prediction_candidate.prediction_type {
            PredictionType::Additional { data } => {
                self.learning_memory_manager
                    .update_with_part(&candidate.data, data);
            }
            PredictionType::Replacement {
                target_data,
                replacement_data,
            } => {
                // `dropLast(k)` は k が要素数より大きければ空になる
                let keep = candidate.data.len().saturating_sub(target_data.len());
                let kept: Vec<DicdataElement> = candidate.data.iter().take(keep).cloned().collect();
                self.learning_memory_manager
                    .update_with_part(&kept, replacement_data);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 覚えた経路の点（ADR-053）は、学習とユーザー辞書を変えると残らない
    #[test]
    fn reading_values_are_dropped_when_what_they_are_made_of_changes() {
        let dropped = |change: &dyn Fn(&mut DicdataStoreState)| {
            let mut state = DicdataStoreState::new(Path::new("no-dictionary"));
            state.update_learning_config(LearningConfig {
                learning_type: LearningType::InputAndOutput,
                max_memory_count: 16,
                memory_url: None,
            });
            state
                .learning_memory_manager
                .reading_values
                .insert("ヨミ".to_owned(), Some((-1.0, "読み".to_owned())));
            change(&mut state);
            state.learning_memory_manager.reading_values.is_empty()
        };
        assert!(dropped(&|state| state.learning_memory_manager.update(&[])));
        assert!(dropped(&|state| {
            assert!(state.learning_memory_manager.forget_memory(&[]).is_ok());
        }));
        assert!(dropped(&|state| assert!(state.reset_memory().is_ok())));
        assert!(dropped(
            &|state| state.update_user_dictionary_url(Path::new("user"), false)
        ));
        assert!(dropped(&|state| {
            state.import_dynamic_user_dictionary(Vec::new(), Vec::new());
        }));
        assert!(dropped(
            &|state| state.update_keyboard_language(KeyboardLanguage::EnUS)
        ));
        assert!(dropped(&|state| state.update_weak_one_off_katakana(false)));
    }
}
