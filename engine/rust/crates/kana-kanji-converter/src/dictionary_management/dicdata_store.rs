//! `DictionaryManagement/DicdataStore.swift`
//!
//! 元は参照型（`final class`）で、内部のキャッシュを `private var` で書き換える。Rust では `&mut self` で受ける。
//! 状態（`DicdataStoreState`）も `&mut` で渡す。
//!
//! 順序について（RULES.md、ADR-010）: Swift の `Dictionary` / `Set` の列挙順は不定なので、出力に届く所は
//! 「最初に現れた順」の `IndexMap` で置き換えた。該当は `targetLOUDS`、`dynamicDicdata`、`stringToInfo`、
//! `getDicdataFromLoudstxt3` のシャード分け、`Set(prefixIndices)`。Swift 側は実行ごとに順序が変わり得るので、
//! 呼び出し側とテストは集合として比べる。

#[cfg(all(test, windows))]
#[path = "read_failure_tests.rs"]
mod read_failure_tests;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use swift_utils::{
    Character, StringUtils, character_count, characters, debug, has_prefix_string, nfc,
};

use super::affinity::{Affinity, LeftWords, Role};
use super::data_structure::{
    DictionaryBuilder, Louds, Loudstxt3Builder, MovingTowardPrefixSearchHelper,
};
use super::dicdata_store_state::DicdataStoreState;
use super::dicdata_tables::{NOT_PREDICTION_USABLE, WEAK_RELATING_SYMBOL_GROUPS};
use super::entry::{CIDData, DicdataElement, DicdataElementMetadata, MIDData};
use super::learning_memory::LongTermLearningMemory;
use super::left_context::LeftContext;
use super::numeric_table::NUMERIC_RANGES;
use super::scoring::Scoring;
use super::spell_out::spell_out;
use super::trap::{at, at_mut, at_ref, sub, sub_from, to_index, unwrap_or_trap};
use super::typo_correction::{ProcessRange, TypoCorrectionGenerator, TypoGeneratorItem};
use crate::PValue;
use crate::conversion_algorithms::{LatticeIndex, LatticeNode, LatticeRange};
use crate::converter_api::{Candidate, KeyboardLanguage};
use crate::input_management::ComposingText;
use swift_utils::data_utils::to_array;

/// 半角・全角の対応表（`fullwidthToHalfwidth` と `halfwidthToFullwidth`）
type WidthTables = (HashMap<Character, Character>, HashMap<Character, Character>);

/// `CCLatter`
#[derive(Clone, Debug)]
pub struct CCLatter {
    pub former: usize,
    cc_line: Option<Arc<[PValue]>>,
}

impl CCLatter {
    /// `get(_:)`
    #[must_use]
    pub fn get(&self, latter: usize) -> PValue {
        self.cc_line.as_ref().map_or(-25.0, |line| at(line, latter))
    }
}

/// `lookupDicdata` の `inputRange` / `surfaceRange`: `(startIndex, endIndexRange)`
pub type IndexRange = (usize, Option<Range<usize>>);

/// `movingTowardPrefixSearch` の戻り値
pub struct PrefixSearchResult {
    pub string_to_info: IndexMap<Vec<Character>, (LatticeIndex, PValue)>,
    pub indices: Vec<(String, Vec<usize>)>,
    pub temporary_memory_dicdata: Vec<DicdataElement>,
}

/// 検索に使う LOUDS と、その `MovingTowardPrefixSearchHelper` の状態
struct TargetLouds {
    /// 辞書に最初に入れた元の文字列（元の `targetLOUDS` が保持するキー）
    original_key: String,
    louds: Arc<Louds>,
    indices: Vec<(usize, usize)>,
    stack: Vec<(usize, u8)>,
}

/// `UnifiedGenerator.SurfaceGenerator`
struct SurfaceGenerator {
    surface: Vec<Character>,
    range: ProcessRange,
    current_index: usize,
}

impl SurfaceGenerator {
    fn new(surface: Vec<Character>, range: ProcessRange) -> Self {
        let current_index = range.right_index_range.start;
        Self {
            surface,
            range,
            current_index,
        }
    }

    fn set_unreachable_path(&mut self, target: &[Character]) {
        let suffix = sub_from(&self.surface, self.range.left_index);
        let mut matched = 0;
        for (index, t) in target.iter().enumerate() {
            let Some(s) = suffix.get(index) else {
                break;
            };
            if s != t {
                return;
            }
            matched += 1;
        }
        if matched == target.len() {
            // new upper boundを計算
            let current_lower_bound = self.range.right_index_range.start;
            let current_upper_bound = self.range.right_index_range.end;
            let target_upper_bound = self.range.left_index + target.len();
            self.range.right_index_range = current_lower_bound.min(target_upper_bound)
                ..current_upper_bound.min(target_upper_bound);
        }
    }

    fn next_item(&mut self) -> Option<TypoGeneratorItem> {
        if self.current_index < self.surface.len()
            && self.current_index < self.range.right_index_range.end
        {
            let current = self.current_index;
            self.current_index += 1;
            let characters = sub(&self.surface, self.range.left_index..current + 1).to_vec();
            return Some((characters, (LatticeIndex::Surface(current), 0.0)));
        }
        None
    }
}

/// `UnifiedGenerator`
#[derive(Default)]
struct UnifiedGenerator {
    typo_correction_generator: Option<TypoCorrectionGenerator>,
    surface_generator: Option<SurfaceGenerator>,
}

impl UnifiedGenerator {
    fn set_unreachable_path(&mut self, target: &[Character]) {
        if let Some(generator) = &mut self.typo_correction_generator {
            generator.set_unreachable_path(target);
        }
        if let Some(generator) = &mut self.surface_generator {
            generator.set_unreachable_path(target);
        }
    }

    fn next_item(&mut self) -> Option<TypoGeneratorItem> {
        if let Some(next) = self
            .surface_generator
            .as_mut()
            .and_then(SurfaceGenerator::next_item)
        {
            return Some(next);
        }
        if let Some(next) = self
            .typo_correction_generator
            .as_mut()
            .and_then(TypoCorrectionGenerator::next_item)
        {
            return Some(next);
        }
        None
    }
}

/// `public final class DicdataStore`
pub struct DicdataStore {
    cc_parsed: Vec<bool>,
    cc_lines: HashMap<usize, Arc<[PValue]>>,
    mm_value: Vec<PValue>,

    loudses: HashMap<String, Arc<Louds>>,
    loudstxts: HashMap<String, Vec<u8>>,
    imported_loudses: HashSet<String>,
    chars_id: HashMap<Character, u8>,

    /// 辞書のエントリの最大長さ
    pub maxlength: usize,
    /// この値以下のスコアを持つエントリは積極的に無視する
    pub threshold: PValue,
    mid_count: usize,
    cid_count: usize,

    dictionary_url: PathBuf,
    /// 文末につながる点数を足すか（ADR-035）
    eos: bool,
    /// 単語どうしの相性（ADR-036）
    affinity: Affinity,
    /// 学習した語に足す点数（ADR-037）
    pub(super) learned: PValue,
    /// いま変換している読みの左にある、確定した文の終わり（ADR-038）
    pub(super) left: Option<Arc<LeftContext>>,
    /// 直前に計算した `left`。同じ文の続きを変換する間、使い回す
    pub(super) last_left: Option<Arc<LeftContext>>,
    /// 打った読みごとの、標準の辞書の予測（ADR-046）。(読み, 読みがちょうど同じ語も含めるか) で引く
    word_predictions: HashMap<(String, bool), WordPredictions>,
    /// 読み取りの失敗で読めていない、起動時のファイル（ADR-062）
    unread_char_id: bool,
    unread_mm: bool,
    unread_scoring: bool,
    /// 読み直して失敗したあと、次に読み直す時刻
    reread_after: Option<Instant>,
}

/// 起動時のファイルの読み直しに失敗したあと、空ける間
const REREAD_INTERVAL: Duration = Duration::from_secs(5);

/// 点の高い順の予測の語
type WordPredictions = Arc<[(PValue, DicdataElement)]>;

/// 標準の辞書の予測を、読みごとに覚える数
const WORD_PREDICTION_CACHE_LIMIT: usize = 32;

/// 覚える読みの数の上限。超えたら、引くのが重い 1 字の読みの分だけを残して捨てる
const WORD_PREDICTION_CACHE_READINGS: usize = 1024;

// 覚えた語の点の上限と、読み全体が覚えた語 1 つのときの加点（ADR-053）
const LEARNED_MARGIN: PValue = 0.5;
const LEARNED_MARGIN_PER_CHARACTER: PValue = 0.5;
/// 学習なしでも同じ表記になる語の上限に足す分の割合（ADR-058）
const UNCHANGED_MARGIN_RATE: PValue = 0.5;
const LEARNED_INPUT_PER_CHARACTER: PValue = 1.0;

/// 辞書のキー（`String` の `==` は正規等価なので NFC にそろえる）
fn key_of(string: &str) -> String {
    nfc(string).into_owned()
}

impl DicdataStore {
    /// `init(dictionaryURL:preloadDictionary:)`
    #[must_use]
    pub fn new(dictionary_url: &Path, preload_dictionary: bool) -> Self {
        let failures = crate::file_system::read_failures();
        let scoring = Scoring::load(dictionary_url);
        let unread_scoring = failures != crate::file_system::read_failures();
        let mut store = Self {
            cc_parsed: vec![false; CIDData::extended_count()],
            cc_lines: HashMap::new(),
            mm_value: Vec::new(),
            loudses: HashMap::new(),
            loudstxts: HashMap::new(),
            imported_loudses: HashSet::new(),
            chars_id: HashMap::new(),
            maxlength: 20,
            threshold: scoring.threshold,
            mid_count: 502,
            cid_count: CIDData::extended_count(),
            dictionary_url: dictionary_url.to_path_buf(),
            eos: scoring.eos,
            affinity: scoring.affinity,
            learned: scoring.learned,
            left: None,
            last_left: None,
            word_predictions: HashMap::new(),
            unread_char_id: false,
            unread_mm: false,
            unread_scoring,
            reread_after: None,
        };
        store.setup(preload_dictionary);
        store
    }

    /// 初期化時のセットアップ用の関数。プロパティリストを読み込み、連接確率リストを読み込んで行分割し保存しておく。
    fn setup(&mut self, preload_dictionary: bool) {
        self.read_char_id(true);
        self.read_mm(true);
        if preload_dictionary {
            self.preload_dictionary();
        }
    }

    /// `charID.chid` が読み取りの失敗で読めていないか
    pub(crate) fn char_table_unread(&self) -> bool {
        self.unread_char_id
    }

    /// `louds/charID.chid` を読む。読めたら `true`
    fn read_char_id(&mut self, wait: bool) -> bool {
        let char_id_url = self.dictionary_url.join("louds/charID.chid");
        let failures = crate::file_system::read_failures();
        let read = crate::file_system::retry_read(wait, || {
            crate::file_system::read_to_string_utf8(&char_id_url)
        });
        self.unread_char_id = failures != crate::file_system::read_failures();
        match read {
            Ok(string) => {
                self.chars_id = DictionaryBuilder::char_id_map(&string);
                true
            }
            Err(error) => {
                debug!(
                    "Error: louds/charID.chidが存在しません。このエラーは深刻ですが、テスト時には無視できる場合があります。Description:",
                    error
                );
                false
            }
        }
    }

    /// `mm.binary` を読む。読めなければ点数をすべて 0 にして `false`
    fn read_mm(&mut self, wait: bool) -> bool {
        let mm_url = self.dictionary_url.join("mm.binary");
        let failures = crate::file_system::read_failures();
        let read = crate::file_system::retry_read(wait, || fs::read(&mm_url));
        self.unread_mm = failures != crate::file_system::read_failures();
        match read {
            Ok(binary_data) => {
                self.mm_value = to_array::<f32>(&binary_data);
                true
            }
            Err(error) => {
                debug!(
                    "Error: mm.binaryが存在しません。このエラーは深刻ですが、テスト時には無視できる場合があります。Description:",
                    error
                );
                self.mm_value = vec![0.0; self.mid_count * self.mid_count];
                false
            }
        }
    }

    /// 起動時に読み取りの失敗で読めなかったファイルを、待たずに 1 回だけ読み直す（ADR-062）。
    /// 失敗したら `REREAD_INTERVAL` の間は読まない（`now` なら間を待たない）。
    /// どれかを置き換えたら、それから作った値を捨てて `true`
    pub(crate) fn reread_startup_files(
        &mut self,
        state: &mut DicdataStoreState,
        now: bool,
    ) -> bool {
        let pending = |store: &Self, state: &DicdataStoreState| {
            store.unread_char_id
                || store.unread_mm
                || store.unread_scoring
                || state.learning_memory_manager.unread_char2_u8.is_some()
        };
        if !pending(self, state)
            || !now
                && self
                    .reread_after
                    .is_some_and(|after| Instant::now() < after)
        {
            return false;
        }
        let mut replaced = state.learning_memory_manager.reread_char2_u8();
        if self.unread_char_id {
            replaced |= self.read_char_id(false);
        }
        if self.unread_mm {
            replaced |= self.read_mm(false);
        }
        if self.unread_scoring {
            let failures = crate::file_system::read_failures();
            let scoring = Scoring::load_with(&self.dictionary_url, false);
            self.unread_scoring = failures != crate::file_system::read_failures();
            if !self.unread_scoring {
                self.threshold = scoring.threshold;
                self.eos = scoring.eos;
                self.affinity = scoring.affinity;
                self.learned = scoring.learned;
                state.learning_memory_manager.counts_once = self.uses_scoring();
                replaced = true;
            }
        }
        self.reread_after = pending(self, state).then(|| Instant::now() + REREAD_INTERVAL);
        if replaced {
            self.word_predictions.clear();
            self.last_left = None;
            state.learning_memory_manager.reading_values.clear();
        }
        replaced
    }

    /// ファイルI/Oの遅延を減らすために、辞書を事前に読み込む関数。
    fn preload_dictionary(&mut self) {
        let Ok(entries) = fs::read_dir(self.dictionary_url.join("louds")) else {
            return;
        };
        let urls: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .collect();
        for url in urls {
            let identifier = url
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let path_ext = url
                .extension()
                .map(|extension| extension.to_string_lossy().into_owned())
                .unwrap_or_default();
            match path_ext.as_str() {
                "louds" => {
                    // userやmemoryは実行中に更新される場合があるため、キャッシュから除外
                    if identifier == "user" || identifier == "memory" {
                        continue;
                    }
                    if let Some(louds) = Louds::load(&identifier, &self.dictionary_url) {
                        self.loudses.insert(key_of(&identifier), Arc::new(louds));
                    } else {
                        self.loudses.remove(&key_of(&identifier));
                    }
                }
                "loudstxt3" => {
                    if let Ok(data) = fs::read(&url) {
                        self.loudstxts.insert(key_of(&identifier), data);
                    } else {
                        debug!("Error: Could not load loudstxt3 file at", url.display());
                    }
                }
                _ => {}
            }
        }
    }

    /// `prepareState()`
    #[must_use]
    pub fn prepare_state(&self) -> DicdataStoreState {
        let mut state = DicdataStoreState::new(&self.dictionary_url);
        state.learning_memory_manager.counts_once = self.uses_scoring();
        state
    }

    /// ユーザー辞書の語を、LOUDS のファイルに書ける語と書けない語に分ける（どちらも元の順）。
    ///
    /// 書けないのは、タブを含む・読みが空、読みに `charID.chid` に無い文字がある、`charID.chid` を
    /// 読めていない、同じ読み（正規等価）の語が loudstxt3 の件数の上限（65535）を超えた分。
    /// 書けない語は動的ユーザー辞書に入れる。
    #[must_use]
    pub fn split_user_dictionary_entries(
        &self,
        entries: Vec<DicdataElement>,
    ) -> (Vec<DicdataElement>, Vec<DicdataElement>) {
        const MAX_ROWS_PER_RUBY: usize = u16::MAX as usize;
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut writable = Vec::new();
        let mut others = Vec::new();
        for entry in entries {
            let fits = !self.chars_id.is_empty()
                && Loudstxt3Builder::is_valid_text(&entry.ruby, &entry.word)
                && characters(&entry.ruby)
                    .iter()
                    .all(|character| self.chars_id.contains_key(character));
            if fits {
                let count = counts.entry(key_of(&entry.ruby)).or_insert(0);
                if *count < MAX_ROWS_PER_RUBY {
                    *count += 1;
                    writable.push(entry);
                    continue;
                }
            }
            others.push(entry);
        }
        (writable, others)
    }

    /// ユーザー辞書を LOUDS の形で `directory` に書く。空でない方だけ書く（`user` と `user_shortcuts`）。
    /// 語は `split_user_dictionary_entries` で書けると分かったものを渡す。
    ///
    /// # Errors
    /// ファイルの書き込みに失敗したとき。
    pub fn export_user_dictionary(
        &self,
        words: &[DicdataElement],
        shortcuts: &[DicdataElement],
        directory: &Path,
    ) -> io::Result<()> {
        for (entries, base_name) in [(words, "user"), (shortcuts, "user_shortcuts")] {
            if !entries.is_empty() {
                DictionaryBuilder::export_dictionary(
                    entries,
                    directory,
                    base_name,
                    false,
                    &self.chars_id,
                    None,
                )?;
            }
        }
        Ok(())
    }

    /// `character2charId(_:)`
    #[must_use]
    pub fn character2char_id(&self, character: &Character) -> u8 {
        self.chars_id.get(character).copied().unwrap_or(u8::MAX)
    }

    /// 文字列の各文字を文字IDにする（`map(self.character2charId(_:))`）
    fn char_ids_of(&self, string: &str) -> Vec<u8> {
        characters(string)
            .iter()
            .map(|character| self.character2char_id(character))
            .collect()
    }

    /// ペナルティ関数。文字数で決める。
    #[must_use]
    pub fn get_penalty(data: &DicdataElement) -> PValue {
        -2.0 / character_count(&data.word) as PValue
    }

    /// 計算時に利用。無視すべきデータかどうか。
    pub(crate) fn should_be_removed_value(&self, value: PValue, word_count: usize) -> bool {
        let d = value - self.threshold;
        if d < 0.0 {
            return true;
        }
        // dは正
        -2.0 / (word_count as PValue) < -d
    }

    /// 覚えた語は、上限で抑えた点（ADR-053）が閾値を下回っても候補に残す。本家の辞書では点を抑えない
    fn keeps_learned(&self, data: &DicdataElement) -> bool {
        self.learned != 0.0 && data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
    }

    /// ラティスのノードを捨てるかどうか。覚えた語と、その後ろの部分は残す
    pub(crate) fn should_be_removed_node(&self, node: &LatticeNode) -> bool {
        let learned = self.learned != 0.0 && node.from_learned || self.keeps_learned(&node.data);
        !learned && self.should_be_removed_value(node.data.value(), node.word_count())
    }

    /// 計算時に利用。無視すべきデータかどうか。
    #[must_use]
    pub fn should_be_removed(&self, data: &DicdataElement) -> bool {
        if self.keeps_learned(data) {
            return false;
        }
        let d = data.value() - self.threshold;
        if d < 0.0 {
            return true;
        }
        Self::get_penalty(data) < -d
    }

    /// `loadLOUDS(query:state:)`
    pub fn load_louds(&mut self, query: &str, state: &mut DicdataStoreState) -> Option<Arc<Louds>> {
        if query == "user" {
            if state.user_dictionary_has_loaded() {
                return state.user_dictionary_louds();
            }
            // 読めなかったときは何も覚えず、次の打鍵で読み直す（`user_shortcuts`・`memory`・標準も同じ）
            let loaded = match state.user_dictionary_url.as_deref() {
                Some(url) => Louds::try_load_user(url, "user").ok()?,
                None => None,
            };
            if let Some(louds) = loaded {
                let louds = Arc::new(louds);
                state.update_user_dictionary_louds(Some(Arc::clone(&louds)));
                return Some(louds);
            }
            state.update_user_dictionary_louds(None);
            debug!(
                "Error: ユーザ辞書のloudsファイルの読み込みに失敗しましたが、このエラーは深刻ではありません。"
            );
        }
        if query == "user_shortcuts" {
            if state.user_shortcuts_has_loaded() {
                return state.user_shortcuts_louds();
            }
            let loaded = match state.user_dictionary_url.as_deref() {
                Some(url) => Louds::try_load_user(url, "user_shortcuts").ok()?,
                None => None,
            };
            if let Some(louds) = loaded {
                let louds = Arc::new(louds);
                state.update_user_shortcuts_louds(Some(Arc::clone(&louds)));
                return Some(louds);
            }
            state.update_user_shortcuts_louds(None);
            debug!(
                "Error: ユーザショートカット辞書のloudsファイルの読み込みに失敗しましたが、このエラーは深刻ではありません。"
            );
        }
        if query == "memory" {
            if state.memory_has_loaded() {
                return state.memory_louds();
            }
            let loaded = match state.memory_url() {
                Some(url) => Louds::try_load_user(&url, "memory").ok()?,
                None => None,
            };
            if let Some(louds) = loaded {
                let louds = Arc::new(louds);
                state.update_memory_louds(Some(Arc::clone(&louds)));
                return Some(louds);
            }
            state.update_memory_louds(None);
            debug!(
                "Error: ユーザ辞書のloudsファイルの読み込みに失敗しましたが、このエラーは深刻ではありません。"
            );
        }

        // ここから先は元の実装でも user / user_shortcuts / memory の失敗後に落ちてくる（標準辞書の同名ファイルを探す）。
        let key = nfc(query);
        if self.imported_loudses.contains(&*key) {
            return self.loudses.get(&*key).cloned();
        }

        // 一部のASCII文字は共通のエスケープ関数で処理する
        let identifier = DictionaryBuilder::escaped_identifier(query);

        // 先読みはファイル名（エスケープ後）をキーにするので、あれば文字のキーへ移して使う。
        // user などはエスケープで変わらないので、今までどおり読み直す
        let preloaded = (identifier != query)
            .then(|| self.loudses.remove(&identifier))
            .flatten();
        let loaded = match preloaded {
            Some(louds) => Some(louds),
            None => Louds::try_load(&identifier, &self.dictionary_url)
                .ok()?
                .map(Arc::new),
        };
        if let Some(louds) = loaded {
            self.loudses.insert(key.to_string(), Arc::clone(&louds));
            self.imported_loudses.insert(key.into_owned());
            Some(louds)
        } else {
            // このケースでもinsertは行う
            self.imported_loudses.insert(key.into_owned());
            debug!(
                "Error: IDが識別子のloudsファイルの読み込みに失敗しました。",
                identifier, query
            );
            None
        }
    }

    /// 完全一致検索を行う関数。
    ///
    /// 入力の文字ID列がLOUDS内のノードと完全一致する場合、そのノードのインデックスを返す。
    /// 一致しない場合は空の配列を返す。
    pub fn perfect_matching_search(
        &mut self,
        query: &str,
        char_ids: &[u8],
        state: &mut DicdataStoreState,
    ) -> Vec<usize> {
        let Some(louds) = self.load_louds(query, state) else {
            return Vec::new();
        };
        louds.search_node_index(char_ids).into_iter().collect()
    }

    /// 標準の辞書で、読み（カタカナ）が `ruby` と同じ語（本家に無い）
    pub fn standard_words(
        &mut self,
        ruby: &str,
        state: &mut DicdataStoreState,
    ) -> Vec<DicdataElement> {
        let chars = characters(ruby);
        let Some(first) = chars.first() else {
            return Vec::new();
        };
        let ids: Vec<u8> = chars.iter().map(|c| self.character2char_id(c)).collect();
        let indices = self.perfect_matching_search(first.as_str(), &ids, state);
        let mut words = self.get_dicdata_from_loudstxt3(first.as_str(), &indices, state);
        words.retain(|word| word.ruby == ruby);
        words
    }

    /// ユーザー辞書の、読み（カタカナ）が `ruby` と同じ語（本家に無い）
    pub fn user_words(&mut self, ruby: &str, state: &mut DicdataStoreState) -> Vec<DicdataElement> {
        let ids = self.char_ids_of(ruby);
        let indices = self.perfect_matching_search("user", &ids, state);
        let mut words = self.get_dicdata_from_loudstxt3("user", &indices, state);
        words.extend(state.dynamic_user_dictionary().iter().cloned());
        words.retain(|word| nfc(&word.ruby) == nfc(ruby));
        words
    }

    /// ユーザショートカット辞書から、rubyと完全一致するエントリを抽出して`DicdataElement`列を返す
    pub fn get_perfect_matched_user_shortcuts_dicdata(
        &mut self,
        ruby: &str,
        state: &mut DicdataStoreState,
    ) -> Vec<DicdataElement> {
        let mut results: Vec<DicdataElement> = state
            .dynamic_user_shortcuts()
            .iter()
            .filter(|element| nfc(&element.ruby) == nfc(ruby))
            .cloned()
            .collect();
        let char_ids = self.char_ids_of(ruby);
        let indices = self.perfect_matching_search("user_shortcuts", &char_ids, state);
        if indices.is_empty() {
            return results;
        }
        results.extend(self.get_dicdata_from_loudstxt3("user_shortcuts", &indices, state));
        results
    }

    /// `movingTowardPrefixSearch(...)`
    pub fn moving_toward_prefix_search(
        &mut self,
        composing_text: &ComposingText,
        input_process_range: Option<ProcessRange>,
        surface_process_range: Option<ProcessRange>,
        use_memory: bool,
        need_typo_correction: bool,
        state: &mut DicdataStoreState,
    ) -> PrefixSearchResult {
        let mut generator = UnifiedGenerator::default();
        if let Some(surface_process_range) = surface_process_range {
            generator.surface_generator = Some(SurfaceGenerator::new(
                characters(&composing_text.convert_target().to_katakana()),
                surface_process_range,
            ));
        }
        // Register TypoCorrectionGenerator only when typo correction is enabled
        if let Some(input_process_range) = input_process_range
            && need_typo_correction
        {
            generator.typo_correction_generator = Some(TypoCorrectionGenerator::new(
                composing_text.input(),
                input_process_range,
            ));
        }
        let mut target_louds: IndexMap<String, TargetLouds> = IndexMap::new();
        let mut string_to_info: Vec<TypoGeneratorItem> = Vec::new();
        // 動的辞書（一時学習データ、動的ユーザ辞書）から取り出されたデータ
        let mut dynamic_dicdata: IndexMap<usize, Vec<DicdataElement>> = IndexMap::new();
        // ジェネレータを舐める
        while let Some((characters, info)) = generator.next_item() {
            let Some(first_character) = characters.first() else {
                continue;
            };
            let char_ids: Vec<u8> = characters
                .iter()
                .map(|character| self.character2char_id(character))
                .collect();
            let keys: &[&str] = if use_memory {
                &[first_character.as_str(), "user", "memory"]
            } else {
                &[first_character.as_str(), "user"]
            };
            let mut updated = false;
            let mut available_max_index = 0;
            for &key in keys {
                let map_key = nfc(key);
                if !target_louds.contains_key(&*map_key)
                    && let Some(louds) = self.load_louds(key, state)
                {
                    target_louds.insert(
                        map_key.to_string(),
                        TargetLouds {
                            original_key: key.to_string(),
                            louds,
                            indices: Vec::new(),
                            stack: Vec::new(),
                        },
                    );
                }
                let Some(slot) = target_louds.get_mut(&*map_key) else {
                    continue;
                };
                let louds = Arc::clone(&slot.louds);
                let mut helper = MovingTowardPrefixSearchHelper::new(&louds);
                helper.indices = std::mem::take(&mut slot.indices);
                helper.stack = std::mem::take(&mut slot.stack);
                let result = helper.update(&char_ids);
                slot.indices = helper.indices;
                slot.stack = helper.stack;
                updated = updated || result.0;
                available_max_index = available_max_index.max(result.1);
            }
            // 短期記憶についてはこの位置で処理する
            let (temporary_dicdata, temporary_available_max_index) = state
                .learning_memory_manager
                .moving_toward_prefix_search_on_temporary_memory(&char_ids, 0..usize::MAX);
            updated = updated || !temporary_dicdata.is_empty();
            available_max_index = available_max_index.max(temporary_available_max_index);
            for (depth, dicdata) in temporary_dicdata {
                for data in dicdata {
                    if info.1 == 0.0 {
                        // 元の実装では、ペナルティが0のとき、この後の調整済みの追加と合わせて2回追加される
                        dynamic_dicdata.entry(depth).or_default().push(data.clone());
                    }
                    let ratio = at(Self::penalty_ratio(), to_index(CIDData::base(data.lcid)));
                    let p_unit: PValue = Self::get_penalty(&data) / 2.0; // 負の値
                    let adjust = p_unit * info.1 * ratio;
                    if self
                        .should_be_removed_value(data.value() + adjust, character_count(&data.ruby))
                    {
                        continue;
                    }
                    dynamic_dicdata
                        .entry(depth)
                        .or_default()
                        .push(data.adjusted_data(adjust));
                }
            }
            if !state.dynamic_user_dictionary().is_empty() {
                // 動的ユーザ辞書にデータがある場合、この位置で処理する
                let katakana_string: String = characters
                    .iter()
                    .map(Character::as_str)
                    .collect::<String>()
                    .to_katakana();
                let dynamic_user_dict_result =
                    Self::get_match_dynamic_user_dict(&katakana_string, state);
                updated = updated || !dynamic_user_dict_result.is_empty();
                // 辞書の前方一致が途切れた先まで読みが続く単語がある場合、探索を打ち切らない
                let katakana_count = character_count(&katakana_string);
                if state.dynamic_user_dictionary().iter().any(|element| {
                    character_count(&element.ruby) > katakana_count
                        && has_prefix_string(&element.ruby, &katakana_string)
                }) {
                    updated = true;
                    available_max_index = available_max_index.max(characters.len() - 1);
                }
                for data in dynamic_user_dict_result {
                    let depth = characters.len();
                    if info.1 == 0.0 {
                        dynamic_dicdata.entry(depth).or_default().push(data);
                    } else {
                        let ratio = at(Self::penalty_ratio(), to_index(CIDData::base(data.lcid)));
                        let p_unit: PValue = Self::get_penalty(&data) / 2.0; // 負の値
                        let adjust = p_unit * info.1 * ratio;
                        if self.should_be_removed_value(
                            data.value() + adjust,
                            character_count(&data.ruby),
                        ) {
                            continue;
                        }
                        dynamic_dicdata
                            .entry(depth)
                            .or_default()
                            .push(data.adjusted_data(adjust));
                    }
                }
            }
            if available_max_index < characters.len() - 1 {
                // 到達不可能だったパスを通知
                generator.set_unreachable_path(sub(&characters, 0..available_max_index + 2));
            }
            if updated {
                string_to_info.push((characters, info));
            }
        }
        let min_count = string_to_info
            .iter()
            .map(|(characters, _)| characters.len())
            .min()
            .unwrap_or(0);
        // `Dictionary(_:uniquingKeysWith:)`
        let mut unique_string_to_info: IndexMap<Vec<Character>, (LatticeIndex, PValue)> =
            IndexMap::new();
        for (characters, info) in string_to_info {
            if let Some(existing) = unique_string_to_info.get_mut(&characters) {
                let (lhs, rhs) = (*existing, info);
                *existing = if lhs.1 < rhs.1 {
                    lhs
                } else if lhs.1 == rhs.1 {
                    match (lhs.0, rhs.0) {
                        // どっちでもいい
                        (LatticeIndex::Input(_), LatticeIndex::Input(_))
                        | (LatticeIndex::Surface(_), LatticeIndex::Surface(_)) => lhs,
                        // surfaceIndexを優先
                        (LatticeIndex::Surface(_), LatticeIndex::Input(_)) => lhs,
                        (LatticeIndex::Input(_), LatticeIndex::Surface(_)) => rhs,
                    }
                } else {
                    rhs
                };
            } else {
                unique_string_to_info.insert(characters, info);
            }
        }
        let depth_range = min_count.saturating_sub(1)..usize::MAX;
        let indices = target_louds
            .iter()
            .map(|(_, slot)| {
                let louds = Arc::clone(&slot.louds);
                let mut helper = MovingTowardPrefixSearchHelper::new(&louds);
                helper.indices.clone_from(&slot.indices);
                (
                    slot.original_key.clone(),
                    helper.indices_in_depth(depth_range.clone()),
                )
            })
            .collect();
        let temporary_memory_dicdata = dynamic_dicdata
            .into_iter()
            .flat_map(|(key, value)| {
                // 一時記憶の key は 0 始まりの深さ（語の字数 - 1）。動的ユーザー辞書の key は字数で、
                // どちらの比べ方でも落ちない。本家は `<` で、今回足した字で終わる学習語が落ちる（ADR-043）
                if min_count <= key + 1 {
                    value
                } else {
                    Vec::new()
                }
            })
            .collect();
        PrefixSearchResult {
            string_to_info: unique_string_to_info,
            indices,
            temporary_memory_dicdata,
        }
    }

    /// prefixを起点として、それに続く語（prefix match）をLOUDS上で探索する関数。
    ///
    /// 「ABC」→「ABC」「ABCD」「ABCDE」などを対象とする検索。
    fn starting_from_prefix_search(
        &mut self,
        query: &str,
        char_ids: &[u8],
        depth: i64,
        max_count: i64,
        state: &mut DicdataStoreState,
    ) -> Vec<usize> {
        let Some(louds) = self.load_louds(query, state) else {
            return Vec::new();
        };
        louds.prefix_node_indices(char_ids, depth, max_count)
    }

    /// `getDicdataFromLoudstxt3(identifier:indices:state:)`
    #[must_use]
    pub fn get_dicdata_from_loudstxt3(
        &self,
        identifier: &str,
        indices: &[usize],
        state: &DicdataStoreState,
    ) -> Vec<DicdataElement> {
        // Group indices by shard
        let mut dict: IndexMap<usize, Vec<i64>> = IndexMap::new();
        for &index in indices {
            dict.entry(index >> DictionaryBuilder::SHARD_SHIFT)
                .or_default()
                .push(local_index(index));
        }
        let cache = |file_id: &str| self.loudstxts.get(&*nfc(file_id)).map(Vec::as_slice);
        let mut data: Vec<DicdataElement> = Vec::new();
        if identifier == "user"
            && let Some(user_dictionary_url) = state.user_dictionary_url.as_deref()
        {
            for (key, value) in &dict {
                let file_id = format!("{identifier}{key}");
                let shard = state.user_dictionary_shard(&file_id);
                data.extend(Louds::get_user_dictionary_data_for_loudstxt3(
                    &file_id,
                    value,
                    shard.as_deref(),
                    user_dictionary_url,
                ));
            }
            for element in &mut data {
                element.metadata = DicdataElementMetadata::IS_FROM_USER_DICTIONARY;
            }
        }
        if identifier == "user_shortcuts"
            && let Some(user_dictionary_url) = state.user_dictionary_url.as_deref()
        {
            for (key, value) in &dict {
                let file_id = format!("{identifier}{key}");
                let shard = state.user_dictionary_shard(&file_id);
                data.extend(Louds::get_user_shortcuts_data_for_loudstxt3(
                    &file_id,
                    value,
                    shard.as_deref(),
                    user_dictionary_url,
                ));
            }
            for element in &mut data {
                element.metadata = DicdataElementMetadata::IS_FROM_USER_DICTIONARY;
            }
        }
        if identifier == "memory"
            && let Some(memory_url) = state.memory_url()
        {
            for (key, value) in &dict {
                let file_id = format!("{identifier}{key}");
                let shard = state.memory_shard(&file_id);
                data.extend(Louds::get_memory_data_for_loudstxt3(
                    &file_id,
                    value,
                    shard.as_deref(),
                    &memory_url,
                ));
            }
            for element in &mut data {
                element.metadata = DicdataElementMetadata::IS_LEARNED;
            }
        }
        // ここまではユーザー辞書か学習の行だけ。壊れた ID の行は、点の表の範囲外を引くので捨てる
        let below = |id: i64, count: usize| usize::try_from(id).is_ok_and(|id| id < count);
        data.retain(|element| {
            below(element.lcid, self.cid_count)
                && below(element.rcid, self.cid_count)
                && below(element.mid, self.mid_count)
        });
        // 自分の LOUDS がある辞書の添字は、同じ名前の標準の辞書のシャードでは意味が無い
        let has_own_louds = match identifier {
            "user" => state.user_dictionary_louds().is_some(),
            "user_shortcuts" => state.user_shortcuts_louds().is_some(),
            "memory" => state.memory_louds().is_some(),
            _ => false,
        };
        if !has_own_louds {
            for (key, value) in &dict {
                // Default dictionary shards are stored under escaped identifiers with concatenated shard suffix
                let escaped = DictionaryBuilder::escaped_identifier(identifier);
                let file_id = format!("{escaped}{key}");
                let shard = cache(&file_id).map(Cow::Borrowed).or_else(|| {
                    let path = self
                        .dictionary_url
                        .join(format!("louds/{file_id}.loudstxt3"));
                    crate::file_system::read(&path).ok().map(Cow::Owned)
                });
                if let Some(shard) = shard {
                    data.extend(Louds::parse_loudstxt3_binary(&shard, value));
                }
            }
        }
        data
    }

    /// 辞書データを取得する
    ///
    /// - `input_range`: 検索に用いる`composingText.input`の範囲。
    /// - `surface_range`: 検索に用いる`composingText.convertTarget`の範囲。
    /// - `need_typo_correction`: 誤り訂正を行うかどうか
    ///
    /// 発見された辞書データを`LatticeNode`のインスタンスとしたものを返す。
    pub fn lookup_dicdata(
        &mut self,
        composing_text: &ComposingText,
        input_range: Option<&IndexRange>,
        surface_range: Option<&IndexRange>,
        need_typo_correction: bool,
        state: &mut DicdataStoreState,
    ) -> Vec<LatticeNode> {
        let input_process_range = if let Some(input_range) = input_range {
            let to_input_index_left = input_range
                .1
                .as_ref()
                .map_or(input_range.0, |range| range.start);
            let to_input_index_right = input_range
                .1
                .as_ref()
                .map_or(composing_text.input().len(), |range| range.end)
                .min(input_range.0 + self.maxlength);
            if input_range.0 > to_input_index_left || to_input_index_left >= to_input_index_right {
                debug!(
                    "lookup_dicdata",
                    "index is wrong",
                    format!("{input_range:?}")
                );
                return Vec::new();
            }
            Some(ProcessRange {
                left_index: input_range.0,
                right_index_range: to_input_index_left..to_input_index_right,
            })
        } else {
            None
        };

        let surface_process_range = if let Some(surface_range) = surface_range {
            let to_surface_index_left = surface_range
                .1
                .as_ref()
                .map_or(surface_range.0, |range| range.start);
            let to_surface_index_right = surface_range
                .1
                .as_ref()
                .map_or(character_count(composing_text.convert_target()), |range| {
                    range.end
                })
                .min(surface_range.0 + self.maxlength);
            if surface_range.0 > to_surface_index_left
                || to_surface_index_left >= to_surface_index_right
            {
                debug!(
                    "lookup_dicdata",
                    "index is wrong",
                    format!("{surface_range:?}")
                );
                return Vec::new();
            }
            Some(ProcessRange {
                left_index: surface_range.0,
                right_index_range: to_surface_index_left..to_surface_index_right,
            })
        } else {
            None
        };
        if input_process_range.is_none() && surface_process_range.is_none() {
            debug!(
                "lookup_dicdata",
                "either of inputProcessRange and surfaceProcessRange must not be nil"
            );
            return Vec::new();
        }

        let mut lattice_nodes: Vec<LatticeNode> = Vec::new();
        let need_bos = input_range.is_some_and(|range| range.0 == 0)
            || surface_range.is_some_and(|range| range.0 == 0);
        let append_node = |this: &mut Self,
                           lattice_nodes: &mut Vec<LatticeNode>,
                           element: DicdataElement,
                           end_index: LatticeIndex| {
            let range = match end_index {
                LatticeIndex::Input(end_index) => LatticeRange::Input {
                    from: unwrap_or_trap(input_range.map(|range| range.0)) as isize,
                    to: end_index as isize + 1,
                },
                LatticeIndex::Surface(end_index) => LatticeRange::Surface {
                    from: unwrap_or_trap(surface_range.map(|range| range.0)) as isize,
                    to: end_index as isize + 1,
                },
            };
            let mut node = LatticeNode::new(element, range);
            if need_bos {
                node.prevs.push(this.start_node(&node));
            }
            lattice_nodes.push(node);
        };

        // 元の実装は、調整後ではなく調整前の要素を返す（そのまま移した）
        let penaltized_element_if_feasible = |this: &Self,
                                              element: DicdataElement,
                                              ruby_count: usize,
                                              penalty: PValue|
         -> Option<DicdataElement> {
            if penalty == 0.0 {
                return Some(element);
            }
            let ratio = at(Self::penalty_ratio(), to_index(CIDData::base(element.lcid)));
            let p_unit: PValue = Self::get_penalty(&element) / 2.0; // 負の値
            let adjust = p_unit * penalty * ratio;
            if this.should_be_removed_value(element.value() + adjust, ruby_count) {
                None
            } else {
                Some(element)
            }
        };

        // MARK: 誤り訂正の対象を列挙する。非常に重い処理。
        let use_memory = state.learning_memory_manager.enabled();
        let PrefixSearchResult {
            string_to_info,
            indices,
            temporary_memory_dicdata: additional_dicdata,
        } = self.moving_toward_prefix_search(
            composing_text,
            input_process_range,
            surface_process_range.clone(),
            use_memory,
            need_typo_correction,
            state,
        );

        // 同じエントリの要素は ruby が同じなので、直前の ruby と同じ間は検索結果（文字数と `string_to_info` の値）を使い回す。
        let mut last_ruby = String::new();
        let mut last_hit: Option<Option<(usize, (LatticeIndex, PValue))>> = None;
        let mut look_up_ruby = |ruby: &str| {
            if let Some(hit) = last_hit
                && last_ruby == ruby
            {
                return hit;
            }
            let ruby_array = characters(ruby);
            let hit = string_to_info
                .get(&ruby_array)
                .map(|&info| (ruby_array.len(), info));
            ruby.clone_into(&mut last_ruby);
            last_hit = Some(hit);
            hit
        };

        for element in additional_dicdata {
            let Some((ruby_count, info)) = look_up_ruby(&element.ruby) else {
                continue;
            };
            if let Some(element) = penaltized_element_if_feasible(self, element, ruby_count, info.1)
            {
                append_node(self, &mut lattice_nodes, element, info.0);
            }
        }

        // MARK: 検索によって得たindicesから辞書データを実際に取り出していく
        for (identifier, value) in indices {
            let mut items = self.get_dicdata_from_loudstxt3(&identifier, &value, state);
            if identifier == "memory" {
                items = self.drop_stray_numbers(items, state);
            }
            for element in items {
                let Some((ruby_count, info)) = look_up_ruby(&element.ruby) else {
                    continue;
                };
                if let Some(element) =
                    penaltized_element_if_feasible(self, element, ruby_count, info.1)
                {
                    append_node(self, &mut lattice_nodes, element, info.0);
                }
            }
        }

        // 機械的に一部のデータを生成する
        if let Some(surface_process_range) = surface_process_range {
            let chars = characters(&composing_text.convert_target().to_katakana());
            let mut segment: String = sub(
                &chars,
                surface_process_range.left_index..surface_process_range.right_index_range.start,
            )
            .iter()
            .map(Character::as_str)
            .collect();
            for i in surface_process_range.right_index_range.clone() {
                segment.push_str(at_ref(&chars, i).as_str());
                let result = self.get_wise_dicdata(
                    &segment,
                    surface_process_range.left_index..i + 1,
                    &chars,
                    state.keyboard_language,
                );
                for element in result {
                    append_node(self, &mut lattice_nodes, element, LatticeIndex::Surface(i));
                }
            }
        }
        let mut nodes: Vec<&mut LatticeNode> = lattice_nodes
            .iter_mut()
            .filter(|node| {
                node.data
                    .metadata
                    .contains(DicdataElementMetadata::IS_LEARNED)
            })
            .collect();
        let memory: Vec<&DicdataElement> = nodes.iter().map(|node| &node.data).collect();
        let one_off = self.one_off_katakana(&memory, state);
        // 同じ読みで、ほかの表記も覚えているか
        let contested: Vec<bool> = memory
            .iter()
            .map(|data| {
                memory
                    .iter()
                    .any(|other| other.ruby == data.ruby && other.word != data.word)
            })
            .collect();
        // 本家の辞書（`learned` が 0）では点を変えない
        if self.learned != 0.0 {
            for ((node, one_off), contested) in nodes.iter_mut().zip(one_off).zip(contested) {
                node.one_off_katakana = one_off;
                let value = self.learned_value(&node.data, one_off, contested, state);
                node.data.adjust += value - node.data.value();
                node.values = vec![node.data.value()];
            }
        }
        if let Some(surface_range) = surface_range
            && surface_range.0 == 0
        {
            lattice_nodes.extend(self.nodes_across_left(composing_text, surface_range, state));
        }
        lattice_nodes
    }

    /// 文の変換で使う、覚えた語の点（ADR-053）。`learned` を足した点を上限で抑え、同じ読みを
    /// 覚えた語なしで変換した経路より、読みの長さと確定の回数・新しさの分だけ高い点を超えないようにする。
    /// その経路がもともと同じ表記なら、選び直した語とは限らないので、足す分を減らす（「内容に」を覚えても、
    /// 「増えないように」の区切りを変えない）。`contested`（同じ読みのほかの表記も覚えている）なら区別しない
    fn learned_value(
        &mut self,
        data: &DicdataElement,
        one_off: bool,
        contested: bool,
        state: &mut DicdataStoreState,
    ) -> PValue {
        let raw = data.value();
        let mut value = raw + self.learned;
        if let Some((best, text)) = self.reading_value(&data.ruby, state) {
            let length = character_count(&data.ruby) as PValue;
            // 覚えた語の点から長さの分を除いた、回数と新しさの点（0〜3）
            let strength = raw + 4.0 + 4.0 / length;
            let mut margin = LEARNED_MARGIN + LEARNED_MARGIN_PER_CHARACTER * length + strength;
            if text == data.word && !contested {
                margin *= UNCHANGED_MARGIN_RATE;
            }
            let limit = best
                - self.get_cc_value(CIDData::Bos.cid(), data.lcid)
                - self.get_eos_value(data.rcid)
                + margin;
            value = value.min(limit);
        }
        if one_off {
            (value - self.learned).min(raw)
        } else {
            value
        }
    }

    /// 変換する読みの終わりで、単語 `data` に足す点。文末につながる点と、読み全体が覚えた語 1 つの
    /// ときの加点（ADR-053）。加点は語の点に入れないので、次の 1 字を足した変換には残らない
    pub(crate) fn get_input_end_value(
        &mut self,
        data: &DicdataElement,
        range: LatticeRange,
    ) -> PValue {
        let value = self.get_eos_value(data.rcid);
        let is_whole = matches!(
            range.start_index(),
            LatticeIndex::Surface(0) | LatticeIndex::Input(0)
        ) && data.metadata.contains(DicdataElementMetadata::IS_LEARNED);
        if self.learned == 0.0 || !is_whole {
            return value;
        }
        let length = character_count(&data.ruby) as PValue;
        value + self.learned + LEARNED_INPUT_PER_CHARACTER * length
    }

    /// 覚えた語のうち、`learned` を足さない 1 度だけのカタカナ（ADR-040）。本家の辞書では無い
    pub(super) fn one_off_katakana(
        &self,
        learned: &[&DicdataElement],
        state: &DicdataStoreState,
    ) -> Vec<bool> {
        if self.learned == 0.0 || !state.weak_one_off_katakana {
            return vec![false; learned.len()];
        }
        LongTermLearningMemory::one_off_katakana(learned)
    }

    /// `getZeroHintPredictionDicdata(lastRcid:)`
    #[must_use]
    pub fn get_zero_hint_prediction_dicdata(&self, last_rcid: i64) -> Vec<DicdataElement> {
        let path = self
            .dictionary_url
            .join(format!("p/pc_{}.csv", CIDData::base(last_rcid)));
        match crate::file_system::read_to_string_utf8(&path) {
            Ok(csv_string) => {
                // `split(separator: "\n")` は Character 単位（"\r\n" は 1 文字なので "\n" とは別）で、空の断片は捨てる
                let chars = characters(&csv_string);
                chars
                    .split(|character| character.as_str() == "\n")
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        let fields: Vec<String> = line
                            .split(|character| character.as_str() == ",")
                            .map(|field| field.iter().map(Character::as_str).collect())
                            .collect();
                        Self::parse_loudstxt2_formatted_entry(&fields)
                    })
                    .collect()
            }
            Err(error) => {
                debug!(
                    "Error: Zero Hint Predictionのためのデータの読み込みに失敗しました。このエラーは深刻ですが、テスト時には無視できる場合があります。",
                    last_rcid, error
                );
                Vec::new()
            }
        }
    }

    /// 辞書から予測変換データを読み込む関数
    pub fn get_prediction_louds_dicdata(
        &mut self,
        key: &str,
        state: &mut DicdataStoreState,
        include_exact_match: bool,
    ) -> Vec<DicdataElement> {
        let key_characters = characters(key);
        let count = key_characters.len();
        if count == 0 {
            return Vec::new();
        }
        // 最大700件に絞ることによって低速化を回避する。
        let max_count: i64 = 700;
        let mut result: Vec<DicdataElement> = Vec::new();
        let first = at_ref(&key_characters, 0).as_str().to_string();
        let char_ids = self.char_ids_of(key);
        // 1, 2文字に対する予測変換は候補数が大きいので、depth（〜文字数）を制限する
        let depth: i64 = if count == 1 {
            3
        } else if count == 2 {
            5
        } else {
            i64::MAX
        };
        let mut prefix_indices =
            self.starting_from_prefix_search(&first, &char_ids, depth, max_count, state);
        if include_exact_match && (prefix_indices.len() as i64) < max_count {
            prefix_indices.extend(self.perfect_matching_search(&first, &char_ids, state));
        }

        result.extend(
            self.get_dicdata_from_loudstxt3(&first, &unique_in_order(&prefix_indices), state)
                .into_iter()
                .filter(|element| {
                    at(
                        Self::prediction_usable(),
                        to_index(CIDData::base(element.rcid)),
                    )
                }),
        );
        let mut user_dict_indices =
            self.starting_from_prefix_search("user", &char_ids, i64::MAX, max_count, state);
        if include_exact_match && (user_dict_indices.len() as i64) < max_count {
            user_dict_indices.extend(self.perfect_matching_search("user", &char_ids, state));
        }
        result.extend(self.get_dicdata_from_loudstxt3(
            "user",
            &unique_in_order(&user_dict_indices),
            state,
        ));
        if state.learning_memory_manager.enabled() {
            let mut memory_dict_indices =
                self.starting_from_prefix_search("memory", &char_ids, i64::MAX, max_count, state);
            if include_exact_match && (memory_dict_indices.len() as i64) < max_count {
                memory_dict_indices
                    .extend(self.perfect_matching_search("memory", &char_ids, state));
            }
            let mut memory = self.get_dicdata_from_loudstxt3(
                "memory",
                &unique_in_order(&memory_dict_indices),
                state,
            );
            memory = self.drop_stray_numbers(memory, state);
            memory.extend(
                state
                    .learning_memory_manager
                    .temporary_prefix_match(&char_ids),
            );
            // 読みがちょうど同じ語は予測に出さないときも、確定した回数を比べるために数える
            let exact = if include_exact_match {
                Vec::new()
            } else {
                let indices = self.perfect_matching_search("memory", &char_ids, state);
                self.get_dicdata_from_loudstxt3("memory", &indices, state)
            };
            result.extend(self.add_learned_value(memory, &exact, include_exact_match, key, state));
        }
        result
    }

    /// 文の終わりの読み `key` の予測から `data` を外すか。上限（ADR-053）の無い点で文の変換より上に来るので、
    /// 読みがちょうど同じ学習語を外す（まだ保存していない語は予測に出る）
    pub(crate) fn overrides_sentence(&self, data: &DicdataElement, key: &str) -> bool {
        self.learned != 0.0
            && data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
            && data.ruby == key
    }

    /// 予測のうち、読み全体 `key` とちょうど同じ学習語（まだ保存していないもの）を、文の変換の最高点 `top` より
    /// 上にする。文の変換の点には文末や選び直しの加点（ADR-053）が入り、選んだばかりの表記が負けるため。
    /// 学習語どうしの点の差は変えない
    pub(crate) fn prefer_just_learned(
        &self,
        predictions: &mut [Candidate],
        key: &str,
        top: PValue,
    ) {
        let is_whole = |candidate: &Candidate| matches!(candidate.data.as_slice(), [data] if self.overrides_sentence(data, key));
        let best = predictions
            .iter()
            .filter(|candidate| is_whole(candidate))
            .map(|candidate| candidate.value)
            .fold(PValue::NEG_INFINITY, PValue::max);
        if !best.is_finite() || best > top {
            return;
        }
        let shift = top - best + LEARNED_MARGIN;
        for candidate in predictions.iter_mut().filter(|c| is_whole(c)) {
            candidate.value += shift;
        }
    }

    /// 予測に出す学習した語に `learned` を足す。予測は文の変換と同じ点数で並べるので、こちらにも足す。
    /// `exact` は、予測に出さないが回数を比べる、読みがちょうど同じ語
    fn add_learned_value(
        &self,
        memory: Vec<DicdataElement>,
        exact: &[DicdataElement],
        include_exact_match: bool,
        key: &str,
        state: &DicdataStoreState,
    ) -> Vec<DicdataElement> {
        let one_off = self.one_off_katakana(&memory.iter().chain(exact).collect::<Vec<_>>(), state);
        let mut result = Vec::with_capacity(memory.len());
        for (mut element, one_off) in memory.into_iter().zip(one_off) {
            if !one_off {
                element.adjust += self.learned;
            } else if !include_exact_match && element.ruby == key {
                // 保存した語と違い、まだ保存していない語は読みがちょうど同じでも予測に出て、文の変換より点が高くなる
                continue;
            }
            result.push(element);
        }
        result
    }

    /// 打っている途中の読み `key`（カタカナ）から予測する語を、点（語の点 + 文頭からの接続）の高い順に
    /// `limit` 件まで返す（ADR-046。本家に無い）。読みが `key` より長い語だけで、`include_exact` なら
    /// 同じ長さの語も含める（打ちかけのローマ字を広げた読みで引くとき）。枝は深さだけで絞って全部見る
    pub fn get_word_predictions(
        &mut self,
        key: &str,
        state: &mut DicdataStoreState,
        include_exact: bool,
        limit: usize,
    ) -> Vec<(PValue, DicdataElement)> {
        let count = character_count(key);
        if count == 0 {
            return Vec::new();
        }
        let first = characters(key)
            .first()
            .map_or_else(String::new, |c| c.as_str().to_string());
        let char_ids = self.char_ids_of(key);
        // 打った読みより何字先まで見るか
        let beyond: usize = if count == 1 { 3 } else { 5 };
        // `prefix_node_indices` の深さは、1 つ下の段が 0
        let max_depth = beyond as i64 - 1;
        let within = |element: &DicdataElement| {
            let length = character_count(&element.ruby);
            length <= count + beyond && (length > count || (include_exact && length == count))
        };

        let standard = match self.word_predictions.get(&(key.to_string(), include_exact)) {
            Some(standard) => Arc::clone(standard),
            None => {
                let failures = crate::file_system::read_failures();
                let indices = self.word_prediction_indices(
                    &first,
                    &char_ids,
                    max_depth,
                    include_exact,
                    state,
                );
                let mut words = self.get_dicdata_from_loudstxt3(&first, &indices, state);
                words.retain(|element| {
                    within(element)
                        && usize::try_from(CIDData::base(element.rcid))
                            .ok()
                            .and_then(|cid| Self::prediction_usable().get(cid))
                            .copied()
                            .unwrap_or(false)
                });
                let ranked: WordPredictions = self
                    .rank_word_predictions(words, WORD_PREDICTION_CACHE_LIMIT)
                    .into();
                if self.word_predictions.len() >= WORD_PREDICTION_CACHE_READINGS {
                    self.word_predictions
                        .retain(|(key, _), _| character_count(key) == 1);
                }
                // 読み取りに失敗していれば、語か順が欠けているので覚えない
                if failures == crate::file_system::read_failures() {
                    self.word_predictions
                        .insert((key.to_string(), include_exact), Arc::clone(&ranked));
                }
                ranked
            }
        };

        // ユーザー辞書と学習の記憶は変わるので、毎回引く
        let mut words: Vec<DicdataElement> = standard
            .iter()
            .map(|(_, element)| element.clone())
            .collect();
        let user = self.word_prediction_indices("user", &char_ids, max_depth, include_exact, state);
        words.extend(
            self.get_dicdata_from_loudstxt3("user", &user, state)
                .into_iter()
                .filter(within),
        );
        words.extend(
            Self::get_prefix_match_dynamic_user_dict(key, state)
                .into_iter()
                .filter(within),
        );
        if state.learning_memory_manager.enabled() {
            let indices =
                self.word_prediction_indices("memory", &char_ids, max_depth, include_exact, state);
            let mut memory = self.get_dicdata_from_loudstxt3("memory", &indices, state);
            memory = self.drop_stray_numbers(memory, state);
            memory.extend(
                state
                    .learning_memory_manager
                    .temporary_prefix_match(&char_ids),
            );
            memory.retain(&within);
            let exact = if include_exact {
                Vec::new()
            } else {
                let indices = self.perfect_matching_search("memory", &char_ids, state);
                self.get_dicdata_from_loudstxt3("memory", &indices, state)
            };
            words.extend(self.add_learned_value(memory, &exact, include_exact, key, state));
        }
        self.rank_word_predictions(words, limit)
    }

    /// `key` の下の `max_depth` 段までのノード（`include_exact` なら `key` のノードも）
    fn word_prediction_indices(
        &mut self,
        query: &str,
        char_ids: &[u8],
        max_depth: i64,
        include_exact: bool,
        state: &mut DicdataStoreState,
    ) -> Vec<usize> {
        let mut indices =
            self.starting_from_prefix_search(query, char_ids, max_depth, i64::MAX, state);
        if include_exact {
            indices.extend(self.perfect_matching_search(query, char_ids, state));
        }
        indices
    }

    /// 語の点 + 文頭からの接続の高い順に並べ、同じ表記は最初の 1 つにする
    fn rank_word_predictions(
        &mut self,
        words: Vec<DicdataElement>,
        limit: usize,
    ) -> Vec<(PValue, DicdataElement)> {
        let start = self.get_cc_latter(CIDData::Bos.cid());
        let mut scored: Vec<(PValue, DicdataElement)> = words
            .into_iter()
            .map(|element| {
                let value = element.value() + start.get(to_index(element.lcid));
                (value, element)
            })
            .collect();
        scored.sort_by(|(a, left), (b, right)| {
            b.total_cmp(a)
                .then_with(|| left.ruby.cmp(&right.ruby))
                .then_with(|| left.word.cmp(&right.word))
        });
        let mut seen = HashSet::new();
        scored.retain(|(_, element)| seen.insert(element.word.clone()));
        scored.truncate(limit);
        scored
    }

    /// 英字入力では小文字を対応する大文字にも一致させる。大文字は厳密一致。
    pub fn get_english_prediction_dicdata(
        &mut self,
        key: &str,
        state: &mut DicdataStoreState,
    ) -> Vec<DicdataElement> {
        if !key.is_english_dictionary_prefix() {
            return Vec::new();
        }
        let lower_a = unwrap_or_trap(Character::new("a"));
        let lower_z = unwrap_or_trap(Character::new("z"));
        let character_options: Vec<Vec<Character>> = characters(key)
            .into_iter()
            .map(|character| {
                if super::data_structure::compare_characters(&lower_a, &character).is_le()
                    && super::data_structure::compare_characters(&character, &lower_z).is_le()
                {
                    let upper = unwrap_or_trap(Character::new(&character.as_str().to_uppercase()));
                    return vec![character, upper];
                }
                vec![character]
            })
            .collect();
        let char_options: Vec<Vec<u8>> = character_options
            .iter()
            .map(|options| {
                options
                    .iter()
                    .filter_map(|character| self.chars_id.get(character).copied())
                    .collect()
            })
            .collect();
        let mut queries: Vec<String> = at_ref(&character_options, 0)
            .iter()
            .map(|character| character.as_str().to_string())
            .collect();
        queries.push("user".to_string());
        if state.learning_memory_manager.enabled() {
            queries.push("memory".to_string());
        }
        let max_count: i64 = 700;
        let mut result: Vec<DicdataElement> = Vec::new();
        for query in queries {
            let Some(louds) = self.load_louds(&query, state) else {
                continue;
            };
            let indices = louds.prefix_node_indices_with_options(&char_options, max_count);
            let entries = self.get_dicdata_from_loudstxt3(&query, &indices, state);
            result.extend(entries.into_iter().filter(|element| {
                query == "user"
                    || query == "memory"
                    || at(
                        Self::prediction_usable(),
                        to_index(CIDData::base(element.rcid)),
                    )
            }));
        }
        if state.learning_memory_manager.enabled() {
            result.extend(
                state
                    .learning_memory_manager
                    .temporary_prefix_match_options(&char_options, max_count),
            );
        }
        result
    }

    /// `parseLoudstxt2FormattedEntry(from:)`
    fn parse_loudstxt2_formatted_entry(data_string: &[String]) -> DicdataElement {
        let ruby = at_ref(data_string, 0).clone();
        let word = if at_ref(data_string, 1).is_empty() {
            ruby.clone()
        } else {
            at_ref(data_string, 1).clone()
        };
        let lcid = at_ref(data_string, 2).parse::<i64>().unwrap_or(0);
        let rcid = at_ref(data_string, 3).parse::<i64>().unwrap_or(lcid);
        let mid = at_ref(data_string, 4).parse::<i64>().unwrap_or(0);
        let value: PValue =
            swift_utils::float_parse::swift_float(at_ref(data_string, 5)).unwrap_or(-30.0);
        DicdataElement::new(
            word,
            ruby,
            lcid,
            rcid,
            mid,
            value,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    /// 補足的な辞書情報を得る。
    ///
    /// - `convert_target`: カタカナ変換済みの文字列
    ///
    /// 入力全体をカタカナとかひらがなに変換するやつは、Converter側でやっているので注意。
    #[must_use]
    pub fn get_wise_dicdata(
        &self,
        convert_target: &str,
        surface_range: Range<usize>,
        full_text: &[Character],
        keyboard_language: KeyboardLanguage,
    ) -> Vec<DicdataElement> {
        let mut result: Vec<DicdataElement> = Vec::new();
        result.extend(self.get_japanese_number_dicdata(convert_target));
        // 直前・直後の数値チェックを高速に行う（全文字列から判断）
        {
            let prev_is_number =
                surface_range.start >= 1 && is_number(at_ref(full_text, surface_range.start - 1));
            let j = surface_range.end;
            let next_is_number = j < full_text.len() && is_number(at_ref(full_text, j));
            if !(prev_is_number || next_is_number)
                && let Ok(number) = convert_target.parse::<i64>()
            {
                result.push(DicdataElement::from_ruby(
                    convert_target,
                    CIDData::数.cid(),
                    MIDData::小さい数字.mid(),
                    -14.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                ));
                if (number as f64) <= 1E12
                    && -1E12 <= (number as f64)
                    && let Some(kansuji) = spell_out(number)
                {
                    result.push(DicdataElement::with_cid(
                        kansuji,
                        convert_target,
                        CIDData::数.cid(),
                        MIDData::小さい数字.mid(),
                        -16.0,
                        0.0,
                        DicdataElementMetadata::EMPTY,
                    ));
                }
            }
        }
        // convertTargetを英単語として候補に追加する
        if keyboard_language == KeyboardLanguage::EnUS && convert_target.only_roman_alphabet() {
            result.push(DicdataElement::from_ruby(
                convert_target,
                CIDData::固有名詞.cid(),
                MIDData::英単語.mid(),
                -14.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            ));
        }
        let convert_target_characters = characters(convert_target);
        // convertTargetが1文字のケースでは、ひらがな・カタカナに変換したものを候補に追加する
        if convert_target_characters.len() == 1 {
            let katakana = convert_target.to_katakana();
            let hiragana = convert_target.to_hiragana();
            if nfc(&katakana) == nfc(&hiragana) {
                // カタカナとひらがなが同じ場合（記号など）
                result.push(DicdataElement::from_ruby(
                    katakana,
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -14.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                ));
            } else {
                // カタカナとひらがなが異なる場合は両方追加
                let hiragana_element = DicdataElement::with_cid(
                    hiragana,
                    katakana.clone(),
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -13.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                );
                let katakana_element = DicdataElement::from_ruby(
                    katakana,
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -14.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                );
                result.push(hiragana_element);
                result.push(katakana_element);
            }
        }
        // 記号変換
        if convert_target_characters.len() == 1
            && let Some(first) = convert_target_characters.first()
        {
            let mut value: PValue = -14.0;
            let (fullwidth_to_halfwidth, halfwidth_to_fullwidth) = Self::width_tables();
            let hs = fullwidth_to_halfwidth.get(first).unwrap_or(first);

            let symbol = |word: String, value: PValue| {
                DicdataElement::with_cid(
                    word,
                    convert_target,
                    CIDData::記号.cid(),
                    MIDData::一般.mid(),
                    value,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                )
            };
            if hs != first {
                result.push(symbol(convert_target.to_string(), value));
                value -= 5.0;
                result.push(symbol(hs.as_str().to_string(), value));
                value -= 5.0;
            }
            if let Some(fs) = halfwidth_to_fullwidth.get(first)
                && fs != first
            {
                result.push(symbol(convert_target.to_string(), value));
                value -= 5.0;
                result.push(symbol(fs.as_str().to_string(), value));
                // 元の実装はここでも `value -= 5.0` するが、以後読まれないので省く
            }
        }
        if let Some(group) = Self::weak_relating_symbol_lookup().get(&key_of(convert_target)) {
            let mut value: PValue = -34.0;
            let (_, halfwidth_to_fullwidth) = Self::width_tables();
            for symbol in group {
                if nfc(symbol) == nfc(convert_target) {
                    continue;
                }
                result.push(DicdataElement::with_cid(
                    symbol.clone(),
                    convert_target,
                    CIDData::記号.cid(),
                    MIDData::一般.mid(),
                    value,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                ));
                value -= 5.0;
                let symbol_characters = characters(symbol);
                if symbol_characters.len() == 1
                    && let Some(first) = symbol_characters.first()
                    && let Some(fs) = halfwidth_to_fullwidth.get(first)
                    && fs != first
                {
                    result.push(DicdataElement::with_cid(
                        fs.as_str().to_string(),
                        convert_target,
                        CIDData::記号.cid(),
                        MIDData::一般.mid(),
                        value,
                        0.0,
                        DicdataElementMetadata::EMPTY,
                    ));
                    value -= 5.0;
                }
            }
        }
        result
    }

    /// 記号に対する半角・全角変換（`fullwidthToHalfwidth`, `halfwidthToFullwidth`）
    ///
    /// 元は `"＋ー＊..."` を `applyingTransform(.fullwidthToHalfwidth)` で変換して作る。
    /// 変換結果は `swift-golden` の `dicdata` モードで実測した（`tests/golden/dicdata.json`）。
    fn width_tables() -> &'static WidthTables {
        static TABLES: OnceLock<WidthTables> = OnceLock::new();
        TABLES.get_or_init(|| {
            let from = characters("＋ー＊＝・！＃％＆＇＂〜｜￡＄￥＠｀；：＜＞，．＼／＿￣－");
            let to = characters("+ｰ*=･!#%&'\"〜|£$¥@`;:<>,.\\/_¯-");
            let mut full_to_half = HashMap::new();
            let mut half_to_full = HashMap::new();
            for (f, t) in from.into_iter().zip(to) {
                full_to_half.insert(f.clone(), t.clone());
                half_to_full.insert(t, f);
            }
            (full_to_half, half_to_full)
        })
    }

    /// 高速ルックアップ用（記号→同一グループ）
    fn weak_relating_symbol_lookup() -> &'static HashMap<String, Vec<String>> {
        static LOOKUP: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
        LOOKUP.get_or_init(|| {
            let mut map: HashMap<String, Vec<String>> = HashMap::new();
            for group in WEAK_RELATING_SYMBOL_GROUPS {
                for c in *group {
                    map.entry(key_of(c))
                        .or_default()
                        .extend(group.iter().map(|s| (*s).to_string()));
                }
            }
            // `uniqued()`: 最初に現れた順で重複を取り除く
            map.into_iter()
                .map(|(key, value)| {
                    let mut seen: HashSet<String> = HashSet::new();
                    let unique = value
                        .into_iter()
                        .filter(|symbol| seen.insert(key_of(symbol)))
                        .collect();
                    (key, unique)
                })
                .collect()
        })
    }

    /// `loadCCBinary(url:)`。無いときは空、ほかの読み取りの失敗は `Err`
    fn load_cc_binary(path: &Path) -> io::Result<Vec<(i32, f32)>> {
        match crate::file_system::read(path) {
            Ok(binary_data) => Ok(binary_data
                .as_chunks::<8>()
                .0
                .iter()
                .filter_map(|chunk| {
                    let key = i32::from_ne_bytes(chunk.get(0..4)?.try_into().ok()?);
                    let value = f32::from_ne_bytes(chunk.get(4..8)?.try_into().ok()?);
                    Some((key, value))
                })
                .collect()),
            Err(error) => {
                debug!(
                    "Error: 品詞連接コストデータの読み込みに失敗しました。このエラーは深刻ですが、テスト時には無視できる場合があります。",
                    error
                );
                if error.kind() == io::ErrorKind::NotFound {
                    Ok(Vec::new())
                } else {
                    Err(error)
                }
            }
        }
    }

    /// 動的ユーザ辞書からrubyに等しい語を返す。
    #[must_use]
    pub fn get_match_dynamic_user_dict(
        ruby: &str,
        state: &DicdataStoreState,
    ) -> Vec<DicdataElement> {
        state
            .dynamic_user_dictionary_matching(ruby)
            .cloned()
            .collect()
    }

    /// 動的ユーザ辞書からrubyに先頭一致する語を返す。
    #[must_use]
    pub fn get_prefix_match_dynamic_user_dict(
        ruby: &str,
        state: &DicdataStoreState,
    ) -> Vec<DicdataElement> {
        state
            .dynamic_user_dictionary()
            .iter()
            .filter(|element| has_prefix_string(&element.ruby, ruby))
            .cloned()
            .collect()
    }

    /// `loadCCLine(_:)`
    fn load_cc_line(&mut self, former: usize) {
        let path = self.dictionary_url.join(format!("cb/{former}.binary"));
        // 読めなかったときは読んだことにせず、次に引くときに読み直す
        let Ok(values) = Self::load_cc_binary(&path) else {
            return;
        };
        *at_mut(&mut self.cc_parsed, former) = true;
        let Some(&(_, first_value)) = values.first() else {
            return;
        };
        // `assert(firstKey == -1)` は debug ビルド限定
        let mut line: Vec<PValue> = vec![first_value; self.cid_count];
        for &(k, v) in values.iter().skip(1) {
            *at_mut(&mut line, to_index(i64::from(k))) = v;
        }
        self.cc_lines.insert(former, Arc::from(line));
    }

    /// class idから連接確率を得る関数
    ///
    /// 特定の`former`に対して繰り返し`getCCValue`を実行する場合、`getCCLatter`を用いた方がアクセス効率が良い
    pub fn get_cc_value(&mut self, former: i64, latter: i64) -> PValue {
        let former = to_index(former);
        if !at(&self.cc_parsed, former) {
            self.load_cc_line(former);
        }
        self.cc_lines
            .get(&former)
            .map_or(-25.0, |line| at(line, to_index(latter)))
    }

    /// 特定の`former`に対して繰り返し`getCCValue`を実行する場合、`getCCLatter`を用いた方がアクセス効率が良い
    pub fn get_cc_latter(&mut self, former: i64) -> CCLatter {
        let former = to_index(former);
        if !at(&self.cc_parsed, former) {
            self.load_cc_line(former);
        }
        CCLatter {
            former,
            cc_line: self.cc_lines.get(&former).cloned(),
        }
    }

    /// 文末につながる点数（ADR-035）。本家の辞書では足さないので0
    pub fn get_eos_value(&mut self, former: i64) -> PValue {
        if self.eos {
            self.get_cc_value(former, CIDData::Eos.cid())
        } else {
            0.0
        }
    }

    /// 配布する辞書の点数（`scoring.json`）で変換しているか。本家の辞書では偽
    pub(super) fn uses_scoring(&self) -> bool {
        self.eos
    }

    /// 左の内容語の後ろに `next` が続くときの、単語どうしの相性（ADR-036）。本家の辞書では0
    #[must_use]
    pub fn get_affinity_value(&self, left: &LeftWords, next: Role) -> PValue {
        self.affinity.bonus(left, next)
    }

    /// 離れた内容語と合わない単語の減点（ADR-039）。0 以下で、本家の辞書では0
    ///
    /// `homophone` は単語の `affinity::homophone`
    #[must_use]
    pub fn get_far_value(&self, left: &LeftWords, homophone: u32) -> PValue {
        self.affinity.far(left, homophone)
    }

    /// すぐ隣り合う 2 語の点数（ADR-037）。本家の辞書では0
    #[must_use]
    pub fn get_neighbor_value(&self, left: Role, right: Role) -> PValue {
        self.affinity.neighbor(left, right)
    }

    /// meaning idから意味連接尤度を得る関数
    #[must_use]
    pub fn get_mm_value(&self, former: i64, latter: i64) -> PValue {
        if former == 500 || latter == 500 {
            return 0.0;
        }
        // 元は `mmValue[former * midCount + latter]` で、合成した添字だけが範囲検査される
        let mid_count = i64::try_from(self.mid_count).unwrap_or(i64::MAX);
        at(
            &self.mm_value,
            to_index(
                former
                    .checked_mul(mid_count)
                    .and_then(|value| value.checked_add(latter))
                    .unwrap_or(-1),
            ),
        )
    }

    /// class idから、文節かどうかを判断する関数。
    #[must_use]
    pub fn is_clause(former: i64, latter: i64) -> bool {
        // EOSが基本多いので、この順の方がヒット率が上がると思われる。
        let latter_wordtype = at(Self::word_types(), to_index(CIDData::base(latter)));
        if latter_wordtype == 3 {
            return false;
        }
        let former_wordtype = at(Self::word_types(), to_index(CIDData::base(former)));
        if former_wordtype == 3 {
            return false;
        }
        if latter_wordtype == 0 {
            return former_wordtype != 0;
        }
        if latter_wordtype == 1 {
            return former_wordtype != 0;
        }
        false
    }

    /// - 3 when BOS/EOS
    /// - 0 when preposition
    /// - 1 when core
    /// - 2 when postposition
    #[must_use]
    pub fn word_types() -> &'static [u8] {
        static WORD_TYPES: OnceLock<Vec<u8>> = OnceLock::new();
        WORD_TYPES.get_or_init(|| {
            let bos_eos: [i64; 2] = [CIDData::Bos.cid(), CIDData::Eos.cid()];
            let preposition: [i64; 6] = [1315, 6, 557, 558, 559, 560];
            let inposition = |cid: i64| {
                (561..868).contains(&cid)
                    || (1283..1297).contains(&cid)
                    || (1306..1310).contains(&cid)
                    || (11..53).contains(&cid)
                    || (555..557).contains(&cid)
                    || (1281..1283).contains(&cid)
                    || [1314, 3, 2, 4, 5, 1, 9].contains(&cid)
            };
            (0..=1319_i64)
                .map(|cid| {
                    if bos_eos.contains(&cid) {
                        3 // BOS/EOS
                    } else if preposition.contains(&cid) {
                        0 // 前置
                    } else if inposition(cid) {
                        1 // 内容
                    } else {
                        2 // 後置
                    }
                })
                .collect()
        })
    }

    /// `includeMMValueCalculation(_:)`
    #[must_use]
    pub fn include_mm_value_calculation(data: &DicdataElement) -> bool {
        let (lcid, rcid) = (CIDData::base(data.lcid), CIDData::base(data.rcid));
        // 非自立動詞
        if (895..=1280).contains(&lcid) || (895..=1280).contains(&rcid) {
            return true;
        }
        // 非自立名詞
        if (1297..=1305).contains(&lcid) || (1297..=1305).contains(&rcid) {
            return true;
        }
        // 内容語かどうか
        at(Self::word_types(), to_index(lcid)) == 1 || at(Self::word_types(), to_index(rcid)) == 1
    }

    /// `penaltyRatio`
    #[must_use]
    pub fn penalty_ratio() -> &'static [PValue] {
        static RATIO: OnceLock<Vec<PValue>> = OnceLock::new();
        RATIO.get_or_init(|| (0..=1319_i64).map(Self::get_typo_penalty_ratio).collect())
    }

    /// `_getTypoPenaltyRatio(_:)`
    #[must_use]
    pub fn get_typo_penalty_ratio(lcid: i64) -> PValue {
        // 助詞147...368, 助動詞369...554
        if (147..=554).contains(&lcid) {
            return 2.5;
        }
        1.0
    }

    /// 予測変換で終端になれない品詞id（`predictionUsable`）
    #[must_use]
    pub fn prediction_usable() -> &'static [bool] {
        static USABLE: OnceLock<Vec<bool>> = OnceLock::new();
        USABLE.get_or_init(|| (0..=1319_i64).map(Self::get_prediction_usable).collect())
    }

    /// `_getPredictionUsable(_:)`
    #[must_use]
    pub fn get_prediction_usable(rcid: i64) -> bool {
        !NOT_PREDICTION_USABLE
            .iter()
            .any(|table| table.contains(&rcid))
    }

    /// 助詞・接尾辞の「に」「さん」「し」「ご」「く」と読みが同じ数
    const AMBIGUOUS_NUMBERS: [(char, &str); 5] = [
        ('2', "ニ"),
        ('3', "サン"),
        ('4', "シ"),
        ('5', "ゴ"),
        ('9', "ク"),
    ];

    /// 数字（全角も）の、助詞などと同じ読み
    fn ambiguous_reading(digit: char) -> Option<&'static str> {
        Self::AMBIGUOUS_NUMBERS
            .iter()
            .find(|(half, _)| digit == *half || u32::from(digit) == u32::from(*half) + 0xFEE0)
            .map(|(_, reading)| *reading)
    }

    /// 助詞などと同じ読みの、1 桁の数だけの語か（「に」→「2」）
    #[must_use]
    pub fn is_ambiguous_number(data: &DicdataElement) -> bool {
        let mut word = data.word.chars();
        let reading = word.next().and_then(Self::ambiguous_reading);
        reading.is_some_and(|reading| data.ruby == reading) && word.next().is_none()
    }

    /// 助詞などと読みが同じ数をかなに戻した表記（「プリズム2設定」→「プリズムに設定」）。無ければ None
    #[must_use]
    pub fn number_as_kana(data: &DicdataElement) -> Option<String> {
        let mut found = false;
        let mut word = String::new();
        for c in data.word.chars() {
            match Self::ambiguous_reading(c).filter(|reading| data.ruby.contains(reading)) {
                Some(reading) => {
                    found = true;
                    word.push_str(&reading.to_hiragana());
                }
                None => word.push(c),
            }
        }
        found.then_some(word)
    }

    /// 学習した句の端に、助詞などの誤変換と見分けられない 1 桁の数があるか（「プリズム2」「2設定」）。
    /// 数える語や接頭詞が付くものと、打った数字は含めない（ADR-064）。
    #[must_use]
    pub fn has_stray_number(data: &DicdataElement) -> bool {
        let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
        let mut from_end = data.word.chars().rev();
        let ends = from_end
            .next()
            .and_then(Self::ambiguous_reading)
            .is_some_and(|reading| data.ruby.ends_with(reading))
            && from_end.next().is_some_and(|c| !digit(c) && c != '第')
            && !(557..=560).contains(&CIDData::base(data.lcid));
        let mut from_start = data.word.chars();
        // 文節の境目でつないだ句は、前の文節の品詞を持つ。「2回」のような数える語なら、右の品詞が数にならない
        let starts = from_start
            .next()
            .and_then(Self::ambiguous_reading)
            .is_some_and(|reading| data.ruby.starts_with(reading))
            && from_start
                .next()
                .is_some_and(|c| !digit(c) && !"十百千万億兆".contains(c))
            && CIDData::base(data.lcid) == CIDData::数.cid()
            && CIDData::base(data.rcid) == CIDData::数.cid();
        ends || starts
    }

    /// 長期記憶から引いた句のうち、助詞などの誤変換と見分けられない数を含むものを除く（ADR-064）。
    /// 辞書とユーザー辞書にある語（「中3」）と、英字に続く数（「PS5」。型番かもしれない）は残す。
    fn drop_stray_numbers(
        &mut self,
        mut memory: Vec<DicdataElement>,
        state: &mut DicdataStoreState,
    ) -> Vec<DicdataElement> {
        memory.retain(|data| {
            let model = data
                .word
                .chars()
                .rev()
                .nth(1)
                .is_some_and(|c| c.is_ascii_alphabetic());
            model
                || !Self::has_stray_number(data)
                || self
                    .standard_words(&data.ruby, state)
                    .iter()
                    .chain(&self.user_words(&data.ruby, state))
                    .any(|word| word.word == data.word)
        });
        memory
    }

    /// 学習を有効にする語彙を決める。
    #[must_use]
    pub fn need_w_value_memory(data: &DicdataElement) -> bool {
        let lcid = CIDData::base(data.lcid);
        // 助詞、助動詞
        if (147..=554).contains(&lcid) {
            return false;
        }
        // 接頭辞
        if (557..=560).contains(&lcid) {
            return false;
        }
        // 接尾名詞を除去
        if (1297..=1305).contains(&lcid) {
            return false;
        }
        // 記号を除去
        if (6..=9).contains(&lcid) {
            return false;
        }
        if lcid == 0 || lcid == 1316 {
            return false;
        }

        true
    }
}

/// `Character.isNumber`（先頭のスカラーの `Unicode.Scalar.Properties.numericType != nil`）
fn is_number(character: &Character) -> bool {
    let Some(first) = character.as_str().chars().next() else {
        return false;
    };
    let value = u32::from(first);
    NUMERIC_RANGES
        .iter()
        .any(|&(from, to)| from <= value && value <= to)
}

/// `value & DictionaryBuilder.localMask`
fn local_index(index: usize) -> i64 {
    // INFALLIBLE: マスクで 11 ビットに収まる。
    i64::try_from(index & DictionaryBuilder::LOCAL_MASK).unwrap_or(0)
}

/// `Set(indices)` を最初に現れた順にしたもの
fn unique_in_order(indices: &[usize]) -> Vec<usize> {
    let mut seen: HashSet<usize> = HashSet::new();
    indices
        .iter()
        .copied()
        .filter(|index| seen.insert(*index))
        .collect()
}

#[cfg(test)]
mod stray_number_tests {
    use super::*;

    #[test]
    fn a_phrase_with_a_number_read_like_a_particle_is_stray() {
        let number = CIDData::数.cid();
        let noun = CIDData::一般名詞.cid();
        let element = |word: &str, ruby: &str, lcid: i64, rcid: i64| {
            let metadata = DicdataElementMetadata::IS_LEARNED;
            DicdataElement::new(word, ruby, lcid, rcid, 0, 0.0, 0.0, metadata)
        };
        for data in [
            element("プリズム2", "プリズムニ", noun, noun),
            element("プリズム２", "プリズムニ", noun, number),
            element("2設定", "ニセッテイ", number, number),
            element("田中3", "タナカサン", noun, number),
        ] {
            assert!(DicdataStore::has_stray_number(&data), "{}", data.word);
        }
        for data in [
            element("2", "ニ", number, number),
            element("12", "ジュウニ", number, number),
            element("第2", "ダイニ", noun, number),
            element("2回", "ニカイ", number, 1300),
            element("約5", "ヤクゴ", 560, number),
            element("5万", "ゴマン", number, number),
            element("レベル6", "レベルロク", noun, number),
            element("プリズム2", "プリズム2", noun, number),
            element("レベル7", "レベルナナ", noun, number),
            element("プリズムに", "プリズムニ", noun, 150),
        ] {
            assert!(!DicdataStore::has_stray_number(&data), "{}", data.word);
        }
    }
}
