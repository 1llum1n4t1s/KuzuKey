pub mod check;
pub mod download;
mod http;
#[cfg(any(feature = "llama", test))]
mod lines;
#[cfg(feature = "llama")]
pub mod llama;
pub mod model;
pub mod prompt;
pub mod worker;

pub const WORKER_ARGUMENT: &str = "--rewrite-worker";

pub fn supported() -> bool {
    cfg!(feature = "llama") && shared::cpu_supports_zenzai()
}
