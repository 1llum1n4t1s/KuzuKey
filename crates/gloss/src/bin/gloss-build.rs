//! Wiktionary 日本語版のダンプ（`jawiktionary-<日付>-pages-articles.xml.bz2`）から、語釈ファイルを作る。
//!
//! 使い方: `gloss-build <ダンプ> <出力フォルダー> <日付>`。出力フォルダーに `gloss.bin` と `LICENSE.txt` を書く。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dump, out_dir, date] = args.as_slice() else {
        eprintln!("usage: gloss-build <dump.xml.bz2> <output dir> <dump date>");
        return ExitCode::from(2);
    };
    match run(Path::new(dump), Path::new(out_dir), date) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gloss-build: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(dump: &Path, out_dir: &Path, date: &str) -> std::io::Result<()> {
    let reader = BufReader::new(bzip2::read::BzDecoder::new(File::open(dump)?));
    let mut entries = read_entries(reader)?;
    gloss::wikitext::resolve_kanji_forms(&mut entries);
    let bytes = gloss::encode(&entries);
    std::fs::create_dir_all(out_dir)?;
    std::fs::write(out_dir.join("gloss.bin"), &bytes)?;
    std::fs::write(out_dir.join("LICENSE.txt"), license(date))?;
    println!("{} entries, {} bytes", entries.len(), bytes.len());
    Ok(())
}

/// ダンプを 1 行ずつ読み、標準名前空間の（転送でない）項目から語釈を集める。
fn read_entries(mut reader: impl BufRead) -> std::io::Result<BTreeMap<String, String>> {
    let mut entries = BTreeMap::new();
    let mut title = String::new();
    let mut namespace = String::new();
    let mut redirect = false;
    let mut text: Option<String> = None;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        if reader.read_until(b'\n', &mut buffer)? == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&buffer);
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(body) = text.as_mut() {
            body.push('\n');
            body.push_str(line);
        } else if line.contains("<page>") {
            title.clear();
            namespace.clear();
            redirect = false;
        } else if let Some(value) = tag_value(line, "title") {
            title = unescape(value);
        } else if let Some(value) = tag_value(line, "ns") {
            namespace = value.to_string();
        } else if line.trim_start().starts_with("<redirect") {
            redirect = true;
        } else if let Some(start) = line.find("<text") {
            let rest = &line[start..];
            // `<text ... xml:space="preserve">` の後ろから本文が始まる（`<text ... />` は本文が無い）
            let Some(open_end) = rest.find('>') else {
                continue;
            };
            if rest[..open_end].ends_with('/') {
                continue;
            }
            text = Some(rest[open_end + 1..].to_string());
        }
        if let Some(body) = text.as_mut() {
            if let Some(end) = body.find("</text>") {
                body.truncate(end);
                let wikitext = unescape(body);
                if namespace == "0" && !redirect && !title.is_empty() {
                    if let Some(value) = gloss::wikitext::extract(&title, &wikitext) {
                        entries.insert(title.clone(), value);
                    }
                }
                text = None;
            }
        }
    }
    Ok(entries)
}

/// `<tag>値</tag>` の 1 行から値を取る。
fn tag_value<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    let line = line.trim();
    line.strip_prefix(&format!("<{tag}>"))?
        .strip_suffix(&format!("</{tag}>"))
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn license(date: &str) -> String {
    format!(
        "KuzuKey の語釈データ（gloss.bin）\r\n\
         \r\n\
         出典: Wiktionary 日本語版（https://ja.wiktionary.org/）のダンプ {date}\r\n\
         各項目の執筆者は、各項目の履歴（https://ja.wiktionary.org/wiki/<見出し語>?action=history）にあります。\r\n\
         ライセンス: Creative Commons 表示-継承 4.0 国際（CC BY-SA 4.0）\r\n\
         https://creativecommons.org/licenses/by-sa/4.0/deed.ja\r\n\
         \r\n\
         変更: 日本語の節にある品詞の見出しの下の語釈だけを取り出し、リンクとテンプレートを文字に直し、\r\n\
         1 項目につき 16 語義まで（1 つの読みにつき 5 まで）・1 語義につき 100 文字までに切り詰め、読みの項目から漢字表記の項目へ語義を移しました。\r\n\
         このファイル（gloss.bin）は、同じ CC BY-SA 4.0 で利用できます。KuzuKey のプログラムのライセンスには影響しません。\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_non_redirect_main_namespace_pages() {
        let dump = "<mediawiki>\n\
  <page>\n    <title>辞書</title>\n    <ns>0</ns>\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">=={{L|ja}}==\n==={{noun}}===\n#言葉を集めた[[本]]。&lt;br&gt;\n==English==</text>\n    </revision>\n  </page>\n\
  <page>\n    <title>辞典</title>\n    <ns>0</ns>\n    <redirect title=\"辞書\" />\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">#REDIRECT [[辞書]]</text>\n    </revision>\n  </page>\n\
  <page>\n    <title>Wiktionary:案内</title>\n    <ns>4</ns>\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">=={{L|ja}}==\n==={{noun}}===\n#名前空間が違う。</text>\n    </revision>\n  </page>\n\
</mediawiki>\n";
        let entries = read_entries(dump.as_bytes()).expect("reads");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries["辞書"], "\t名詞\t言葉を集めた本。");
    }
}
