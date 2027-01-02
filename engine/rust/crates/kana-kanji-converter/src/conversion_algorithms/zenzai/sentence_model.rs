use std::sync::Arc;

use swift_utils::{StringUtils, characters};

use super::all_zenzai::{ZenzaiCache, best_candidate, is_user_word};
use super::{FixedPrefix, PrefixConstraint};
use crate::PValue;
use crate::conversion_algorithms::kana2kanji::Kana2Kanji;
use crate::conversion_algorithms::lattice::{Lattice, LatticeRange};
use crate::conversion_algorithms::lattice_node::{LatticeNode, LatticeNodeRef};
use crate::conversion_algorithms::registered_node::RegisteredNode;
use crate::converter_api::Candidate;
use crate::converter_api::convert_request_options::{ZenzaiMode, ZenzaiVersionDependentMode};
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use crate::input_management::ComposingText;

const KEYSTROKE_SENTENCES: usize = 3;
const THOROUGH_SENTENCES: usize = 5;

const MISSING_WORD_VALUE: PValue = -12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct UserWord {
    pub reading: String,
    pub word: String,
    pub registered: bool,
    pub value: PValue,
}

#[derive(Clone, Copy, Debug)]
pub struct SentenceRequest<'a> {
    pub left_context: &'a str,
    pub reading: &'a str,
    pub user_words: &'a [UserWord],
    pub limit: usize,
    pub thorough: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentenceWord {
    pub reading: String,
    pub word: String,
}

pub type Sentence = Vec<SentenceWord>;

pub trait SentenceModel: Send + Sync + std::fmt::Debug {
    fn convert(&self, request: &SentenceRequest<'_>) -> Vec<Sentence>;
}

#[derive(Clone, Debug)]
pub struct SentenceModelRef(pub Arc<dyn SentenceModel>);

impl PartialEq for SentenceModelRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

thread_local! {
    static CONVERSION_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[must_use]
pub fn conversion_count() -> u64 {
    CONVERSION_COUNT.with(std::cell::Cell::get)
}

fn user_words(lattice: &Lattice) -> Vec<UserWord> {
    let mut words: Vec<UserWord> = Vec::new();
    for nodes in lattice.iter() {
        for node in nodes.iter() {
            let node = node.lock();
            if !is_user_word(&node.data) {
                continue;
            }
            let reading = node.data.ruby.to_hiragana();
            let registered =
                !(node.data.metadata & DicdataElementMetadata::IS_FROM_USER_DICTIONARY).is_empty();
            let value = node.data.value();
            if let Some(known) = words
                .iter_mut()
                .find(|known| known.reading == reading && known.word == node.data.word)
            {
                known.registered |= registered;
                known.value = known.value.max(value);
            } else {
                words.push(UserWord {
                    reading,
                    word: node.data.word.clone(),
                    registered,
                    value,
                });
            }
        }
    }
    words
}

fn missing_nodes(lattice: &Lattice, sentences: &[Sentence]) -> Vec<LatticeNode> {
    let mut missing: Vec<(isize, isize, String, &str)> = Vec::new();
    for sentence in sentences {
        let mut from = 0_usize;
        for SentenceWord { reading, word } in sentence {
            let to = from + characters(reading).len();
            if let (Ok(from), Ok(to)) = (isize::try_from(from), isize::try_from(to)) {
                let entry = (from, to, reading.to_katakana(), word.as_str());
                if !missing.contains(&entry) {
                    missing.push(entry);
                }
            }
            from = to;
        }
    }
    for nodes in lattice.iter() {
        for node in nodes.iter() {
            let node = node.lock();
            if let LatticeRange::Surface { from, to } = node.range {
                missing.retain(|(start, end, ruby, word)| {
                    (*start, *end) != (from, to)
                        || *ruby != node.data.ruby
                        || *word != node.data.word
                });
            }
        }
    }
    missing
        .into_iter()
        .map(|(from, to, ruby, word)| {
            LatticeNode::new(
                DicdataElement::with_cid(
                    word,
                    ruby,
                    CIDData::一般名詞.cid(),
                    MIDData::一般.mid(),
                    MISSING_WORD_VALUE,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                ),
                LatticeRange::Surface { from, to },
            )
        })
        .collect()
}

pub(crate) type Converted = (LatticeNodeRef, Lattice, ZenzaiCache);

pub(crate) enum Preparation {
    Deferred(Box<Converted>),
    Ready(Box<Prepared>),
}

pub(crate) struct Prepared {
    lattice_input_data: ComposingText,
    reading_count: usize,
    prefix: Option<Candidate>,
    fixed: Sentence,
    fixed_count: usize,
    fixed_text: String,
    rest: String,
    lattice: Lattice,
    user_words: Vec<UserWord>,
    left_context: String,
    thorough: bool,
}

impl Prepared {
    fn request(&self) -> SentenceRequest<'_> {
        SentenceRequest {
            left_context: &self.left_context,
            reading: &self.rest,
            user_words: &self.user_words,
            limit: if self.thorough {
                THOROUGH_SENTENCES
            } else {
                KEYSTROKE_SENTENCES
            },
            thorough: self.thorough,
        }
    }

    pub(crate) fn convert(&self, model: &SentenceModelRef) -> Vec<Sentence> {
        CONVERSION_COUNT.with(|count| count.set(count.get() + 1));
        model.0.convert(&self.request())
    }

    pub(crate) fn convert_beside(
        &self,
        model: &SentenceModelRef,
        mut meanwhile: impl FnMut(),
    ) -> Vec<Sentence> {
        let request = self.request();
        let converted = std::thread::scope(|scope| {
            let converting = std::thread::Builder::new()
                .spawn_scoped(scope, || model.0.convert(&request))
                .ok()?;
            meanwhile();
            Some(converting.join().unwrap_or_default())
        });
        match converted {
            Some(sentences) => {
                CONVERSION_COUNT.with(|count| count.set(count.get() + 1));
                sentences
            }
            None => self.convert(model),
        }
    }
}

impl Kana2Kanji {
    pub fn all_sentence_model(
        &mut self,
        input_data: &ComposingText,
        model: &SentenceModelRef,
        zenzai_cache: Option<&ZenzaiCache>,
        mode: &ZenzaiMode,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<Converted> {
        match self.prepare_sentence_model(input_data, zenzai_cache, mode, dicdata_store_state)? {
            Preparation::Deferred(deferred) => Some(*deferred),
            Preparation::Ready(prepared) => {
                let sentences = prepared.convert(model);
                self.finish_sentence_model(*prepared, sentences, dicdata_store_state)
            }
        }
    }

    pub(crate) fn prepare_sentence_model(
        &mut self,
        input_data: &ComposingText,
        zenzai_cache: Option<&ZenzaiCache>,
        mode: &ZenzaiMode,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<Preparation> {
        let lattice_input_data = Self::zenzai_lattice_input_data(input_data);
        if mode.defer_pending_input
            && let Some(cache) = zenzai_cache
            && let Some(deferred) =
                self.all_zenzai_for_pending_input(input_data, cache, dicdata_store_state)
        {
            return Some(Preparation::Deferred(Box::new(deferred)));
        }
        let reading = characters(lattice_input_data.convert_target());
        let prefix =
            zenzai_cache.and_then(|cache| cache.prefix_candidate_remaining_in(&lattice_input_data));
        let fixed: Sentence = prefix
            .iter()
            .flat_map(|candidate| &candidate.data)
            .map(|element| SentenceWord {
                reading: element.ruby.to_hiragana(),
                word: element.word.clone(),
            })
            .collect();
        let fixed_count: usize = fixed
            .iter()
            .map(|word| characters(&word.reading).len())
            .sum();
        let rest: String = reading
            .get(fixed_count..)?
            .iter()
            .map(swift_utils::Character::as_str)
            .collect();
        if !rest.chars().any(|c| matches!(c, 'ぁ'..='ゖ')) {
            return None;
        }

        let lattice = zenzai_cache
            .and_then(|cache| {
                cache.get_preprocessed_lattice(&lattice_input_data, self, dicdata_store_state)
            })
            .unwrap_or_else(|| {
                self.build_lattice_with_incremental_cache(
                    &lattice_input_data,
                    lattice_input_data.input().len(),
                    reading.len(),
                    None,
                    dicdata_store_state,
                )
            });

        let context = match &mode.version_dependent_mode {
            ZenzaiVersionDependentMode::V2(mode) => mode.left_side_context.as_deref(),
            ZenzaiVersionDependentMode::V3(mode) => mode.left_side_context.as_deref(),
        };
        let fixed_text: String = fixed.iter().map(|word| word.word.as_str()).collect();
        let left_context = format!("{}{fixed_text}", context.unwrap_or_default());
        let thorough = mode.inference_limit > 1;
        Some(Preparation::Ready(Box::new(Prepared {
            user_words: user_words(&lattice),
            lattice_input_data,
            reading_count: reading.len(),
            prefix,
            fixed,
            fixed_count,
            fixed_text,
            rest,
            lattice,
            left_context,
            thorough,
        })))
    }

    pub(crate) fn finish_sentence_model(
        &mut self,
        prepared: Prepared,
        mut sentences: Vec<Sentence>,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<Converted> {
        let Prepared {
            lattice_input_data,
            reading_count,
            prefix,
            fixed,
            fixed_count,
            fixed_text,
            rest,
            lattice,
            ..
        } = prepared;
        let rest_count = reading_count - fixed_count;
        sentences.retain(|sentence| {
            sentence
                .iter()
                .map(|word| word.reading.as_str())
                .collect::<String>()
                == rest
                && sentence
                    .iter()
                    .map(|word| characters(&word.reading).len())
                    .sum::<usize>()
                    == rest_count
        });
        for sentence in &mut sentences {
            sentence.splice(0..0, fixed.iter().cloned());
        }

        let added = missing_nodes(&lattice, &sentences);
        let texts: Vec<String> = sentences
            .iter()
            .map(|sentence| sentence.iter().map(|word| word.word.as_str()).collect())
            .collect();
        let mut searched = lattice.filtered(|node| {
            let node = node.lock();
            texts
                .iter()
                .any(|text| text.contains(node.data.word.as_str()))
        });
        searched.merge(&Lattice::with_raw_nodes(
            lattice_input_data.input().len(),
            reading_count,
            added.into_iter().map(|node| vec![node]).collect(),
        ));
        let mut found: Vec<(RegisteredNode, Candidate)> = Vec::new();
        for text in &texts {
            if found.iter().any(|(_, candidate)| candidate.text == *text) {
                continue;
            }
            searched.reset_node_states();
            let (result, _) = self.kana2lattice_all_with_prefix_constraint(
                &lattice_input_data,
                1,
                &PrefixConstraint::whole_text(text),
                Some(searched.clone()),
                dicdata_store_state,
            );
            let nodes = result.lock().prevs.clone();
            let candidates: Vec<Candidate> = nodes
                .iter()
                .map(|node| self.process_clause_candidate(&node.get_candidate_data()))
                .collect();
            if let Some((index, candidate)) = best_candidate(&candidates)
                && candidate.text == *text
                && let Some(node) = nodes.get(index)
            {
                found.push((node.clone(), candidate));
            }
        }
        lattice.reset_node_states();
        let (_, best) = found.first()?;

        let mut constraint = PrefixConstraint::from_bytes(best.text.clone().into_bytes());
        if !fixed.is_empty() {
            constraint.fixed_prefix = Some(FixedPrefix {
                byte_count: fixed_text.len(),
                ruby_count: fixed_count,
            });
        }
        let cache = ZenzaiCache::new_with_lattice(
            lattice_input_data,
            constraint,
            Some(best.clone()),
            Some(best.clone()),
            prefix,
            Some(lattice.clone()),
        );
        let eos_node = LatticeNode::eos_node();
        eos_node.lock().prevs = found.into_iter().map(|(node, _)| node).collect();
        Some((eos_node, lattice, cache))
    }
}
