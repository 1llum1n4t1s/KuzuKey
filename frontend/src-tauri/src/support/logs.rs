//! お問い合わせに添付するログ（`shared::log` が書いたもの）。上限は UTF-16 の単位で、
//! 部品ごとに新しい行を残す（1 つの部品のエラーの繰り返しで、ほかが押し出されないようにする）。

use super::length;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// サービスの `diagnostics` の上限。
pub const LIMIT: usize = 20_000;
const COMPONENTS: [&str; 4] = ["client", "server", "ui", "launcher"];
/// 1 ファイルから読む末尾のバイト数。
const TAIL: u64 = 64 * 1024;
/// 利用者名を含みうるフォルダーの環境変数。AppData は利用者フォルダーの外に移せるので先に置き換える。
const FOLDERS: [&str; 2] = ["APPDATA", "USERPROFILE"];

fn tail(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(TAIL).read_to_end(&mut bytes)?;
        // 途中から読んだときの、欠けた先頭の行は捨てる
        if start > 0 {
            let end = bytes.iter().position(|&byte| byte == b'\n');
            bytes.drain(..end.map_or(bytes.len(), |end| end + 1));
        }
        Ok(bytes)
    };
    // 無い・読めないログは添付しないだけ
    String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
}

/// 日時・版・プロセス ID を除いた、レベルと本文。
fn message(line: &str) -> &str {
    line.splitn(5, ' ').nth(4).unwrap_or(line)
}

/// 続けて同じことを書いた行は、最後の 1 行と回数にする。
fn collapse(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .chunk_by(|a, b| message(a) == message(b))
        .filter_map(|group| {
            let last = group.last()?;
            Some(match group.len() {
                1 => last.to_string(),
                count => format!("{last} (×{count})"),
            })
        })
        .collect()
}

fn size(lines: &[String]) -> usize {
    lines.iter().map(|line| length(line) + 1).sum()
}

fn header(component: &str) -> String {
    format!("== {component} ==")
}

/// `directory` のログを、上限に収まる 1 つの文にする。無ければ空。
pub fn collect(directory: &Path) -> String {
    let folders =
        FOLDERS.map(|name| (format!("%{name}%"), std::env::var(name).unwrap_or_default()));
    let mut sections: Vec<(usize, Vec<String>)> = COMPONENTS
        .iter()
        .enumerate()
        .filter_map(|(order, component)| {
            let mut text = tail(&directory.join(format!("{component}.old.log")));
            text.push_str(&tail(&directory.join(format!("{component}.log"))));
            for (name, path) in folders.iter().filter(|(_, path)| !path.is_empty()) {
                text = text.replace(path, name);
            }
            let lines = collapse(&text);
            (!lines.is_empty()).then_some((order, lines))
        })
        .collect();

    let headers: usize = sections
        .iter()
        .map(|(order, _)| length(&header(COMPONENTS[*order])) + 1)
        .sum();
    let mut remaining = LIMIT - headers;
    // 短いものから配ると、余りが長いものに回る
    sections.sort_by_key(|(_, lines)| size(lines));
    let count = sections.len();
    for (index, (_, lines)) in sections.iter_mut().enumerate() {
        let mut share = remaining / (count - index);
        let kept = lines
            .iter()
            .rev()
            .take_while(|line| {
                let needed = length(line) + 1;
                let fits = needed <= share;
                if fits {
                    share -= needed;
                    remaining -= needed;
                }
                fits
            })
            .count();
        lines.drain(..lines.len() - kept);
    }
    sections.sort_by_key(|(order, _)| *order);

    sections
        .iter()
        .flat_map(|(order, lines)| {
            std::iter::once(header(COMPONENTS[*order])).chain(lines.iter().cloned())
        })
        .collect::<Vec<_>>()
        .join("\n")
}
