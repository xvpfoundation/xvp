//! Translate FFmpeg track descriptions into WebCodecs identifiers. Missing
//! or truncated configuration records must never be indexed unchecked.

use wasm_bindgen::prelude::*;
use xvp_core::media::{self, Candidates, Decoder, Renewal, Renewals};
use xvp_picture::mpeg4;

/// Select the full reader for sources that need decoding during inspection.
#[wasm_bindgen]
pub fn needs_decoders(format: &str, origin: f64, width: u32, height: u32) -> bool {
    media::needs_decoders(format, origin, width, height)
}

/// Whether a raw stream is more likely a game container, by its extension.
#[wasm_bindgen]
pub fn misread_container(format: &str, extension: &str) -> bool {
    media::misread_container(format, extension)
}

/// Whether the main software module decodes this audio codec.
#[wasm_bindgen]
pub fn bundled_audio(codec: &str) -> bool {
    media::bundled_audio(codec)
}

/// Decide whether the host can submit video packets with reliable timestamps.
#[wasm_bindgen]
pub fn packet_timestamps_usable(format: &str, codec: &str) -> bool {
    media::packet_timestamps_usable(format, codec)
}

/// Check source duration and normalize shifted Matroska timestamps.
#[wasm_bindgen]
pub fn media_duration(format: &str, duration: f64, origin: f64) -> Option<f64> {
    media::duration(format, duration, origin)
}

/// Decoder choices for both tracks. Never restore a rejected decoder on seek.
#[wasm_bindgen]
pub struct DecoderPlan {
    video: Candidates,
    audio: Candidates,
}

#[wasm_bindgen]
impl DecoderPlan {
    /// Build a plan from browser capability probes, XVP's own decoders and software
    /// availability.
    #[wasm_bindgen(constructor)]
    pub fn new(
        video: bool,
        own_video: bool,
        software_video: bool,
        audio: bool,
        own_audio: bool,
        software_audio: bool,
    ) -> Self {
        Self {
            video: Candidates {
                platform: video,
                own: own_video,
                software: software_video,
            },
            audio: Candidates {
                platform: audio,
                own: own_audio,
                software: software_audio,
            },
        }
    }

    /// Retire the selected decoder. A false result means video cannot continue.
    pub fn reject(&mut self, video: bool) -> bool {
        if video {
            self.video.reject() != Decoder::Unavailable
        } else if self.audio.selected() != Decoder::Unavailable {
            self.audio.reject();
            true
        } else {
            false
        }
    }

    /// Would the track have no decoder without the selected one?
    pub fn last(&self, video: bool) -> bool {
        if video { self.video } else { self.audio }.last()
    }

    /// The application has turned software decoding off since the file was opened.
    pub fn leave_software(&mut self) {
        self.video.software = false;
        self.audio.software = false;
    }

    /// Is any video decoder available?
    pub fn playable(&self) -> bool {
        self.video.selected() != Decoder::Unavailable
    }

    /// Does XVP decode the video track by itself?
    pub fn own_video(&self) -> bool {
        self.video.selected() == Decoder::Own
    }

    /// Does the video track require software decoding?
    pub fn software_video(&self) -> bool {
        self.video.selected() == Decoder::Software
    }

    /// Does XVP decode the audio track by itself?
    pub fn own_audio(&self) -> bool {
        self.audio.selected() == Decoder::Own
    }

    /// Does the audio track require software decoding?
    pub fn software_audio(&self) -> bool {
        self.audio.selected() == Decoder::Software
    }

    /// Is the audio track missing or exhausted?
    pub fn silent(&self) -> bool {
        self.audio.selected() == Decoder::Unavailable
    }
}

/// Ask XVP's own decoder about a track, with its configuration or its first packet.
/// Undefined if it cannot decode the track. Otherwise the width and height of one sample,
/// or nothing if the data does not describe the pictures.
#[wasm_bindgen]
pub fn own_pictures(codec: &str, data: &[u8]) -> Option<Vec<u32>> {
    if codec != "mpeg4" {
        return None;
    }
    let shape = mpeg4::examine(data).ok()?;
    Some(shape.map_or_else(Vec::new, |(_, (width, height))| vec![width, height]))
}

/// How a track goes on when its last decoder fails.
#[wasm_bindgen]
#[derive(Default)]
pub struct DecoderRenewals {
    renewals: Renewals,
    hardware: bool,
}

#[wasm_bindgen]
impl DecoderRenewals {
    /// Start for one position of one track.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The decoder failed. `returned` says whether it has output anything since the last
    /// failure. The result is how many seconds to leave out behind the last output, or
    /// undefined to give up.
    pub fn fail(&mut self, returned: bool) -> Option<f64> {
        let renewal = self.renewals.fail(returned)?;
        self.hardware = renewal == Renewal::Hardware;
        Some(match renewal {
            Renewal::Again | Renewal::Hardware => 0.,
            Renewal::Behind(part) => part.as_secs_f64(),
        })
    }

    /// Should the next decoder be one in hardware?
    #[wasm_bindgen(getter)]
    pub fn hardware(&self) -> bool {
        self.hardware
    }
}

/// Whether the pictures of a small video need the standard-definition color
/// matrix, and then whether they use the full range. Browsers otherwise assume
/// the high-definition one, which shifts the colors.
#[wasm_bindgen]
pub fn standard_definition(codec: &str, width: u32, height: u32, extra: &[u8]) -> Option<bool> {
    let small = xvp_core::media::is_standard_definition(width, height);
    match codec {
        "h264" => {
            let signal = xvp_core::transmux::avc_signal(extra)?;
            (small && signal.matrix == 2).then_some(signal.full)
        }
        // The format defines no other matrix.
        "vp8" => Some(false),
        _ => None,
    }
}

/// Return the WebCodecs codec string for a platform video candidate.
#[wasm_bindgen]
pub fn video_codec(name: &str, profile: i32, level: i32, extra: &[u8]) -> Option<String> {
    media::video_codec(name, profile, level, extra)
}

/// The configuration that WebCodecs wants beside the packets. H.264 and HEVC with start
/// codes, which begin with a zero, carry it in the packets. A description would make a
/// decoder expect lengths in their place.
#[wasm_bindgen]
pub fn video_description(name: &str, extra: &[u8]) -> Option<Vec<u8>> {
    match (name, extra) {
        ("h264" | "hevc", [0, ..]) | (_, []) => None,
        _ => Some(extra.to_vec()),
    }
}

/// Map only verified sample layouts. Other PCM packing and byte orders must
/// go through software conversion even if a generic PCM probe would succeed.
#[wasm_bindgen]
pub fn audio_codec(name: &str, profile: i32, extra: &[u8]) -> Option<String> {
    match name {
        "aac" => {
            let object = extra
                .first()
                .map_or_else(|| profile.saturating_add(1), |v| i32::from(v >> 3));
            (1..=31)
                .contains(&object)
                .then(|| format!("mp4a.40.{object}"))
        }
        "mp3" | "opus" | "vorbis" | "flac" => Some(name.into()),
        "pcm_s16le" => Some("pcm-s16".into()),
        _ => None,
    }
}

/// WebCodecs expects a complete FLAC metadata block including the marker.
/// FFmpeg usually supplies the bare 34-byte STREAMINFO payload.
#[wasm_bindgen]
pub fn audio_description(name: &str, extra: &[u8]) -> Option<Vec<u8>> {
    match name {
        "flac" if extra.len() == 34 => Some([b"fLaC\x80\0\0\x22".as_slice(), extra].concat()),
        "aac" | "opus" | "vorbis" | "flac" if !extra.is_empty() => Some(extra.to_vec()),
        _ => None,
    }
}

/// Compute the canvas size and drawing transform once when opening a file.
/// Returns surface width, surface height, draw width, draw height and the
/// six coefficients of the affine transform, in canvas order.
#[wasm_bindgen]
pub fn display_geometry(
    width: u32,
    height: u32,
    rotation: f64,
    numerator: i32,
    denominator: i32,
) -> Option<Vec<i32>> {
    let display = xvp_core::display::Display::new(width, height, rotation, numerator, denominator)?;
    let (w, h) = display.surface();
    let mut geometry = vec![
        w as i32,
        h as i32,
        display.width as i32,
        display.height as i32,
    ];
    geometry.extend(display.transform());
    Some(geometry)
}

/// Inspect a compressed file attachment before exposing it as album art.
#[wasm_bindgen]
pub fn artwork_mime(bytes: &[u8]) -> Option<String> {
    xvp_core::artwork::mime(bytes).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_failures_are_independent() {
        let mut plan = DecoderPlan::new(true, true, true, true, true, true);
        assert!(plan.reject(false));
        assert!(plan.own_audio());
        assert!(plan.reject(false));
        assert!(plan.software_audio());
        assert!(!plan.software_video());
        assert!(plan.reject(false));
        assert!(plan.silent());
        assert!(plan.reject(true));
        assert!(plan.own_video());
        assert!(plan.reject(true));
        assert!(plan.software_video());
        assert!(!plan.reject(true));
        assert!(!plan.playable());
    }

    #[test]
    fn only_a_stream_that_the_decoder_knows_is_its_own() {
        // Advanced Simple Profile, 320 by 240, as FFmpeg writes it.
        let mut config = *b"\0\0\x01\xb0\xf1\0\0\x01\xb5\xa9\x13\0\0\x01\0\0\0\x01\x20\x08\xd4\x8d\x08\0\xcd\x0a\x04\x1e\x14\x10\x3f";
        assert_eq!(own_pictures("mpeg4", &config), Some(vec![1, 1]));
        assert_eq!(own_pictures("mpeg2video", &config), None);
        assert_eq!(own_pictures("mpeg4", &config[..11]), Some(vec![]));
        config[22] = 0x18; // A shape other than a rectangle.
        assert_eq!(own_pictures("mpeg4", &config), None);
    }

    #[test]
    fn the_last_decoder_of_a_track_is_known() {
        let mut plan = DecoderPlan::new(true, false, true, true, true, false);
        assert!(!plan.last(true) && !plan.last(false));
        plan.leave_software();
        assert!(plan.last(true) && !plan.last(false));
        assert!(!plan.reject(true));
    }

    #[test]
    fn only_the_second_try_asks_for_hardware() {
        let mut renewals = DecoderRenewals::new();
        let tries: Vec<_> = (0..4)
            .map(|_| (renewals.fail(false), renewals.hardware()))
            .collect();
        assert_eq!(tries[..2], [(Some(0.), false), (Some(0.), true)]);
        assert_eq!(tries[2..], [(Some(0.1), false), (Some(0.5), false)]);
    }

    #[test]
    fn headers_with_start_codes_are_no_description() {
        assert_eq!(video_description("h264", &[0, 0, 0, 1, 0x67]), None);
        assert_eq!(video_description("hevc", &[0, 0, 1, 0x40]), None);
        assert_eq!(video_description("h264", &[]), None);
        let record = [1, 100, 0, 40];
        assert_eq!(
            video_description("h264", &record).as_deref(),
            Some(&record[..])
        );
        assert_eq!(
            video_description("vp9", &[0, 1]).as_deref(),
            Some(&[0, 1][..])
        );
    }

    #[test]
    fn audio_layouts_cannot_silently_change_byte_order() {
        assert_eq!(audio_codec("pcm_f32be", 0, &[]), None);
        assert_eq!(audio_codec("pcm_s24le", 0, &[]), None);
        assert_eq!(
            audio_codec("aac", -99, &[0x12, 0x10]).as_deref(),
            Some("mp4a.40.2")
        );
        let header = audio_description("flac", &[0; 34]).unwrap();
        assert_eq!(&header[..8], b"fLaC\x80\0\0\x22");
    }
}
