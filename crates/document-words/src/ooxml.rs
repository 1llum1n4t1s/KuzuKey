use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use quick_xml::events::{BytesRef, Event};
use quick_xml::{Reader, XmlVersion};

pub(crate) fn numeric_reference(reference: &BytesRef) -> Option<char> {
    match reference.resolve_char_ref() {
        Ok(found) => found.map(|c| if c.is_control() { ' ' } else { c }),
        Err(_) => Some(' '),
    }
}

const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TARGET_BYTES: usize = 4096;

pub(crate) struct Relationships<'a> {
    folder: &'a str,
    entries: Vec<(String, String)>,
}

pub(crate) struct Package<'a> {
    archive: zip::ZipArchive<Cursor<&'a [u8]>>,
    exact: HashMap<String, usize>,
    loosened: HashMap<String, String>,
    left: u64,
    kind: &'static str,
}

impl<'a> Package<'a> {
    pub(crate) fn open(bytes: &'a [u8], kind: &'static str) -> Result<Self, String> {
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken(kind))?;
        let mut exact = HashMap::new();
        let mut loosened = HashMap::new();
        for (index, name) in archive.file_names().enumerate() {
            let Ok(name) = name else { continue };
            loosened
                .entry(loose(&name))
                .or_insert_with(|| name.to_string());
            exact.insert(name.into_owned(), index);
        }
        Ok(Self {
            archive,
            exact,
            loosened,
            left: MAX_XML_BYTES,
            kind,
        })
    }

    pub(crate) fn broken(&self) -> String {
        broken(self.kind)
    }

    pub(crate) fn read(&mut self, name: &str) -> Result<String, String> {
        let kind = self.kind;
        let index = self
            .find(name)
            .and_then(|name| self.exact.get(&name).copied())
            .ok_or_else(|| broken(kind))?;
        let entry = self.archive.by_index(index).map_err(|_| broken(kind))?;
        let mut xml = Vec::new();
        entry
            .take(self.left + 1)
            .read_to_end(&mut xml)
            .map_err(|_| broken(kind))?;
        self.left = self
            .left
            .checked_sub(xml.len() as u64)
            .ok_or_else(|| format!("{kind}の中身が大きすぎます"))?;
        let mut xml = String::from_utf8(xml).map_err(|_| broken(kind))?;
        if xml.starts_with('\u{FEFF}') {
            xml.remove(0);
        }
        Ok(xml)
    }

    pub(crate) fn find(&self, name: &str) -> Option<String> {
        if self.exact.contains_key(name) {
            return Some(name.to_string());
        }
        self.loosened.get(&loose(name)).cloned()
    }

    pub(crate) fn relationships<'f>(&mut self, folder: &'f str, main: &str) -> Relationships<'f> {
        let entries = self
            .read(&format!("{folder}_rels/{main}.rels"))
            .ok()
            .and_then(|xml| relationships(&xml))
            .unwrap_or_default();
        Relationships { folder, entries }
    }

    pub(crate) fn related(&self, relationships: &Relationships, kind: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        relationships
            .entries
            .iter()
            .filter(|(found, _)| found.ends_with(kind))
            .filter(|(_, target)| seen.insert(target.as_str()))
            .filter_map(|(_, target)| self.find(&resolve(relationships.folder, target)?))
            .collect()
    }

    pub(crate) fn main_part(&mut self, default: &str) -> String {
        let folder = default.split_inclusive('/').next().unwrap_or_default();
        let relationships = self.relationships("", "");
        self.related(&relationships, "/officeDocument")
            .into_iter()
            .find(|name| {
                name.get(..folder.len())
                    .is_some_and(|found| found.eq_ignore_ascii_case(folder))
            })
            .unwrap_or_else(|| default.to_string())
    }

    pub(crate) fn part(&self, relationships: &Relationships, kind: &str, default: &str) -> String {
        self.related(relationships, kind)
            .into_iter()
            .next()
            .unwrap_or_else(|| default.to_string())
    }

    pub(crate) fn parts(
        &self,
        relationships: &Relationships,
        kind: &str,
        prefixes: &[&str],
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut names: Vec<String> = prefixes
            .iter()
            .flat_map(|prefix| self.numbered(prefix))
            .chain(self.related(relationships, kind))
            .filter(|name| seen.insert(loose(name)))
            .collect();
        names.sort_by_cached_key(|name| {
            (
                trailing_number(name),
                name.to_ascii_lowercase(),
                name.clone(),
            )
        });
        names
    }

    pub(crate) fn read_optional(&mut self, name: &str) -> Result<Option<String>, String> {
        if self.find(name).is_none() {
            return Ok(None);
        }
        self.read(name).map(Some)
    }

    fn numbered(&self, prefix: &str) -> Vec<String> {
        let mut names: Vec<(u32, String, bool, String)> = self
            .exact
            .keys()
            .filter_map(|name| {
                let lower = name.to_ascii_lowercase();
                let number = lower
                    .strip_prefix(&prefix.to_ascii_lowercase())?
                    .strip_suffix(".xml")?
                    .parse()
                    .ok()?;
                let differs = !(name.starts_with(prefix) && name.ends_with(".xml"));
                Some((number, lower, differs, name.clone()))
            })
            .collect();
        names.sort_unstable();
        names.dedup_by(|next, first| next.1 == first.1);
        names.into_iter().map(|(.., name)| name).collect()
    }
}

fn trailing_number(name: &str) -> u32 {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    stem[stem.len() - digits..].parse().unwrap_or(u32::MAX)
}

fn relationships(xml: &str) -> Option<Vec<(String, String)>> {
    let mut reader = Reader::from_str(xml);
    let mut entries = Vec::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag)
                if tag.local_name().as_ref() == "Relationship" =>
            {
                let attribute = |name| {
                    let found = tag.try_get_attribute(name).ok()??;
                    let value = found.normalized_value(XmlVersion::Implicit1_0).ok()?;
                    Some(value.into_owned())
                };
                if attribute("TargetMode").as_deref() != Some("External") {
                    entries.extend(attribute("Type").zip(attribute("Target")));
                }
            }
            Event::Eof => return Some(entries),
            _ => {}
        }
    }
}

fn loose(name: &str) -> String {
    percent_decode(name)
        .unwrap_or_else(|| name.to_string())
        .to_ascii_lowercase()
}

fn resolve(folder: &str, target: &str) -> Option<String> {
    if target.len() > MAX_TARGET_BYTES {
        return None;
    }
    let (base, path) = match target.strip_prefix('/') {
        Some(absolute) => ("", absolute),
        None => (folder, target),
    };
    let mut parts = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn percent_decode(name: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let escaped = match (first, tail) {
            (b'%', [high, low, ..]) => (*high as char)
                .to_digit(16)
                .zip((*low as char).to_digit(16)),
            _ => None,
        };
        match escaped {
            Some((high, low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &tail[2..];
            }
            None => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

fn broken(kind: &str) -> String {
    format!("{kind}を読めませんでした。壊れているか、パスワードが付いています")
}
