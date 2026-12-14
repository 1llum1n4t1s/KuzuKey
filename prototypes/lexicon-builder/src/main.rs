//! 日本語版 Wikipedia のダンプから分野ごとの追加辞書を作る試作。
//!
//! ```text
//! lexicon-builder extract  <dumps> <readings.tsv>
//! lexicon-builder tree     <dumps> <depth> <category>...
//! lexicon-builder generate <dumps> <readings.tsv> <domains.toml> <Dictionary> <out> [issues.json]
//! lexicon-builder evaluate <Dictionary> <emoji.txt> <out> <louds-dir>
//! ```

mod evaluate;
mod generate;
mod reading;
mod sql;
mod wiki;

use std::io;
use std::path::Path;
use std::time::Instant;

use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

fn peak_memory_bytes() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: 自プロセスの疑似ハンドルと、大きさを合わせた出力先を渡している。
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    if ok == 0 {
        0
    } else {
        counters.PeakWorkingSetSize
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let started = Instant::now();
    match args.as_slice() {
        ["extract", dumps, output] => {
            let (articles, found) = wiki::extract_readings(Path::new(dumps), Path::new(output))?;
            println!("articles={articles} with_reading={found}");
        }
        ["tree", dumps, depth, roots @ ..] => {
            let wiki = wiki::load(Path::new(dumps))?;
            let depth = depth.parse().map_err(io::Error::other)?;
            for root in roots {
                println!("## {root} (exists={})", wiki.categories.contains_key(*root));
                for (name, level) in generate::walk(&wiki, &[(*root).to_owned()], depth, &[]) {
                    let (pages, subs) = wiki
                        .categories
                        .get(&name)
                        .map_or((0, 0), |c| (c.pages.len(), c.subcategories.len()));
                    println!("{level}\t{pages}\t{subs}\t{name}");
                }
            }
        }
        [
            "generate",
            dumps,
            readings,
            config,
            dictionary,
            out,
            words @ ..,
        ] => generate::run(
            Path::new(dumps),
            Path::new(readings),
            Path::new(config),
            &Path::new(dictionary).join("louds/charID.chid"),
            words.first().map(Path::new),
            Path::new(out),
        )?,
        ["evaluate", dictionary, emoji, out, louds] => {
            evaluate::run(
                Path::new(dictionary),
                Path::new(emoji),
                Path::new(out),
                Path::new(louds),
            )?;
        }
        _ => return Err(io::Error::other("使い方は src/main.rs の冒頭を参照")),
    }
    eprintln!(
        "elapsed={:.1}s peak_working_set={:.0}MiB",
        started.elapsed().as_secs_f64(),
        peak_memory_bytes() as f64 / 1048576.0
    );
    Ok(())
}
