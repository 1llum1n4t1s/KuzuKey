//! 分野の定義（domains.toml）に従ってカテゴリを辿り、追加辞書の TSV と件数を書き出す。

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::reading::{base_title, is_kana_only};
use crate::wiki::{self, Wiki};

#[derive(Deserialize)]
pub struct Config {
    domain: Vec<Domain>,
}

#[derive(Deserialize)]
struct Domain {
    name: String,
    /// 先に書いた group が記事を取る（同じ記事は 1 回だけ数える）
    group: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    name: String,
    roots: Vec<String>,
    depth: u32,
    /// この文字列を含むカテゴリは、その下も辿らない（末尾が `$` なら後方一致）
    #[serde(default)]
    exclude: Vec<String>,
}

/// 曖昧さ回避の記事が属するカテゴリ
const DISAMBIGUATION: [&str; 2] = ["すべての曖昧さ回避", "曖昧さ回避"];

#[derive(Default, Serialize)]
struct Counts {
    categories: usize,
    articles: usize,
    disambiguation_or_list: usize,
    with_reading: usize,
    kana_only: usize,
    /// かなだけの題名（読みの有無を問わない）
    kana_only_titles_all: usize,
    length_out_of_range: usize,
    unknown_character: usize,
    duplicate: usize,
    entries: usize,
}

/// 起点から下位カテゴリを辿る。戻り値は (カテゴリ名, 深さ) を浅い順。
pub fn walk(wiki: &Wiki, roots: &[String], depth: u32, exclude: &[String]) -> Vec<(String, u32)> {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut frontier: Vec<&str> = roots.iter().map(String::as_str).collect();
    let mut order = Vec::new();
    for level in 0..=depth {
        let mut next = Vec::new();
        for name in frontier {
            let excluded = exclude.iter().any(|word| match word.strip_suffix('$') {
                Some(suffix) => name.ends_with(suffix),
                None => name.contains(word.as_str()),
            });
            if excluded || !visited.insert(name) {
                continue;
            }
            order.push((name.to_owned(), level));
            if let Some(category) = wiki.categories.get(name) {
                next.extend(category.subcategories.iter().map(String::as_str));
            }
        }
        frontier = next;
    }
    order
}

/// 基本辞書の `charID.chid` にある文字
fn known_characters(charid: &Path) -> io::Result<HashSet<char>> {
    Ok(fs::read_to_string(charid)?.chars().collect())
}

pub fn run(
    dumps: &Path,
    readings: &Path,
    config: &Path,
    charid: &Path,
    words: Option<&Path>,
    out: &Path,
) -> io::Result<()> {
    let config: Config = toml::from_str(&fs::read_to_string(config)?).map_err(io::Error::other)?;
    let known = known_characters(charid)?;
    let wiki = wiki::load(dumps)?;
    let readings = wiki::load_readings(readings)?;
    let disambiguation: HashSet<u32> = DISAMBIGUATION
        .iter()
        .filter_map(|name| wiki.categories.get(*name))
        .flat_map(|c| c.pages.iter().copied())
        .collect();
    eprintln!(
        "articles={} redirects={} categories={} disambiguation={} readings={}",
        wiki.articles.len(),
        wiki.redirects.len(),
        wiki.categories.len(),
        disambiguation.len(),
        readings.len()
    );
    let usable = |reading: &str| {
        let length = reading.chars().count();
        (
            (3..=20).contains(&length),
            reading.chars().all(|c| known.contains(&c)),
        )
    };

    for domain in &config.domain {
        let mut taken: HashSet<u32> = HashSet::new();
        let mut entries: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut stats = BTreeMap::new();
        let mut category_list = String::new();
        for group in &domain.group {
            for root in &group.roots {
                if !wiki.categories.contains_key(root) {
                    return Err(io::Error::other(format!("カテゴリが無い: {root}")));
                }
            }
            let categories = walk(&wiki, &group.roots, group.depth, &group.exclude);
            let mut pages = BTreeSet::new();
            for (name, level) in &categories {
                let members = wiki.categories.get(name).map_or(&[][..], |c| &c.pages);
                category_list.push_str(&format!(
                    "{}\t{level}\t{}\t{name}\n",
                    group.name,
                    members.len()
                ));
                pages.extend(members.iter().copied().filter(|id| !taken.contains(id)));
            }
            taken.extend(pages.iter().copied());
            let mut counts = Counts {
                categories: categories.len(),
                articles: pages.len(),
                ..Default::default()
            };
            for id in pages {
                let title = &wiki.articles[&id];
                if disambiguation.contains(&id) || title.contains("一覧") {
                    counts.disambiguation_or_list += 1;
                    continue;
                }
                let surface = base_title(title);
                let kana_only = is_kana_only(&surface);
                counts.kana_only_titles_all += usize::from(kana_only);
                let Some(reading) = readings.get(&id) else {
                    continue;
                };
                counts.with_reading += 1;
                if kana_only {
                    counts.kana_only += 1;
                    continue;
                }
                match usable(reading) {
                    (false, _) => counts.length_out_of_range += 1,
                    (_, false) => counts.unknown_character += 1,
                    _ => match entries.entry((reading.clone(), surface)) {
                        Entry::Occupied(_) => counts.duplicate += 1,
                        Entry::Vacant(slot) => {
                            slot.insert(group.name.clone());
                            counts.entries += 1;
                        }
                    },
                }
            }
            stats.insert(group.name.clone(), counts);
        }
        let directory = out.join(&domain.name);
        fs::create_dir_all(&directory)?;
        let tsv: String = entries
            .iter()
            .map(|((r, s), g)| format!("{r}\t{s}\t{g}\n"))
            .collect();
        fs::write(directory.join("entries.tsv"), tsv)?;
        fs::write(directory.join("categories.tsv"), category_list)?;
        fs::write(
            directory.join("stats.json"),
            serde_json::to_string_pretty(&stats)?,
        )?;
        println!("{}: {}", domain.name, serde_json::to_string(&stats)?);
    }

    if let Some(words) = words {
        wanted(&wiki, &readings, words, &usable, &out.join("wanted"))?;
    }
    Ok(())
}

/// 依頼された語（issue の題名の「」内）のうち、読みが取れる語を数える。
fn wanted(
    wiki: &Wiki,
    readings: &HashMap<u32, String>,
    words: &Path,
    usable: &dyn Fn(&str) -> (bool, bool),
    directory: &Path,
) -> io::Result<()> {
    #[derive(Deserialize)]
    struct Issue {
        title: String,
    }
    let issues: Vec<Issue> = serde_json::from_slice(&fs::read(words)?)?;
    let total = issues.len();
    let requested: BTreeSet<String> = issues
        .iter()
        .filter_map(|issue| {
            let start = issue.title.find('「')? + '「'.len_utf8();
            let end = issue.title.rfind('」')?;
            Some(issue.title.get(start..end)?.nfc().collect())
        })
        .collect();
    let mut by_title: HashMap<String, Vec<u32>> = HashMap::new();
    for (id, title) in &wiki.articles {
        by_title.entry(base_title(title)).or_default().push(*id);
    }
    let redirects: HashSet<String> = wiki.redirects.iter().map(|t| base_title(t)).collect();
    let mut stats: BTreeMap<&str, usize> = BTreeMap::new();
    stats.insert("issues", total);
    stats.insert("words", requested.len());
    let mut tsv = String::new();
    let mut table = String::new();
    for word in &requested {
        let class = if is_kana_only(word) {
            "kana_only"
        } else if let Some(ids) = by_title.get(word) {
            let mut ids = ids.clone();
            ids.sort_unstable();
            match ids.iter().find_map(|id| readings.get(id)) {
                Some(reading) => {
                    if usable(reading) == (true, true) {
                        tsv.push_str(&format!("{reading}\t{word}\twanted\n"));
                        "reading_usable"
                    } else {
                        "reading_filtered_out"
                    }
                }
                None => "article_without_reading",
            }
        } else if redirects.contains(word) {
            "redirect_only"
        } else {
            "no_article"
        };
        *stats.entry(class).or_default() += 1;
        table.push_str(&format!("{word}\t{class}\n"));
    }
    fs::create_dir_all(directory)?;
    fs::write(directory.join("entries.tsv"), tsv)?;
    fs::write(directory.join("words.tsv"), table)?;
    fs::write(
        directory.join("stats.json"),
        serde_json::to_string_pretty(&stats)?,
    )?;
    println!("wanted: {}", serde_json::to_string(&stats)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::Category;

    #[test]
    fn walk_stops_at_depth_excluded_names_and_cycles() {
        let category = |subs: &[&str]| Category {
            pages: Vec::new(),
            subcategories: subs.iter().map(|s| (*s).to_owned()).collect(),
        };
        let wiki = Wiki {
            articles: HashMap::new(),
            redirects: HashSet::new(),
            categories: HashMap::from([
                ("a".to_owned(), category(&["b", "x作品"])),
                ("b".to_owned(), category(&["a", "c"])),
                ("c".to_owned(), category(&["d"])),
            ]),
        };
        let names: Vec<_> = walk(&wiki, &["a".to_owned()], 2, &["作品".to_owned()]);
        assert_eq!(
            names,
            [
                ("a".to_owned(), 0),
                ("b".to_owned(), 1),
                ("c".to_owned(), 2)
            ]
        );
    }
}
