//! Which of several tracks suits a viewer best. The core has the rule.
use xvp_core::reading::{Reading, Text, best};
use xvp_native::contain;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Track {
    language: String,
    is_forced: bool,
    is_default: bool,
    is_inside: bool,
}

#[derive(serde::Deserialize)]
#[serde(
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Question {
    /// The subtitles that are on before the viewer chooses any.
    First {
        offer: Vec<Track>,
        languages: Vec<String>,
        always: bool,
        forced_only: bool,
        captions: bool,
        sound: String,
    },
    /// The track in the best of these languages.
    Best {
        offer: Vec<Track>,
        languages: Vec<String>,
        forced: bool,
    },
}

fn texts(offer: &[Track]) -> Vec<Text<'_>> {
    offer
        .iter()
        .map(|track| Text {
            language: &track.language,
            forced: track.is_forced,
            default: track.is_default,
            inside: track.is_inside,
        })
        .collect()
}

fn answer(question: &[u8]) -> Option<usize> {
    match serde_json::from_slice(question).ok()? {
        Question::First {
            offer,
            languages,
            always,
            forced_only,
            captions,
            sound,
        } => {
            let reading = Reading {
                languages,
                always,
                forced_only,
                captions,
            };
            reading.pick(texts(&offer), &sound)
        }
        Question::Best {
            offer,
            languages,
            forced,
        } => best(&texts(&offer), &languages, forced),
    }
}

/// The place in the offer, or -1 if none suits.
///
/// # Safety
/// The caller lends size readable bytes for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_pick_track(question: *const u8, size: usize) -> i32 {
    if question.is_null() {
        return -1;
    }
    // SAFETY: The caller promises the same.
    let question = unsafe { std::slice::from_raw_parts(question, size) };
    contain(|| answer(question))
        .flatten()
        .and_then(|place| i32::try_from(place).ok())
        .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::answer;

    #[test]
    fn questions_get_a_place_in_the_offer() {
        let track = |language: &str, forced: bool| {
            format!(
                r#"{{"language":"{language}","isForced":{forced},"isDefault":false,"isInside":false}}"#
            )
        };
        let offer = [track("en", false), track("de", true), track("", false)].join(",");
        let first = |always, sound| {
            let question = format!(
                r#"{{"first":{{"offer":[{offer}],"languages":["es"],"always":{always},"forcedOnly":false,"captions":false,"sound":"{sound}"}}}}"#
            );
            answer(question.as_bytes())
        };
        assert_eq!(first(true, "de"), Some(2));
        assert_eq!(first(false, "de"), Some(1));
        assert_eq!(first(false, "es"), None);
        let best =
            format!(r#"{{"best":{{"offer":[{offer}],"languages":["eng"],"forced":false}}}}"#);
        assert_eq!(answer(best.as_bytes()), Some(0));
        assert_eq!(answer(b"{}"), None);
    }
}
