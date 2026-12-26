//! Names that people know, for what files and streams call by a code.

/// Starts of codes, without capitals. The longer one comes first.
const CODECS: &[(&str, &str)] = &[
    ("avc", "H.264"),
    ("h264", "H.264"),
    ("h263", "H.263"),
    ("h261", "H.261"),
    ("hvc", "HEVC"),
    ("hev", "HEVC"),
    ("h265", "HEVC"),
    ("dvh", "Dolby Vision"),
    ("dva", "Dolby Vision"),
    ("vvc", "VVC"),
    ("av01", "AV1"),
    ("av1", "AV1"),
    ("vp09", "VP9"),
    ("vp9", "VP9"),
    ("vp08", "VP8"),
    ("vp8", "VP8"),
    ("mp4v", "MPEG-4"),
    ("mpeg4", "MPEG-4"),
    ("mpeg2video", "MPEG-2"),
    ("mpeg1video", "MPEG-1"),
    ("vc1", "VC-1"),
    ("prores", "ProRes"),
    ("apc", "ProRes"),
    ("ap4", "ProRes"),
    ("mjpeg", "Motion JPEG"),
    ("theora", "Theora"),
    ("mp4a.40.29", "HE-AAC v2"),
    ("mp4a.40.34", "MP3"),
    ("mp4a.40.5", "HE-AAC"),
    ("mp4a.69", "MP3"),
    ("mp4a.6b", "MP3"),
    ("mp4a.a5", "Dolby Digital"),
    ("mp4a.a6", "Dolby Digital Plus"),
    ("mp4a", "AAC"),
    ("aac", "AAC"),
    ("ec-3", "Dolby Digital Plus"),
    ("eac3", "Dolby Digital Plus"),
    ("ac-3", "Dolby Digital"),
    ("ac3", "Dolby Digital"),
    ("ac-4", "Dolby AC-4"),
    ("truehd", "Dolby TrueHD"),
    ("dts", "DTS"),
    ("dca", "DTS"),
    ("opus", "Opus"),
    ("vorbis", "Vorbis"),
    ("flac", "FLAC"),
    ("alac", "Apple Lossless"),
    ("lpcm", "PCM"),
    ("pcm", "PCM"),
];

/// The name of a codec, from a MIME type such as `video/mp4; codecs="avc1.64001f"`, from the
/// value of `codecs`, or from a short name. A code that nobody knows stays, in capitals.
pub fn codec(code: &str) -> String {
    let list = match code.split_once("codecs=") {
        Some((_, list)) => list.trim_matches(['"', '\'', ' ']),
        // A type alone has the name after the slash.
        None => code.split(';').next().unwrap_or(code),
    };
    let mut names: Vec<String> = Vec::new();
    for part in list.split(',') {
        let part = part
            .rsplit('/')
            .next()
            .unwrap_or(part)
            .trim()
            .to_ascii_lowercase();
        let known = CODECS.iter().find(|(start, _)| part.starts_with(start));
        let name = known.map_or_else(|| part.to_ascii_uppercase(), |(_, name)| (*name).into());
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::codec;

    #[test]
    fn codes_get_the_names_that_people_know() {
        assert_eq!(codec(r#"audio/mp4; codecs="mp4a.40.2""#), "AAC");
        assert_eq!(
            codec(r#"video/mp4; codecs="avc1.64001f, mp4a.40.5""#),
            "H.264, HE-AAC"
        );
        assert_eq!(codec("hvc1.2.4.L153"), "HEVC");
        assert_eq!(codec("audio/flac"), "FLAC");
        assert_eq!(codec("EAC3"), "Dolby Digital Plus");
        assert_eq!(codec("xyz9"), "XYZ9");
        assert_eq!(codec(""), "");
    }
}
