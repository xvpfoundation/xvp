//! Hand damaged and hostile data to everything that reads it.
//!
//! Every input follows from its number, so a failure names all that it takes to
//! see it again. `XVP_INPUTS` asks for more than the usual few, and `XVP_INPUT`
//! for just one.

use roxmltree as _; // Linked through the library, unused in this integration test.

#[path = "damaged/change.rs"]
mod change;
#[path = "damaged/downloads.rs"]
mod downloads;
#[path = "damaged/readers.rs"]
mod readers;
#[path = "damaged/service.rs"]
mod service;

use change::Random;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::{Duration, Instant},
};

/// Nothing that arrives from a network may keep a player busy for longer. The
/// limit is generous, because the test also runs unoptimised on busy machines.
const PATIENCE: Duration = Duration::from_secs(10);

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Run a check for many numbers, and say which one fails.
fn try_all(name: &str, usual: u64, check: impl Fn(&mut Random)) {
    let count = number("XVP_INPUTS").unwrap_or(usual);
    let all = number("XVP_INPUT").map_or(0..count, |only| only..only + 1);
    for input in all {
        let begin = Instant::now();
        let check = AssertUnwindSafe(|| check(&mut Random::new(name, input)));
        assert!(catch_unwind(check).is_ok(), "{name}: input {input} failed");
        let took = begin.elapsed();
        assert!(took < PATIENCE, "{name}: input {input} took {took:?}");
    }
}

#[test]
fn damaged_manifests_are_read_or_refused() {
    try_all("hls", 1_500, readers::hls);
    try_all("dash", 600, readers::dash);
    try_all("smooth", 600, readers::smooth);
    try_all("channels", 1_500, readers::channels);
}

#[test]
fn damaged_subtitles_are_read_or_refused() {
    try_all("subtitles", 1_500, readers::subtitles);
    try_all("subtitle segments", 1_000, readers::subtitle_segments);
    try_all("captions inside pictures", 300, readers::broadcast);
}

#[test]
fn damaged_teletext_is_read_or_refused() {
    try_all("teletext", 1_000, readers::teletext);
}

#[test]
fn damaged_media_is_read_or_refused() {
    try_all("film", 400, readers::film);
    try_all("recording", 400, readers::recording);
    try_all("archive", 600, readers::archive);
    try_all("tags", 600, readers::tags);
    try_all("frames", 1_000, readers::frames);
    try_all("sound", 1_000, readers::sound);
    try_all("mixed streams", 1_000, readers::mixed);
    try_all("pages", 1_000, readers::pages);
    try_all("fragments", 400, readers::fragments);
    try_all("stream", 1_000, readers::stream);
    try_all("transport stream", 300, readers::transport_stream);
    try_all("broadcasts", 1_000, readers::broadcasts);
    try_all("pieces", 600, readers::pieces);
    try_all("index", 1_000, readers::index);
    try_all("station", 600, readers::station);
}

#[test]
fn a_download_ends_with_all_of_its_files_or_an_error() {
    try_all("downloads", 1_000, downloads::session);
}

#[test]
fn a_hostile_service_gets_no_more_than_a_polite_player() {
    try_all("service", 400, service::session);
}
