//! docx・pptx・xlsx（zip に入った XML）の中身を読む。

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use quick_xml::events::{BytesRef, Event};
use quick_xml::{Reader, XmlVersion};

/// `&#x845B;` のような数値の文字参照が指す文字。指す値が不正か制御文字なら、空白。
/// `&amp;` などの名前の参照は `None`
pub(crate) fn numeric_reference(reference: &BytesRef) -> Option<char> {
    match reference.resolve_char_ref() {
        Ok(found) => found.map(|c| if c.is_control() { ' ' } else { c }),
        Err(_) => Some(' '),
    }
}

/// 展開した中身の上限（1 つのファイルで合わせて）。小さなファイルから大きな中身を作る細工に備える
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;
/// これより長い指し先は使わない（解決する手間が長さに比例する）
const MAX_TARGET_BYTES: usize = 4096;

/// ある部品の関係の一覧
pub(crate) struct Relationships<'a> {
    /// 指し先の基準のフォルダー
    folder: &'a str,
    /// 種類と指し先
    entries: Vec<(String, String)>,
}

pub(crate) struct Package<'a> {
    archive: zip::ZipArchive<Cursor<&'a [u8]>>,
    /// 実際の部品名と、その番号。zip の名前での検索は、非 ASCII の名前が見つからないと全部の
    /// 項目を調べるので使わない
    exact: HashMap<String, usize>,
    /// `loose` でそろえた名前と、実際の部品名
    loosened: HashMap<String, String>,
    /// まだ展開してよい量
    left: u64,
    /// エラーの文に出す、文書の種類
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

    /// 部品の実際の名前。OOXML の部品名は ASCII の大文字小文字を区別せず、項目名だけが
    /// パーセントエンコードされていることもある（同じ名前があれば優先する）
    pub(crate) fn find(&self, name: &str) -> Option<String> {
        if self.exact.contains_key(name) {
            return Some(name.to_string());
        }
        self.loosened.get(&loose(name)).cloned()
    }

    /// `folder` の `main` の関係。読めなければ空
    pub(crate) fn relationships<'f>(&mut self, folder: &'f str, main: &str) -> Relationships<'f> {
        let entries = self
            .read(&format!("{folder}_rels/{main}.rels"))
            .ok()
            .and_then(|xml| relationships(&xml))
            .unwrap_or_default();
        Relationships { folder, entries }
    }

    /// 関係のうち、種類が `kind` で終わるものが指す部品で、実在するもの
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

    /// 文書の本体の部品。`_rels/.rels` が指すもののうち、`default` と同じ一番上のフォルダーの下に
    /// 実在するもの。無ければ `default`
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

    /// 関係が指す部品を 1 つ。解決できなければ `default`
    pub(crate) fn part(&self, relationships: &Relationships, kind: &str, default: &str) -> String {
        self.related(relationships, kind)
            .into_iter()
            .next()
            .unwrap_or_else(|| default.to_string())
    }

    /// `prefixes` のどれかに番号が付いた名前の部品と、関係が指す部品を合わせて、名前の末尾の番号の順に返す。
    /// 関係は足すだけなので、一部が解決できなくても番号の部品は落ちない
    pub(crate) fn parts(
        &self,
        relationships: &Relationships,
        kind: &str,
        prefixes: &[&str],
    ) -> Vec<String> {
        // 書き方だけが違う名前は、番号で見つけたほうを読む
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

    /// ファイルが無いときだけ `None`。あるのに読めないときはエラー
    pub(crate) fn read_optional(&mut self, name: &str) -> Result<Option<String>, String> {
        if self.find(name).is_none() {
            return Ok(None);
        }
        self.read(name).map(Some)
    }

    /// `prefix` の後に番号が付いた XML（`slide3.xml` など）を、番号の順に返す
    fn numbered(&self, prefix: &str) -> Vec<String> {
        // 番号、小文字の名前、決まった大文字小文字と違うか、実際の名前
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

/// `slide3.xml` の 3。番号の無い名前は後ろに並べる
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
                // 属性値の `&amp;` などは戻してから使う
                let attribute = |name| {
                    let found = tag.try_get_attribute(name).ok()??;
                    let value = found.normalized_value(XmlVersion::Implicit1_0).ok()?;
                    Some(value.into_owned())
                };
                // 外部の指し先はパッケージの部品ではない
                if attribute("TargetMode").as_deref() != Some("External") {
                    // 標準の 2 つの形式（transitional と strict）で、種類は名前空間だけが違う
                    entries.extend(attribute("Type").zip(attribute("Target")));
                }
            }
            Event::Eof => return Some(entries),
            _ => {}
        }
    }
}

/// 部品名の書き方の違いをそろえる
fn loose(name: &str) -> String {
    percent_decode(name)
        .unwrap_or_else(|| name.to_string())
        .to_ascii_lowercase()
}

/// `folder` を基準にした指し先の部品名。パッケージの外を指すものは `None`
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

/// `%73` のようなパーセントエンコードを戻す。UTF-8 にならなければ `None`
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
