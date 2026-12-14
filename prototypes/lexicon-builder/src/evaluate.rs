//! 追加辞書の効果の測定。エンジンは読み取り専用で使う（Zenzai なし、学習なし）。
//!
//! 変換の条件は `anco evaluate`（完全一致・予測なし）に合わせる。追加辞書は動的ユーザー辞書で
//! 代用するので近似。動的ユーザー辞書は読みが完全に一致する語しか引かれないため、
//! 問い合わせの読みの部分文字列を読みに持つ語だけを読み込んでも、全件を読み込むのと同じになる。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kana_kanji_converter::converter_api::convert_request_options::{
    Metadata, RequestQuery, ZenzaiMode,
};
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode, TypoCorrectionMode,
};
use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::InputStyle;
use kana_kanji_converter::input_management::composing_text::ComposingText;
use kana_kanji_converter_default_dictionary::{
    converter_with_dictionary_directory, text_replacer_with_emoji_dictionary_file,
};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

/// 依頼で指定された追加辞書の値
const VALUE: f32 = -12.0;
/// 参考: KuzuKey の server がユーザー辞書に付けている値
const USER_VALUE: f32 = -5.0;

struct Entry {
    reading: String,
    surface: String,
    group: String,
}

fn element(entry: &Entry, value: f32) -> DicdataElement {
    DicdataElement::with_cid(
        entry.surface.clone(),
        entry.reading.clone(),
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn hiragana(katakana: &str) -> String {
    katakana
        .chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn options(emoji: &Path) -> ConvertRequestOptions {
    let mut options = ConvertRequestOptions::new(
        10,
        PredictionMode::Disabled,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        false,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::new(),
        PathBuf::new(),
        text_replacer_with_emoji_dictionary_file(emoji.to_path_buf()),
        None,
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Automatic,
        Some(Metadata::new("lexicon-builder")),
    );
    options.request_query = RequestQuery::PerfectMatch;
    options
}

fn top(
    converter: &mut KanaKanjiConverter,
    options: &ConvertRequestOptions,
    reading: &str,
) -> String {
    converter.stop_composition();
    let mut composing = ComposingText::default();
    composing.insert_str_at_cursor_position(&hiragana(reading), &InputStyle::Direct);
    let wanted: String = reading.nfc().collect();
    converter
        .request_candidates(&composing, options)
        .main_results
        .iter()
        .find(|c| {
            c.data
                .iter()
                .map(|d| d.ruby.as_str())
                .collect::<String>()
                .nfc()
                .eq(wanted.chars())
        })
        .map(|c| c.text.nfc().collect())
        .unwrap_or_default()
}

/// 追加辞書の語のうち、読みが `reading` の部分文字列のもの
fn related(index: &HashMap<&str, Vec<&Entry>>, reading: &str, value: f32) -> Vec<DicdataElement> {
    let mut bounds: Vec<usize> = reading.char_indices().map(|(i, _)| i).collect();
    bounds.push(reading.len());
    let mut seen = Vec::new();
    let mut found = Vec::new();
    for (i, &start) in bounds.iter().enumerate() {
        for &end in &bounds[i + 1..] {
            let part = &reading[start..end];
            if let Some(entries) = index.get(part)
                && !seen.contains(&part)
            {
                seen.push(part);
                found.extend(entries.iter().map(|e| element(e, value)));
            }
        }
    }
    found
}

struct Outcome {
    baseline: String,
    added: String,
    user_value: String,
}

fn convert_all(dictionary: &Path, emoji: &Path, entries: &[Entry]) -> Vec<Outcome> {
    let mut index: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in entries {
        index.entry(&entry.reading).or_default().push(entry);
    }
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut results: Vec<(usize, Outcome)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut converter = converter_with_dictionary_directory(dictionary, false);
                    let options = options(emoji);
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(entry) = entries.get(i) else {
                            return done;
                        };
                        converter.import_dynamic_user_dictionary(Vec::new(), Vec::new());
                        let baseline = top(&mut converter, &options, &entry.reading);
                        converter.import_dynamic_user_dictionary(
                            related(&index, &entry.reading, VALUE),
                            Vec::new(),
                        );
                        let added = top(&mut converter, &options, &entry.reading);
                        converter.import_dynamic_user_dictionary(
                            related(&index, &entry.reading, USER_VALUE),
                            Vec::new(),
                        );
                        let user_value = top(&mut converter, &options, &entry.reading);
                        done.push((
                            i,
                            Outcome {
                                baseline,
                                added,
                                user_value,
                            },
                        ));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("conversion thread"))
            .collect()
    });
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, o)| o).collect()
}

#[derive(Default, Serialize)]
struct Score {
    entries: usize,
    /// (a) 追加辞書なしで 1 位がすでにその表記
    already_top: usize,
    remaining: usize,
    /// (b) 残りのうち、値 -12 の追加辞書で 1 位になる数（近似）
    top_with_dictionary: usize,
    /// 参考: 値 -5
    top_with_user_value: usize,
    /// (a) の語のうち、追加辞書（-12）を入れると 1 位でなくなる数
    lost_by_dictionary: usize,
}

fn directory_size(directory: &Path) -> io::Result<(u64, usize)> {
    let mut size = 0;
    let mut files = 0;
    for file in fs::read_dir(directory)? {
        size += file?.metadata()?.len();
        files += 1;
    }
    Ok((size, files))
}

/// 固定シード（xorshift64）の無作為抽出
fn sample<T>(mut items: Vec<T>, count: usize) -> Vec<T> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let count = count.min(items.len());
    for i in 0..count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = i + (state % (items.len() - i) as u64) as usize;
        items.swap(i, j);
    }
    items.truncate(count);
    items
}

pub fn run(dictionary: &Path, emoji: &Path, out: &Path, louds: &Path) -> io::Result<()> {
    let charid = fs::read_to_string(dictionary.join("louds/charID.chid"))?;
    let char_map = DictionaryBuilder::char_id_map(&charid);
    let mut directories: Vec<PathBuf> = fs::read_dir(out)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    directories.sort();
    for directory in directories {
        let name = directory
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(directory.join("entries.tsv"))?;
        let entries: Vec<Entry> = text
            .lines()
            .filter_map(|line| {
                let mut f = line.split('\t');
                Some(Entry {
                    reading: f.next()?.into(),
                    surface: f.next()?.into(),
                    group: f.next()?.into(),
                })
            })
            .collect();
        let started = std::time::Instant::now();
        let outcomes = convert_all(dictionary, emoji, &entries);
        let seconds = started.elapsed().as_secs_f64();

        let mut scores: BTreeMap<&str, Score> = BTreeMap::new();
        let mut table = String::new();
        let mut remaining = Vec::new();
        for (entry, o) in entries.iter().zip(&outcomes) {
            let already = o.baseline == entry.surface;
            for key in ["_all", entry.group.as_str()] {
                let score = scores.entry(key).or_default();
                score.entries += 1;
                if already {
                    score.already_top += 1;
                    score.lost_by_dictionary += usize::from(o.added != entry.surface);
                } else {
                    score.remaining += 1;
                    score.top_with_dictionary += usize::from(o.added == entry.surface);
                    score.top_with_user_value += usize::from(o.user_value == entry.surface);
                }
            }
            let row = format!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                entry.reading, entry.surface, entry.group, o.baseline, o.added, o.user_value
            );
            table.push_str(&row);
            table.push('\n');
            if !already {
                remaining.push(row);
            }
        }
        fs::write(directory.join("eval.tsv"), table)?;
        fs::write(
            directory.join("sample.tsv"),
            sample(remaining, 20).join("\n"),
        )?;

        // LOUDS を書き出して大きさを測る（全件を 1 つの辞書にする）
        let target = louds.join(&name);
        fs::create_dir_all(&target)?;
        let elements: Vec<_> = entries.iter().map(|e| element(e, VALUE)).collect();
        DictionaryBuilder::export_dictionary(&elements, &target, "user", false, &char_map, None)?;
        let (louds_bytes, louds_files) = directory_size(&target)?;

        let report = serde_json::json!({
            "scores": scores,
            "tsv_bytes": text.len(),
            "louds_bytes": louds_bytes,
            "louds_files": louds_files,
            "conversion_seconds": seconds,
        });
        fs::write(
            directory.join("eval.json"),
            serde_json::to_string_pretty(&report)?,
        )?;
        println!("{name}: {}", serde_json::to_string(&report)?);
    }
    Ok(())
}
