use std::io::Write;

#[cfg(windows)]
const NEWLINE: &str = "\r\n";
#[cfg(not(windows))]
const NEWLINE: &str = "\n";

pub fn print_line(text: &str) {
    let text = if cfg!(windows) {
        text.replace('\n', NEWLINE)
    } else {
        text.to_owned()
    };
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.write_all(NEWLINE.as_bytes());
}
