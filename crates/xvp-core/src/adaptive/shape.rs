//! What a manifest declares about the size of a picture, its rate and the sound.

use crate::decimal;

/// How large, how fast or how wide the media is. A source can leave out any of it, and
/// what it says is a hint. Only the media itself is certain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Width and height of the picture in pixels.
    pub size: Option<(u32, u32)>,
    /// Pictures in a thousand seconds.
    pub pace: Option<u32>,
    /// Channels of the sound.
    pub channels: Option<u32>,
}

impl Shape {
    /// Pictures per second.
    pub fn frame_rate(self) -> Option<f64> {
        self.pace.map(|pace| f64::from(pace) / 1000.)
    }

    /// What holds for both.
    pub fn common(self, other: Self) -> Self {
        Self {
            size: self.size.filter(|_| self.size == other.size),
            pace: self.pace.filter(|_| self.pace == other.pace),
            channels: self.channels.filter(|_| self.channels == other.channels),
        }
    }

    /// Read RESOLUTION and FRAME-RATE of HLS.
    pub(super) fn hls(resolution: &str, rate: Option<&str>) -> Self {
        Self {
            size: resolution
                .split_once(['x', 'X'])
                .and_then(|(width, height)| size(width, height)),
            pace: rate.and_then(pace),
            channels: None,
        }
    }

    /// Read the attributes of a DASH representation.
    pub(super) fn dash<'a>(attribute: impl Fn(&str) -> Option<&'a str>) -> Self {
        Self {
            size: attribute("width")
                .zip(attribute("height"))
                .and_then(|(width, height)| size(width, height)),
            pace: attribute("frameRate").and_then(pace),
            channels: None,
        }
    }
}

fn size(width: &str, height: &str) -> Option<(u32, u32)> {
    let side = |text: &str| {
        text.trim()
            .parse()
            .ok()
            .filter(|n| (1..=65_535).contains(n))
    };
    Some((side(width)?, side(height)?))
}

/// A decimal number such as 29.970, or a fraction such as 30000/1001.
fn pace(text: &str) -> Option<u32> {
    let (above, below) = text.split_once('/').unwrap_or((text, "1"));
    let number = |text: &str| decimal::number(text.trim());
    let pace = (number(above)? / number(below)? * 1000.).round();
    // This refuses what is no number too.
    (1. ..=1_000_000.).contains(&pace).then_some(pace as u32)
}

/// CHANNELS of HLS, such as "6" or "16/JOC".
pub(super) fn hls_channels(text: &str) -> Option<u32> {
    counted(text.split('/').next()?)
}

fn counted(text: &str) -> Option<u32> {
    text.trim().parse().ok().filter(|n| (1..=128).contains(n))
}

/// The scheme of DASH that simply counts channels.
pub(super) const CHANNEL_COUNT: &str = "urn:mpeg:dash:23003:3:audio_channel_configuration:2011";

/// AudioChannelConfiguration of DASH.
pub(super) fn dash_channels(scheme: &str, value: &str) -> Option<u32> {
    match scheme {
        CHANNEL_COUNT => counted(value),
        // The number of a layout in ISO/IEC 23091-3.
        "urn:mpeg:mpegB:cicp:ChannelConfiguration" => match value.trim().parse().ok()? {
            count @ 1..=6 => Some(count),
            9 => Some(3),
            10 => Some(4),
            11 => Some(7),
            7 | 12 | 14 => Some(8),
            16 => Some(10),
            13 => Some(24),
            17 | 19 => Some(12),
            18 | 20 => Some(14),
            _ => None,
        },
        // One bit for each speaker, or for a pair, as in ETSI TS 102 366, E.1.3.8.
        "tag:dolby.com,2014:dash:audio_channel_configuration:2011"
        | "urn:dolby:dash:audio_channel_configuration:2011" => {
            const PAIRS: u16 = 0x0674;
            let speakers = u16::from_str_radix(value.trim(), 16).ok()?;
            let count = speakers.count_ones() + (speakers & PAIRS).count_ones();
            (count > 0).then_some(count)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolution_needs_both_sides() {
        let size = |text| Shape::hls(text, None).size;
        assert_eq!(size("1920x1080"), Some((1920, 1080)));
        for broken in [
            "",
            "1920",
            "1920x",
            "x1080",
            "0x1080",
            "-1x5",
            "70000x1",
            "1920x1080p",
        ] {
            assert_eq!(size(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_rate_is_a_number_or_a_fraction() {
        let rate = |text| Shape::hls("", Some(text)).frame_rate();
        assert_eq!(rate("29.970"), Some(29.97));
        assert_eq!(rate("24000/1001"), Some(23.976));
        assert_eq!(rate("50"), Some(50.));
        for broken in ["", "0", "-25", "25/0", "0/0", "NaN", "inf", "1e9", "a/b"] {
            assert_eq!(rate(broken), None, "{broken}");
        }
    }

    #[test]
    fn channels_are_counted_in_every_scheme() {
        assert_eq!(hls_channels("6"), Some(6));
        assert_eq!(hls_channels("16/JOC"), Some(16));
        assert_eq!(hls_channels("0"), None);
        assert_eq!(hls_channels(""), None);

        assert_eq!(dash_channels(CHANNEL_COUNT, "2"), Some(2));
        let layout = "urn:mpeg:mpegB:cicp:ChannelConfiguration";
        assert_eq!(dash_channels(layout, "6"), Some(6));
        assert_eq!(dash_channels(layout, "12"), Some(8));
        assert_eq!(dash_channels(layout, "19"), Some(12));
        assert_eq!(dash_channels(layout, "99"), None);
        let dolby = "tag:dolby.com,2014:dash:audio_channel_configuration:2011";
        // 1.0, 2.0, 5.1 and 7.1.
        for (speakers, count) in [("4000", 1), ("A000", 2), ("F801", 6), ("FA01", 8)] {
            assert_eq!(dash_channels(dolby, speakers), Some(count), "{speakers}");
        }
        assert_eq!(dash_channels(dolby, "0000"), None);
        assert_eq!(dash_channels("urn:example", "2"), None);
    }
}
