//! Browser playlist bindings. The host resolves relative references against
//! the final response URL before applying its origin and credential checks.

use wasm_bindgen::prelude::*;
use xvp_core::playlist::{Invalid, MAX_BYTES, MAX_ENTRIES, Playlist, Protocol};

/// Classify a URL pathname. An ordinary file has no streaming protocol.
#[wasm_bindgen(unchecked_return_type = "'hls' | 'dash' | 'ts' | 'playlist' | undefined")]
pub fn protocol_for(path: &str) -> Option<String> {
    Some(
        match Protocol::from_path(path) {
            Protocol::File => return None,
            Protocol::Hls => "hls",
            Protocol::Broadcast => "ts",
            Protocol::Dash => "dash",
            Protocol::Playlist => "playlist",
        }
        .into(),
    )
}

/// Parse a channel list into alternating reference and label strings in a
/// single boundary crossing. Return `None` for an HLS manifest, which the streaming
/// engine plays.
#[wasm_bindgen]
pub fn parse_playlist(input: &str) -> Result<Option<Vec<String>>, JsError> {
    let list = Playlist::parse(input).map_err(|error| {
        JsError::new(&match error {
            Invalid::Syntax => "This is not a playlist format XVP reads.".to_owned(),
            Invalid::Entries => format!("This playlist exceeds {MAX_ENTRIES} entries."),
            Invalid::Size => format!("This playlist exceeds {} MiB.", MAX_BYTES >> 20),
        })
    })?;
    let Playlist::Channels(entries) = list else {
        return Ok(None);
    };
    Ok(Some(
        entries
            .into_iter()
            .flat_map(|entry| [entry.reference, entry.title])
            .collect(),
    ))
}

/// Navigate a finite queue. A zero direction means natural end-of-media,
/// where repeat-one applies. Explicit skips always move to another entry.
#[wasm_bindgen]
pub fn queue_destination(
    count: usize,
    current: usize,
    direction: i32,
    repeat: &str,
) -> Option<usize> {
    xvp_core::navigation::queue_destination(count, current, direction, repeat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_one_only_affects_natural_end() {
        assert_eq!(queue_destination(3, 1, 0, "one"), Some(1));
        assert_eq!(queue_destination(3, 1, 1, "one"), Some(2));
        assert_eq!(queue_destination(3, 0, -1, "all"), Some(2));
        assert_eq!(queue_destination(3, 2, 1, "all"), Some(0));
        assert_eq!(queue_destination(3, 2, 0, "off"), None);
        assert_eq!(queue_destination(0, 0, -1, "all"), None);
    }
}
