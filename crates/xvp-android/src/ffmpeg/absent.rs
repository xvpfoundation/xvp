//! What the add-on would do in an app that lacks it, for whoever wants to know why something
//! does not play. Nobody can ask a library that is not there, so these are lists.

use xvp_core::file;

/// The codecs that it decodes, by FFmpeg's name. Sound without compression is not among them,
/// because nobody needs help with that.
const CODECS: &[&str] = &[
    "aac",
    "aac_latm",
    "ac3",
    "adpcm_g722",
    "adpcm_ima_qt",
    "adpcm_ima_wav",
    "adpcm_ms",
    "adpcm_swf",
    "alac",
    "amr_nb",
    "amr_wb",
    "ape",
    "atrac3",
    "atrac3p",
    "av1",
    "avrp",
    "cfhd",
    "cinepak",
    "cook",
    "dnxhd",
    "dts",
    "dvvideo",
    "eac3",
    "ffv1",
    "ffvhuff",
    "flac",
    "flv1",
    "gsm",
    "gsm_ms",
    "h261",
    "h263",
    "h263i",
    "h264",
    "hevc",
    "huffyuv",
    "magicyuv",
    "mjpeg",
    "mjpegb",
    "mlp",
    "mp1",
    "mp2",
    "mp3",
    "mpeg1video",
    "mpeg2video",
    "mpeg4",
    "msmpeg4v1",
    "msmpeg4v2",
    "msmpeg4v3",
    "msrle",
    "msvideo1",
    "nellymoser",
    "opus",
    "pcm_bluray",
    "pcm_dvd",
    "prores",
    "qtrle",
    "r10k",
    "r210",
    "ra_144",
    "ra_288",
    "rawvideo",
    "rpza",
    "rv10",
    "rv20",
    "rv30",
    "rv40",
    "smc",
    "speex",
    "svq1",
    "svq3",
    "theora",
    "truehd",
    "tta",
    "utvideo",
    "v210",
    "vc1",
    "vorbis",
    "vp3",
    "vp4",
    "vp5",
    "vp6",
    "vp6a",
    "vp6f",
    "vp7",
    "vp8",
    "vp9",
    "vvc",
    "wavpack",
    "wmalossless",
    "wmapro",
    "wmav1",
    "wmav2",
    "wmavoice",
    "wmv1",
    "wmv2",
    "wmv3",
];

/// How the files begin that only the add-on reads.
const FILES: &[&[u8]] = &[
    // Windows Media.
    &[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11],
    // RealMedia, with pictures and with nothing but sound.
    b".RMF",
    b".ra\xfd",
    // MXF.
    &[
        0x06, 0x0e, 0x2b, 0x34, 0x02, 0x05, 0x01, 0x01, 0x0d, 0x01, 0x02,
    ],
    // GXF, and recordings of Windows.
    &[0, 0, 0, 0, 1, 0xbc],
    &[0xb7, 0xd8, 0x00, 0x20, 0x37, 0x49, 0xda, 0x11, 0xa6, 0x4e],
    // DV without a file around it.
    &[0x1f, 0x07, 0x00],
    b"nut/multimedia container\0",
    b"YUV4MPEG2",
    b"DKIF",
    // Sound: Wave64, Core Audio, Sun, Monkey's Audio, WavPack, True Audio and ATRAC.
    b"riff\x2e\x91\xcf\x11",
    b"caff\0\x01",
    b".snd",
    b"MAC ",
    b"wvpk",
    b"TTA1",
    b"EA3",
    b"ea3\x03",
    // DTS without a file around it.
    b"DTSHDHDR",
    &[0x7f, 0xfe, 0x80, 0x01],
    &[0xfe, 0x7f, 0x01, 0x80],
    // MPEG video without one, and H.264 and HEVC.
    &[0, 0, 1, 0xb3],
    &[0, 0, 1, 0xb0],
    &[0, 0, 0, 1, 0x67],
    &[0, 0, 0, 1, 0x40, 1],
];

/// Whether it would decode a codec.
pub fn decodes(codec: &str) -> bool {
    CODECS.contains(&codec)
}

/// Whether it would most likely play a file that begins like this, if nobody here does.
pub fn plays(head: &[u8]) -> bool {
    // Our readers know such a file. If one of them gives up, the reason is a codec without a
    // name far more often than damage.
    file::is_known_alone(head) || FILES.iter().any(|start| head.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the build calls a decoder whose codec has another name.
    fn codec(decoder: &str) -> &str {
        match decoder {
            "amrnb" => "amr_nb",
            "amrwb" => "amr_wb",
            "dca" => "dts",
            "flv" => "flv1",
            "libdav1d" => "av1",
            name => name.strip_suffix("float").unwrap_or(name),
        }
    }

    #[test]
    fn the_list_has_what_the_build_of_the_add_on_selects() {
        let recipes = [
            include_str!("../../../../codecs/configure.sh"),
            include_str!("../../../../xtask/src/codecs.rs"),
        ];
        let words = recipes
            .iter()
            .flat_map(|recipe| recipe.split(['"', ' ', '\n']));
        let lists = words.filter_map(|word| word.strip_prefix("--enable-decoder="));
        let decoders = lists.flat_map(|list| list.split(','));
        let is_plain = |codec: &str| {
            let is_disc = matches!(codec, "pcm_dvd" | "pcm_bluray");
            codec.starts_with("pcm_") && !is_disc
        };
        let is_text = |codec: &str| matches!(codec, "pgssub" | "dvdsub" | "dvbsub");
        let mut all: Vec<_> = decoders
            .map(codec)
            .filter(|codec| !is_plain(codec) && !is_text(codec) && !codec.is_empty())
            .collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all, CODECS);
    }

    #[test]
    fn a_file_shows_at_its_start_whether_the_add_on_reads_it() {
        for head in [
            &b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\x00\xaa"[..],
            b".RMF\0\0\0\x12",
            b"YUV4MPEG2 W320 H240",
            // An AVI file and a WAV file with something strange in them.
            b"RIFF\x10\x20\0\0AVI LIST",
            b"RIFF\x10\x20\0\0WAVEfmt ",
        ] {
            assert!(plays(head), "{head:?}");
        }
        for head in [
            &b""[..],
            b"<!DOCTYPE html>",
            b"\x89PNG\r\n\x1a\n",
            b"%PDF-1.7",
        ] {
            assert!(!plays(head), "{head:?}");
        }
    }
}
