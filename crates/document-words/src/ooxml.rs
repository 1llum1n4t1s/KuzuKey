//! docx・pptx・xlsx（zip に入った XML）の中身を読む。

use std::io::{Cursor, Read};

/// 展開した中身の上限（1 つのファイルで合わせて）。小さなファイルから大きな中身を作る細工に備える
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct Package<'a> {
    archive: zip::ZipArchive<Cursor<&'a [u8]>>,
    /// まだ展開してよい量
    left: u64,
    /// エラーの文に出す、文書の種類
    kind: &'static str,
}

impl<'a> Package<'a> {
    pub(crate) fn open(bytes: &'a [u8], kind: &'static str) -> Result<Self, String> {
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken(kind))?;
        Ok(Self {
            archive,
            left: MAX_XML_BYTES,
            kind,
        })
    }

    pub(crate) fn broken(&self) -> String {
        broken(self.kind)
    }

    pub(crate) fn read(&mut self, name: &str) -> Result<String, String> {
        let kind = self.kind;
        let entry = self.archive.by_name(name).map_err(|_| broken(kind))?;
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

    /// ファイルが無いときだけ `None`。あるのに読めないときはエラー
    pub(crate) fn read_optional(&mut self, name: &str) -> Result<Option<String>, String> {
        if self.archive.index_for_name(name).is_none() {
            return Ok(None);
        }
        self.read(name).map(Some)
    }

    /// `prefix` の後に番号が付いた XML（`slide3.xml` など）を、番号の順に返す
    pub(crate) fn numbered(&self, prefix: &str) -> Vec<String> {
        let mut names: Vec<(u32, String)> = self
            .archive
            .file_names()
            .flatten()
            .filter_map(|name| {
                let number = name.strip_prefix(prefix)?.strip_suffix(".xml")?;
                Some((number.parse().ok()?, name.to_string()))
            })
            .collect();
        names.sort_unstable();
        names.into_iter().map(|(_, name)| name).collect()
    }
}

fn broken(kind: &str) -> String {
    format!("{kind}を読めませんでした。壊れているか、パスワードが付いています")
}
