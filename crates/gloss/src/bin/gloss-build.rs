//! 語釈ファイルを作る。
//!
//! - `gloss-build <Wiktionary のダンプ> <日本語 WordNet の XML> <wikipedia.tsv.bz2> <supplement.tsv> <出力フォルダー> <日付>`:
//!   出力フォルダーに `gloss.bin` と `LICENSE.txt` を書く。
//! - `gloss-build wikipedia <Wikipedia のダンプ> <Mozc の dictionary_oss> <出力する wikipedia.tsv.bz2>`:
//!   変換辞書にある語の記事の導入の段落を集める。ダンプが約 5 GB あるので、結果を `crates/gloss/data` に置いておく。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["wikipedia", dump, words, out] => {
            collect_wikipedia(Path::new(dump), Path::new(words), Path::new(out))
        }
        [wiktionary, wnja, wikipedia, supplement, out_dir, date] => build(
            Path::new(wiktionary),
            Path::new(wnja),
            Path::new(wikipedia),
            Path::new(supplement),
            Path::new(out_dir),
            date,
        ),
        _ => {
            eprintln!("usage: gloss-build <wiktionary.xml.bz2> <wnja.xml> <wikipedia.tsv.bz2> <supplement.tsv> <output dir> <dump date>\n       gloss-build wikipedia <wikipedia.xml.bz2> <dictionary_oss> <output.tsv.bz2>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gloss-build: {error}");
            ExitCode::FAILURE
        }
    }
}

fn build(
    wiktionary: &Path,
    wnja: &Path,
    wikipedia: &Path,
    supplement: &Path,
    out_dir: &Path,
    date: &str,
) -> std::io::Result<()> {
    let mut entries = read_wiktionary(open(wiktionary)?)?;
    println!("wiktionary: {}", entries.len());
    let words = gloss::wnja::extract(&std::fs::read_to_string(wnja)?);
    println!("wnja: +{}", fill(&mut entries, words));
    let mut articles = String::new();
    open(wikipedia)?.read_to_string(&mut articles)?;
    let articles = articles.lines().filter_map(|line| {
        let (word, value) = line.split_once('\t')?;
        Some((word.to_string(), value.to_string()))
    });
    println!("wikipedia: +{}", fill(&mut entries, articles));
    let written = std::fs::read_to_string(supplement)?;
    println!("supplement: +{}", add_supplement(&mut entries, &written));
    let bytes = gloss::encode(&entries);
    std::fs::create_dir_all(out_dir)?;
    std::fs::write(out_dir.join("gloss.bin"), &bytes)?;
    std::fs::write(out_dir.join("LICENSE.txt"), license(date))?;
    println!("{} entries, {} bytes", entries.len(), bytes.len());
    Ok(())
}

fn open(path: &Path) -> std::io::Result<impl BufRead> {
    Ok(BufReader::new(bzip2::read::MultiBzDecoder::new(
        File::open(path)?,
    )))
}

/// まだ無い語だけを足し、足した数を返す。
fn fill(
    entries: &mut BTreeMap<String, String>,
    more: impl IntoIterator<Item = (String, String)>,
) -> usize {
    let before = entries.len();
    for (word, value) in more {
        entries.entry(word).or_insert(value);
    }
    entries.len() - before
}

/// AI が書いた語釈（`表記<TAB>読み<TAB>品詞<TAB>語釈`）を足し、足した・足し加えた語の数を返す。
/// 上の出典を優先する。同じ表記がすでにあるときは、どの語義も当たらない読みの行だけを足す。
fn add_supplement(entries: &mut BTreeMap<String, String>, written: &str) -> usize {
    let mut words = BTreeMap::<&str, Vec<&str>>::new();
    for (word, line) in written.lines().filter_map(|line| line.split_once('\t')) {
        words.entry(word).or_default().push(line);
    }
    let mut added = 0;
    for (word, mut lines) in words {
        if let Some(value) = entries.get(word) {
            lines.retain(|line| {
                line.split('\t').next().is_some_and(|readings| {
                    readings
                        .split(',')
                        .all(|reading| gloss::senses_for(value, reading).is_empty())
                })
            });
        }
        if lines.is_empty() {
            continue;
        }
        let value = entries.entry(word.to_string()).or_default();
        for line in lines {
            if !value.is_empty() {
                value.push('\n');
            }
            value.push_str(line);
        }
        added += 1;
    }
    added
}

/// Wiktionary の項目から語釈を集める。
fn read_wiktionary(reader: impl BufRead) -> std::io::Result<BTreeMap<String, String>> {
    let mut entries = BTreeMap::new();
    let mut homonyms = Vec::new();
    let mut characters = Vec::new();
    let mut redirects = Vec::new();
    read_pages(reader, |page| match page.redirect {
        Some(target) => redirects.push((page.title, target)),
        None => {
            homonyms.extend(gloss::wikitext::homonyms(&page.title, &page.text));
            if let Some(value) = gloss::wikitext::extract(&page.title, &page.text) {
                entries.insert(page.title, value);
            } else if let Some(value) = gloss::wikitext::character_meanings(&page.title, &page.text)
            {
                characters.push((page.title, value));
            }
        }
    })?;
    gloss::wikitext::resolve_kanji_forms(&mut entries);
    // 同じ表記が読みの違う 2 つの項目にあるときは、両方を残す
    let mut described = BTreeMap::<String, Vec<String>>::new();
    for (word, line) in homonyms {
        let lines = described.entry(word).or_default();
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    let described = described
        .into_iter()
        .map(|(word, lines)| (word, lines.join("\n")));
    fill(&mut entries, described);
    let redirected: Vec<(String, String)> = redirects
        .into_iter()
        .filter_map(|(title, target)| Some((title, entries.get(&target)?.clone())))
        .collect();
    fill(&mut entries, redirected);
    fill(&mut entries, characters);
    Ok(entries)
}

/// 変換辞書にある語の、Wikipedia の記事の書き出しを集める。転送の語には、転送先の題を添える。
fn collect_wikipedia(dump: &Path, words: &Path, out: &Path) -> std::io::Result<()> {
    let mut wanted = HashSet::new();
    for file in std::fs::read_dir(words)? {
        let path = file?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("dictionary") && name.ends_with(".txt") {
            for line in std::fs::read_to_string(&path)?.lines() {
                // 1 文字の語は、記事が字そのものの説明になる
                wanted.extend(
                    line.split('\t')
                        .nth(4)
                        .filter(|word| word.chars().count() > 1)
                        .map(str::to_string),
                );
            }
        }
    }
    let mut articles = HashMap::new();
    let mut redirects = Vec::new();
    // 導入の長さ（文字数で切る前）の分布を、上限を決めるために数える
    let mut lengths = Vec::new();
    read_pages(open(dump)?, |page| match page.redirect {
        Some(target) => {
            if wanted.contains(&page.title) {
                redirects.push((page.title, target));
            }
        }
        None => {
            if let Some((value, length)) =
                gloss::wikipedia::extract_with_length(&page.title, &page.text)
            {
                if wanted.contains(&page.title) {
                    lengths.push(length);
                }
                articles.insert(page.title, value);
            }
        }
    })?;
    lengths.sort_unstable();
    let percentile = |percent: usize| lengths.get(lengths.len() * percent / 100).copied();
    println!(
        "lead length (chars, before the cap) of {} words: p50 {:?}, p75 {:?}, p90 {:?}, p95 {:?}, p99 {:?}, max {:?}",
        lengths.len(),
        percentile(50),
        percentile(75),
        percentile(90),
        percentile(95),
        percentile(99),
        lengths.last()
    );
    let mut found: BTreeMap<&String, String> = redirects
        .iter()
        .filter_map(|(title, target)| {
            let gloss = articles.get(target)?.splitn(3, '\t').nth(2)?;
            Some((title, format!("\t名詞\t→ {target}。{gloss}")))
        })
        .collect();
    found.extend(
        articles
            .iter()
            .filter(|(title, _)| wanted.contains(*title))
            .map(|(title, value)| (title, value.clone())),
    );
    let mut encoder = bzip2::write::BzEncoder::new(File::create(out)?, bzip2::Compression::best());
    for (title, value) in &found {
        writeln!(encoder, "{title}\t{value}")?;
    }
    encoder.finish()?;
    println!("{} of {} words", found.len(), wanted.len());
    Ok(())
}

struct Page {
    title: String,
    /// 転送先。
    redirect: Option<String>,
    text: String,
}

/// ダンプを 1 行ずつ読み、標準名前空間の項目を渡す。
fn read_pages(mut reader: impl BufRead, mut visit: impl FnMut(Page)) -> std::io::Result<()> {
    let mut title = String::new();
    let mut namespace = String::new();
    let mut redirect = None;
    let mut text: Option<String> = None;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        if reader.read_until(b'\n', &mut buffer)? == 0 {
            return Ok(());
        }
        let line = String::from_utf8_lossy(&buffer);
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(body) = text.as_mut() {
            body.push('\n');
            body.push_str(line);
        } else if line.contains("<page>") {
            title.clear();
            namespace.clear();
            redirect = None;
        } else if let Some(value) = tag_value(line, "title") {
            title = gloss::unescape(value);
        } else if let Some(value) = tag_value(line, "ns") {
            namespace = value.to_string();
        } else if let Some(rest) = line.trim_start().strip_prefix("<redirect title=\"") {
            redirect = rest
                .split_once('"')
                .map(|(target, _)| gloss::unescape(target));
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
        // 閉じるタグは、本文の最後の行にだけある
        if text.is_some() && line.contains("</text>") {
            let mut body = text.take().unwrap_or_default();
            if let Some(end) = body.rfind("</text>") {
                body.truncate(end);
            }
            if namespace == "0" && !title.is_empty() {
                visit(Page {
                    title: title.clone(),
                    redirect: redirect.take(),
                    text: gloss::unescape(&body),
                });
            }
        }
    }
}

/// `<tag>値</tag>` の 1 行から値を取る。
fn tag_value<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    let line = line.trim();
    line.strip_prefix(&format!("<{tag}>"))?
        .strip_suffix(&format!("</{tag}>"))
}

fn license(date: &str) -> String {
    format!(
        "KuzuKey の語釈データ（gloss.bin）\r\n\
         \r\n\
         次の 4 つを、この順で合わせたものです（前のものに無い語や読みだけを、後のもので補っています）。\r\n\
         このファイル（gloss.bin）は CC BY-SA 4.0 で利用できます。KuzuKey のプログラムのライセンスには影響しません。\r\n\
         \r\n\
         1. Wiktionary 日本語版（https://ja.wiktionary.org/）のダンプ {date}\r\n\
         各項目の執筆者は、各項目の履歴（https://ja.wiktionary.org/wiki/<見出し語>?action=history）にあります。\r\n\
         ライセンス: Creative Commons 表示-継承 4.0 国際（CC BY-SA 4.0）\r\n\
         https://creativecommons.org/licenses/by-sa/4.0/deed.ja\r\n\
         変更: 日本語の語釈（語義・下位の語義）・用例・類義語・語源だけを取り出し、リンクとテンプレートを文字に直し、\r\n\
         1 項目につき 20 語義まで（1 つの読みにつき 8 まで）・1 語義につき 300 文字までに切り詰めました。\r\n\
         用例は 1 語義につき 2 件まで・100 文字までのもの、下位の語義は 1 語義につき 3 件まで、類義語は 160 文字まで、\r\n\
         語源は 300 文字までとし、用例の出典の書誌情報は除きました。載せていない節を指す 2 文目以降の文（「以下、」など）から後ろは除きました。\r\n\
         読みの項目から漢字表記の項目へ語義を移しました。\r\n\
         \r\n\
         2. 日本語 WordNet 2.1（https://bond-lab.github.io/wnja/）\r\n\
         変更: 語ごとに、概念の日本語の語釈を 1 つの読みにつき 5 まで、その概念の用例のうち語の表記を含むものを 1 語義につき 1 件まで取り出しました。\r\n\
         条文は、この下にあります。\r\n\
         \r\n\
         3. Wikipedia 日本語版（https://ja.wikipedia.org/）のダンプ {WIKIPEDIA_DATE}\r\n\
         各記事の執筆者は、各記事の履歴（https://ja.wikipedia.org/wiki/<題>?action=history）にあります。\r\n\
         ライセンス: Creative Commons 表示-継承 4.0 国際（CC BY-SA 4.0）\r\n\
         変更: 変換辞書にある語の記事から、導入の段落（最初の見出しより前の本文）を、完結した文の単位で 900 文字までに切り詰めて\r\n\
         取り出しました（リンク・テンプレート・脚注・表・URL、載せていない部分を指す 2 文目以降の文は除きました）。\r\n\
         \r\n\
         4. AI が書いた語釈\r\n\
         上の 3 つに語釈が無い、よく使う語の一部は、Anthropic の AI「Claude」が書きました。\r\n\
         人による全件の確認はしていないので、誤りを含むことがあります。\r\n\
         \r\n\
         {line}\r\n\
         \r\n\
         {wnja}",
        line = "=".repeat(79),
        wnja = include_str!("../../data/wnja-LICENSE.txt")
            .replace("\r\n", "\n")
            .replace('\n', "\r\n"),
    )
}

/// `data/wikipedia.tsv.bz2` を作ったダンプの日付。
const WIKIPEDIA_DATE: &str = "20261201";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplement_adds_only_missing_words_and_readings() {
        let mut entries =
            BTreeMap::from([("市場".to_string(), "しじょう\t名詞\t元。".to_string())]);
        let written =
            "市場\tしじょう\t名詞\t捨てる。\n市場\tいちば\t名詞\t足す。\n語\tご\t名詞\t新しい。\n";
        assert_eq!(add_supplement(&mut entries, written), 2);
        assert_eq!(
            entries["市場"],
            "しじょう\t名詞\t元。\nいちば\t名詞\t足す。"
        );
        assert_eq!(entries["語"], "ご\t名詞\t新しい。");
    }

    #[test]
    fn reads_main_namespace_pages_and_follows_redirects() {
        let dump = "<mediawiki>\n\
  <page>\n    <title>辞書</title>\n    <ns>0</ns>\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">=={{L|ja}}==\n==={{noun}}===\n#言葉を集めた[[本]]。&lt;br&gt;\n==English==</text>\n    </revision>\n  </page>\n\
  <page>\n    <title>辞典</title>\n    <ns>0</ns>\n    <redirect title=\"辞書\" />\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">#REDIRECT [[辞書]]</text>\n    </revision>\n  </page>\n\
  <page>\n    <title>Wiktionary:案内</title>\n    <ns>4</ns>\n    <revision>\n      <text bytes=\"1\" xml:space=\"preserve\">=={{L|ja}}==\n==={{noun}}===\n#名前空間が違う。</text>\n    </revision>\n  </page>\n\
</mediawiki>\n";
        let entries = read_wiktionary(dump.as_bytes()).expect("reads");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries["辞書"], "\t名詞\t言葉を集めた本。");
        assert_eq!(entries["辞典"], entries["辞書"]);
    }
}
