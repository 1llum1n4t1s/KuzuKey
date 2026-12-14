//! MediaWiki の SQL ダンプ（`INSERT INTO ... VALUES (...),(...);`）を行ごとに読む。

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use flate2::read::MultiGzDecoder;

/// `table` の全行を、欄（引用符とエスケープを外したバイト列）の並びで渡す。
pub fn for_each_row(path: &Path, table: &str, mut visit: impl FnMut(&[Vec<u8>])) -> io::Result<()> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(1 << 20, MultiGzDecoder::new(BufReader::new(file)));
    let prefix = format!("INSERT INTO `{table}` VALUES");
    let mut line = Vec::new();
    let mut fields: Vec<Vec<u8>> = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        // 新しい MariaDB のダンプは `VALUES` のあと改行し、1 行に 1 行分を書く
        let values = match line.strip_prefix(prefix.as_bytes()) {
            Some(values) => values,
            None if line.starts_with(b"(") => &line,
            None => continue,
        };
        parse_values(values, &mut fields, &mut visit);
    }
}

fn parse_values(values: &[u8], fields: &mut Vec<Vec<u8>>, visit: &mut impl FnMut(&[Vec<u8>])) {
    let mut i = 0;
    while i < values.len() {
        if values[i] != b'(' {
            i += 1;
            continue;
        }
        i += 1;
        let mut count = 0;
        loop {
            if count == fields.len() {
                fields.push(Vec::new());
            }
            let field = &mut fields[count];
            field.clear();
            if values[i] == b'\'' {
                i += 1;
                while values[i] != b'\'' {
                    if values[i] == b'\\' {
                        i += 1;
                        field.push(match values[i] {
                            b'0' => 0,
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            b'Z' => 26,
                            other => other,
                        });
                    } else {
                        field.push(values[i]);
                    }
                    i += 1;
                }
                i += 1;
            } else {
                while values[i] != b',' && values[i] != b')' {
                    field.push(values[i]);
                    i += 1;
                }
            }
            count += 1;
            let end = values[i] == b')';
            i += 1;
            if end {
                break;
            }
        }
        visit(&fields[..count]);
    }
}

pub fn number(field: &[u8]) -> u64 {
    std::str::from_utf8(field)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_rows_with_escaped_strings() {
        let mut rows = Vec::new();
        parse_values(
            b"(1,'a\\'),(b',NULL),(2,'',0);\n",
            &mut Vec::new(),
            &mut |f| rows.push(f.to_vec()),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            [b"1".to_vec(), b"a'),(b".to_vec(), b"NULL".to_vec()]
        );
        assert_eq!(rows[1], [b"2".to_vec(), Vec::new(), b"0".to_vec()]);
    }
}
