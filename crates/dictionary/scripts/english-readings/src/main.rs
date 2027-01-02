
use std::io::{BufRead as _, Write as _};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model = e2k::C2K::embedded()?;
    let mut out = std::io::stdout().lock();
    for word in std::io::stdin().lock().lines() {
        let word = word?;
        writeln!(out, "{word}\t{}", model.infer(&word))?;
    }
    Ok(())
}
