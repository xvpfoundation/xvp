//! Validate every observation before grouping repeated browser runs.
//! Report order follows worker completion, so iteration numbers are explicit.

use crate::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Control,
    Fail,
    Partial,
    Unsupported,
    Manual,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub id: String,
    pub iteration: usize,
    pub status: Status,
    pub first_frame_ms: Option<u64>,
    pub ready_ms: Option<u64>,
    pub seek_ms: Option<u64>,
    pub frames: Option<u64>,
    pub drops: Option<u64>,
    pub max_motion_gap_ms: Option<u64>,
    pub max_sound_gap_ms: Option<u64>,
    pub buffering_events: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Completion {
    Timestamp(String),
    Flag(bool),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    key: String,
    browser: String,
    version: String,
    // The browser runner omits the switch unless --software was passed.
    #[serde(default)]
    software: bool,
    #[serde(default)]
    installed: bool,
    jobs: usize,
    repeat: usize,
    total: usize,
    finished: Option<Completion>,
    results: Vec<Observation>,
    mode: Option<String>,
    soak_seconds: Option<u64>,
}

pub type Cases<'a> = BTreeMap<&'a str, Vec<&'a Observation>>;

impl Report {
    pub fn compatible(&self, other: &Self) -> Result<()> {
        if self.key != other.key || self.browser != other.browser || self.jobs != other.jobs {
            return Err("Compare the same corpus, browser family and worker count".into());
        }
        if self.version.trim().is_empty() || self.version != other.version {
            return Err("Compare runs with the same browser version".into());
        }
        if self.installed != other.installed {
            return Err("Compare runs with the same browser session model".into());
        }
        if self.software != other.software {
            return Err("Compare runs with the same --software setting".into());
        }
        // A short seek probe cannot establish full playback or sustained recovery.
        if self.mode != other.mode || self.soak_seconds != other.soak_seconds {
            return Err("Compare the same test mode and soak duration".into());
        }
        Ok(())
    }

    pub fn cases(&self) -> Result<Cases<'_>> {
        let finished = match &self.finished {
            Some(Completion::Timestamp(time)) => !time.trim().is_empty(),
            Some(Completion::Flag(flag)) => *flag,
            None => false,
        };
        if !finished || self.total == 0 || self.results.len() != self.total || self.repeat == 0 {
            return Err("Use completed reports".into());
        }
        let mut cases = Cases::new();
        for row in &self.results {
            if row.id.is_empty() {
                return Err("Missing case ID".into());
            }
            cases.entry(&row.id).or_default().push(row);
        }
        for (id, rows) in &mut cases {
            rows.sort_unstable_by_key(|row| row.iteration);
            if rows.len() != self.repeat || !rows.iter().map(|r| r.iteration).eq(1..=self.repeat) {
                return Err(format!("Missing or duplicated iterations for {id}").into());
            }
        }
        Ok(cases)
    }
}
