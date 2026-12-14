//! ダンプの読み込み: 記事名とカテゴリ（SQL）、記事の冒頭（XML）。

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use bzip2::read::MultiBzDecoder;

use crate::{reading, sql};

fn dump(dumps: &Path, name: &str) -> std::path::PathBuf {
    dumps.join(format!("jawiki-latest-{name}"))
}

fn title(field: &[u8]) -> String {
    String::from_utf8_lossy(field).replace('_', " ")
}

#[derive(Default)]
pub struct Category {
    pub pages: Vec<u32>,
    pub subcategories: Vec<String>,
}

pub struct Wiki {
    /// 名前空間 0 の非リダイレクト記事
    pub articles: HashMap<u32, String>,
    pub redirects: HashSet<String>,
    pub categories: HashMap<String, Category>,
}

pub fn load(dumps: &Path) -> io::Result<Wiki> {
    let mut articles = HashMap::new();
    let mut redirects = HashSet::new();
    let mut category_pages = HashMap::new();
    sql::for_each_row(&dump(dumps, "page.sql.gz"), "page", |f| {
        let id = sql::number(&f[0]) as u32;
        match (f[1].as_slice(), f[3].as_slice()) {
            (b"0", b"0") => {
                articles.insert(id, title(&f[2]));
            }
            (b"0", _) => {
                redirects.insert(title(&f[2]));
            }
            (b"14", _) => {
                category_pages.insert(id, title(&f[2]));
            }
            _ => {}
        }
    })?;
    let mut targets = HashMap::new();
    sql::for_each_row(&dump(dumps, "linktarget.sql.gz"), "linktarget", |f| {
        if f[1] == b"14" {
            targets.insert(sql::number(&f[0]), title(&f[2]));
        }
    })?;
    let mut categories: HashMap<String, Category> = HashMap::new();
    // 欄の順: cl_from, sortkey, timestamp, sortkey_prefix, cl_type, collation_id, cl_target_id
    sql::for_each_row(&dump(dumps, "categorylinks.sql.gz"), "categorylinks", |f| {
        let Some(target) = targets.get(&sql::number(&f[6])) else {
            return;
        };
        let from = sql::number(&f[0]) as u32;
        match f[4].as_slice() {
            b"page" if articles.contains_key(&from) => {
                categories
                    .entry(target.clone())
                    .or_default()
                    .pages
                    .push(from);
            }
            b"subcat" => {
                if let Some(name) = category_pages.get(&from) {
                    categories
                        .entry(target.clone())
                        .or_default()
                        .subcategories
                        .push(name.clone());
                }
            }
            _ => {}
        }
    })?;
    for category in categories.values_mut() {
        category.pages.sort_unstable();
        category.subcategories.sort();
    }
    Ok(Wiki {
        articles,
        redirects,
        categories,
    })
}

/// XML を流し読みして、読みが取れた記事を `id\t題名\t読み` で書き出す。
pub fn extract_readings(dumps: &Path, output: &Path) -> io::Result<(u64, u64)> {
    /// 冒頭として読む上限。最初の見出しより前だけを見る。
    const LEAD_LIMIT: usize = 48 * 1024;
    let file = File::open(dump(dumps, "pages-articles.xml.bz2"))?;
    let mut input = BufReader::with_capacity(1 << 20, MultiBzDecoder::new(BufReader::new(file)));
    let mut out = BufWriter::new(File::create(output)?);
    let (mut articles, mut found) = (0_u64, 0_u64);
    let mut line = Vec::new();
    let mut page_title = String::new();
    let mut lead = String::new();
    let (mut ns0, mut redirect, mut id, mut in_text, mut lead_done) =
        (false, false, None, false, false);
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let mut content: &str = &text;
        if !in_text {
            let tag = content.trim_start();
            if tag.starts_with("<page>") {
                (ns0, redirect, id, lead_done) = (false, false, None, false);
                lead.clear();
            } else if let Some(rest) = tag.strip_prefix("<title>") {
                page_title = reading::clean(rest.trim_end().trim_end_matches("</title>"));
            } else if tag.starts_with("<ns>0</ns>") {
                ns0 = true;
            } else if tag.starts_with("<redirect ") {
                redirect = true;
            } else if let Some(rest) = tag.strip_prefix("<id>") {
                if id.is_none() {
                    id = rest
                        .trim_end()
                        .trim_end_matches("</id>")
                        .parse::<u32>()
                        .ok();
                }
            } else if let Some(start) = content.find("<text") {
                let rest = &content[start..];
                let Some(close) = rest.find('>') else {
                    continue;
                };
                if rest[..close].ends_with('/') {
                    continue;
                }
                in_text = true;
                content = &rest[close + 1..];
            }
            if !in_text {
                continue;
            }
        }
        let (body, ended) = match content.find("</text>") {
            Some(end) => (&content[..end], true),
            None => (content, false),
        };
        if ns0 && !redirect && !lead_done {
            if body.starts_with("==") || lead.len() > LEAD_LIMIT {
                lead_done = true;
            } else {
                lead.push_str(body);
            }
        }
        if ended {
            in_text = false;
            if ns0 && !redirect {
                articles += 1;
                let base = reading::base_title(&page_title);
                if let (Some(id), Some(found_reading)) =
                    (id, reading::extract(&base, &reading::clean(&lead)))
                {
                    found += 1;
                    writeln!(out, "{id}\t{page_title}\t{found_reading}")?;
                }
            }
        }
    }
    out.flush()?;
    Ok((articles, found))
}

pub fn load_readings(path: &Path) -> io::Result<HashMap<u32, String>> {
    let mut readings = HashMap::new();
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        let mut fields = line.split('\t');
        if let (Some(id), Some(_), Some(reading)) = (fields.next(), fields.next(), fields.next())
            && let Ok(id) = id.parse()
        {
            readings.insert(id, reading.to_owned());
        }
    }
    Ok(readings)
}
