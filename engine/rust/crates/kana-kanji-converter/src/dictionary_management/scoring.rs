use std::path::Path;

use serde_json::Value;

use super::affinity::{Affinity, Weights};
use crate::PValue;

const FORMAT: u64 = 3;

#[derive(Debug)]
pub struct Scoring {
    pub threshold: PValue,
    pub eos: bool,
    pub affinity: Affinity,
    pub learned: PValue,
}

impl Default for Scoring {
    fn default() -> Self {
        Self {
            threshold: -17.0,
            eos: false,
            affinity: Affinity::default(),
            learned: 0.0,
        }
    }
}

impl Scoring {
    #[must_use]
    pub fn load(dictionary: &Path) -> Self {
        Self::load_with(dictionary, true)
    }

    pub(super) fn load_with(dictionary: &Path, wait: bool) -> Self {
        let path = dictionary.join("scoring.json");
        let failures = crate::file_system::read_failures();
        let Ok(json) = crate::file_system::retry_read(wait, || std::fs::read(&path)) else {
            return Self::default();
        };
        Self::parse(&json, dictionary, wait).unwrap_or_else(|| {
            if failures == crate::file_system::read_failures() {
                eprintln!("scoring.json is broken; using the default scoring");
            }
            Self::default()
        })
    }

    fn parse(json: &[u8], dictionary: &Path, wait: bool) -> Option<Self> {
        let json: Value = serde_json::from_slice(json).ok()?;
        if json.get("format")?.as_u64()? != FORMAT {
            return None;
        }
        let number = |value: &Value, key: &str| {
            let number = value.get(key)?.as_f64()? as PValue;
            number.is_finite().then_some(number)
        };
        let affinity = json.get("affinity")?;
        Some(Self {
            threshold: number(&json, "threshold")?,
            eos: json.get("eos")?.as_bool()?,
            affinity: Affinity::load_with(
                wait,
                &dictionary.join("affinity.bin"),
                Weights {
                    content: number(affinity, "content")?,
                    content_cap: number(affinity, "content_cap")?,
                    neighbor: number(affinity, "neighbor")?,
                    far: number(affinity, "far")?,
                    far_cap: number(affinity, "far_cap")?,
                },
            )?,
            learned: number(&json, "learned")?,
        })
    }
}
