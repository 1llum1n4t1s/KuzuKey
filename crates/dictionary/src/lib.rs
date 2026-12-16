//! 配布する辞書（`Dictionary`）を作る道具の共通部分。
//!
//! - `dictionary-build`: Mozc の辞書と azooKey の辞書を混ぜる（ADR-035）
//! - `affinity-build`: 文章から、単語どうしの相性と単語の点数の表を作る（ADR-036・ADR-037）

pub mod format {
    use std::error::Error;
    use std::fs;
    use std::path::Path;

    /// 辞書の1行
    pub struct Row {
        pub ruby: String,
        pub word: String,
        pub lcid: i64,
        pub rcid: i64,
        pub mid: i64,
        pub value: f32,
    }

    /// 単語の点数に足す値の表（`words.bin`）で使う鍵
    pub fn word_key(word: &str, lcid: i64, rcid: i64) -> (u32, u32) {
        let mut hash = 2_166_136_261_u32;
        for byte in word.bytes() {
            hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
        }
        (hash, (lcid as u32) << 16 | rcid as u32)
    }

    fn array<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Box<dyn Error>> {
        Ok(bytes
            .get(at..at + N)
            .ok_or("loudstxt3 is truncated")?
            .try_into()?)
    }

    fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Box<dyn Error>> {
        Ok(u16::from_le_bytes(array(bytes, at)?))
    }

    fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Box<dyn Error>> {
        Ok(u32::from_le_bytes(array(bytes, at)?))
    }

    /// 辞書のフォルダーの `loudstxt3` を全部読む。順番はファイル名と中の並びで決まる
    pub fn read_rows(dictionary: &Path) -> Result<Vec<Row>, Box<dyn Error>> {
        let mut files = fs::read_dir(dictionary.join("louds"))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        files.retain(|path| path.extension().is_some_and(|e| e == "loudstxt3"));
        files.sort();
        let mut rows = Vec::new();
        for file in files {
            let bytes = fs::read(&file)?;
            let count = usize::from(u16_at(&bytes, 0)?);
            for index in 0..count {
                let start = u32_at(&bytes, 2 + index * 4)? as usize;
                let end = if index + 1 < count {
                    u32_at(&bytes, 6 + index * 4)? as usize
                } else {
                    bytes.len()
                };
                let words = usize::from(u16_at(&bytes, start)?);
                if words == 0 {
                    continue;
                }
                let text = bytes
                    .get(start + 2 + words * 10..end)
                    .ok_or("loudstxt3 is truncated")?;
                let mut text = std::str::from_utf8(text)?.split('\t');
                let ruby = text.next().ok_or("no ruby")?;
                for word in 0..words {
                    let at = start + 2 + word * 10;
                    // 表記が読みと同じ語は、空で入っている
                    let word = match text.next().ok_or("no word")? {
                        "" => ruby,
                        word => word,
                    };
                    rows.push(Row {
                        ruby: ruby.into(),
                        word: word.into(),
                        lcid: u16_at(&bytes, at)?.into(),
                        rcid: u16_at(&bytes, at + 2)?.into(),
                        mid: u16_at(&bytes, at + 4)?.into(),
                        value: f32::from_le_bytes(array(&bytes, at + 6)?),
                    });
                }
            }
        }
        Ok(rows)
    }

    /// 接続表の1行（左の語の `rcid` の行）を、`size` 個の点数に広げて読む
    pub fn read_connection(
        dictionary: &Path,
        rcid: usize,
        size: usize,
    ) -> Result<Vec<f32>, Box<dyn Error>> {
        let bytes = fs::read(dictionary.join(format!("cb/{rcid}.binary")))?;
        let mut entries = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|entry| entry.as_slice());
        let value = |entry: &[u8]| -> Result<f32, Box<dyn Error>> {
            Ok(f32::from_le_bytes(array(entry, 4)?))
        };
        // 先頭は、行に書いていない品詞の点数
        let mut line = vec![value(entries.next().ok_or("empty connection")?)?; size];
        for entry in entries {
            let lcid = u32_at(entry, 0)? as usize;
            *line.get_mut(lcid).ok_or("unknown part of speech")? = value(entry)?;
        }
        Ok(line)
    }

    /// `read_connection` で読める形にする。いちばん多い点数を省く
    #[must_use]
    pub fn connection_bytes(line: &[f32]) -> Vec<u8> {
        let mut counts = std::collections::BTreeMap::<u32, usize>::new();
        for value in line {
            *counts.entry(value.to_bits()).or_default() += 1;
        }
        let common = counts
            .iter()
            .max_by_key(|(_, count)| **count)
            .map_or(0, |(value, _)| *value);
        let mut bytes = Vec::new();
        let mut put = |lcid: i32, value: f32| {
            bytes.extend(lcid.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        };
        put(-1, f32::from_bits(common));
        for (lcid, value) in line.iter().enumerate() {
            if value.to_bits() != common {
                put(lcid as i32, *value);
            }
        }
        bytes
    }
}
