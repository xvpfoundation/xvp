//! Text playlist handling shared by native and web hosts. URL resolution
//! belongs to the host so redirects use the same rules as media requests.

mod markup;

/// Classification of a URL path before the user overrides automatic detection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protocol {
    /// A finite, seekable source.
    File,
    /// An HLS manifest.
    Hls,
    /// A DASH presentation.
    Dash,
    /// Live MPEG transport stream.
    Broadcast,
    /// A list of playable sources.
    Playlist,
}

impl Protocol {
    /// Inspect only the path, excluding query parameters and fragments.
    pub fn from_path(path: &str) -> Self {
        // The engine plays Smooth Streaming as DASH.
        if let Some((_, name)) = path.rsplit_once(".is")
            && ["m/manifest", "ml/manifest"]
                .iter()
                .any(|end| name.eq_ignore_ascii_case(end))
        {
            return Self::Dash;
        }
        let Some((_, ext)) = path.rsplit_once('.') else {
            return Self::File;
        };
        if ext.eq_ignore_ascii_case("m3u8") {
            Self::Hls
        } else if ext.eq_ignore_ascii_case("mpd") {
            Self::Dash
        } else if ext.eq_ignore_ascii_case("ts") {
            Self::Broadcast
        } else if PLAYLISTS.iter().any(|name| ext.eq_ignore_ascii_case(name)) {
            Self::Playlist
        } else {
            Self::File
        }
    }
}

/// What the body of an answer is that does not say how long it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    /// It goes on for as long as somebody listens.
    Live,
    /// Sound that is a station or a file. Only the speed at which it comes tells.
    Unclear,
    /// It has an end.
    File,
}

impl Flow {
    /// Look at the path and at the headers of the answer.
    pub fn new<'a>(path: &str, headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut found = if Protocol::from_path(path) == Protocol::Broadcast {
            Self::Live
        } else {
            Self::File
        };
        let mut framed = false;
        for (name, value) in headers {
            let name = name.to_ascii_lowercase();
            let value = value.to_ascii_lowercase();
            match name.as_str() {
                // Also a station can have a file, and that one has a length.
                "content-length" => return Self::File,
                // Whoever sends in chunks says where the end is.
                "transfer-encoding" => framed |= value.contains("chunked"),
                "server" if value.contains("icecast") || value.contains("shoutcast") => {
                    found = Self::Live;
                }
                "content-type" => {
                    let kind = value.split(';').next().unwrap_or_default().trim();
                    if kind == "video/mp2t" {
                        found = Self::Live;
                    } else if found == Self::File
                        && (kind.starts_with("audio/") || kind == "application/ogg")
                    {
                        found = Self::Unclear;
                    }
                }
                name if name.starts_with("icy-") || name.starts_with("ice-") => found = Self::Live,
                _ => (),
            }
        }
        if found == Self::Unclear && framed {
            Self::File
        } else {
            found
        }
    }
}

/// Extensions of the list formats that [`Playlist::parse`] reads.
const PLAYLISTS: [&str; 13] = [
    "m3u", "pls", "asx", "wax", "wvx", "wmx", "xspf", "wpl", "zpl", "b4s", "qtl", "ram", "rss",
];

/// A reference to resolve against the final playlist URL.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Relative or absolute URL, never implicitly trusted.
    pub reference: String,
    /// Human-readable title from EXTINF or a matching PLS title, if present.
    pub title: String,
}

/// A channel list or an HLS manifest that must stay intact.
#[derive(Debug, PartialEq, Eq)]
pub enum Playlist {
    /// Pass the manifest URL directly to the streaming adapter.
    Hls,
    /// Resolve and filter the entries before presenting them to a user.
    Channels(Vec<Entry>),
}

/// A malformed or excessive playlist.
#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    /// Invalid channel list syntax.
    Syntax,
    /// The input exceeds the byte limit.
    Size,
    /// Too many source references.
    Entries,
}

/// Reject a response beyond this size even if it lacks a Content-Length.
/// A provider's list of live channels with logos and groups is a few
/// megabytes. A whole catalogue of films and series can be far larger and is
/// refused, so that one address cannot hold a phone's memory.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Most entries kept from one channel list.
pub const MAX_ENTRIES: usize = 50_000;
const TITLE_CHARS: usize = 256;

fn starts_with(line: &str, tag: &str) -> bool {
    line.get(..tag.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(tag))
}

// Commas inside quoted attributes are part of the attribute. Commas in
// the display name after the first separator are preserved.
fn title(attributes: &str) -> &str {
    let mut quoted = false;
    for (offset, byte) in attributes.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => return attributes[offset + 1..].trim(),
            _ => {}
        }
    }
    ""
}

// PLS fields can arrive in any order. Bound the index before growing the
// table and borrow values until we know which rows contain a file.
fn parse_pls<'a>(lines: impl Iterator<Item = &'a str>) -> Result<Playlist, Invalid> {
    #[derive(Default)]
    struct Row<'a> {
        file: Option<&'a str>,
        title: Option<&'a str>,
    }

    let mut rows = Vec::new();
    for line in lines {
        let (key, value) = line.split_once('=').ok_or(Invalid::Syntax)?;
        let key = key.trim();
        let is_file = starts_with(key, "File");
        let suffix = if is_file {
            &key[4..]
        } else if starts_with(key, "Title") {
            &key[5..]
        } else {
            // Length and NumberOfEntries are advisory. Never allocate from them.
            continue;
        };
        let index = suffix.parse::<usize>().map_err(|_| Invalid::Syntax)?;
        if index == 0 {
            return Err(Invalid::Syntax);
        }
        if index > MAX_ENTRIES {
            return Err(Invalid::Entries);
        }
        if rows.len() < index {
            rows.resize_with(index, Row::default);
        }
        let row = &mut rows[index - 1];
        let field = if is_file {
            &mut row.file
        } else {
            &mut row.title
        };
        if field.replace(value.trim()).is_some() {
            return Err(Invalid::Syntax);
        }
    }
    let entries = rows.into_iter().filter_map(|row| {
        let reference = row.file.filter(|file| !file.is_empty())?;
        Some(Entry {
            reference: reference.to_owned(),
            title: row
                .title
                .unwrap_or_default()
                .chars()
                .take(TITLE_CHARS)
                .collect(),
        })
    });
    Ok(Playlist::Channels(entries.collect()))
}

/// Windows Media servers answer with numbered references to one stream.
fn parse_references<'a>(lines: impl Iterator<Item = &'a str>) -> Result<Playlist, Invalid> {
    let mut entries = Vec::new();
    for line in lines {
        let (key, value) = line.split_once('=').ok_or(Invalid::Syntax)?;
        if !starts_with(key, "Ref") {
            continue;
        }
        if entries.len() == MAX_ENTRIES {
            return Err(Invalid::Entries);
        }
        entries.push(Entry {
            reference: value.trim().to_owned(),
            title: String::new(),
        });
    }
    Ok(Playlist::Channels(entries))
}

impl Playlist {
    /// Parse in linear time with bounded entry and title storage. Detect HLS
    /// before collecting entries so a long segment list is never mistaken
    /// for a channel list.
    pub fn parse(text: &str) -> Result<Self, Invalid> {
        if text.len() > MAX_BYTES {
            return Err(Invalid::Size);
        }
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if text.contains('\0') {
            return Err(Invalid::Syntax);
        }
        if text.starts_with('<') {
            return markup::parse(text);
        }
        let lines = text
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if lines.clone().any(|line| starts_with(line, "#EXT-X-")) {
            return Ok(Self::Hls);
        }
        let mut fields = lines.clone().filter(|line| !line.starts_with([';', '#']));
        let section = fields.next().unwrap_or_default();
        if section.eq_ignore_ascii_case("[playlist]") {
            return parse_pls(fields);
        }
        if section.eq_ignore_ascii_case("[Reference]") {
            return parse_references(fields);
        }
        let mut entries = Vec::new();
        let mut pending = "";
        for line in lines {
            if starts_with(line, "#EXTINF:") {
                pending = title(&line[8..]);
            } else if !line.starts_with('#') {
                if entries.len() == MAX_ENTRIES {
                    return Err(Invalid::Entries);
                }
                entries.push(Entry {
                    reference: line.to_owned(),
                    title: pending.chars().take(TITLE_CHARS).collect(),
                });
                pending = "";
            }
        }
        Ok(Self::Channels(entries))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_attributes_and_unicode_titles_are_kept_separate() {
        let input = "\u{feff}#EXTM3U\r#extinf:-1 tvg-name=\"News, Live\", 東京, 第1\r\n# note\rfirst.ts\rsecond.ts";
        let Playlist::Channels(items) = Playlist::parse(input).unwrap() else {
            panic!()
        };
        assert_eq!(items[0].title, "東京, 第1");
        assert_eq!(items[1].title, "");
        assert_eq!(items[1].reference, "second.ts");
    }

    #[test]
    fn a_provider_list_of_thousands_of_channels_is_read() {
        let mut input = String::from("#EXTM3U url-tvg=\"https://example.test/guide.xml\"\n");
        for index in 0..20_000 {
            input += &format!(
                "#EXTINF:-1 tvg-id=\"c{index}\" tvg-logo=\"https://example.test/logos/{index}.png\" group-title=\"News, World\",Channel {index}\nhttps://example.test/live/user/pass/{index}.ts\n"
            );
        }
        assert!(input.len() > 3 * 1024 * 1024);
        let Playlist::Channels(items) = Playlist::parse(&input).unwrap() else {
            panic!()
        };
        assert_eq!(items.len(), 20_000);
        assert_eq!(items[19_999].title, "Channel 19999");
        assert_eq!(
            items[19_999].reference,
            "https://example.test/live/user/pass/19999.ts"
        );
    }

    #[test]
    fn manifest_detection_precedes_entry_limits() {
        let text = "a.ts\n".repeat(MAX_ENTRIES + 1);
        assert_eq!(Playlist::parse(&text), Err(Invalid::Entries));
        assert_eq!(
            Playlist::parse(&(text + "#EXT-X-ENDLIST")),
            Ok(Playlist::Hls)
        );
        assert_eq!(
            Playlist::parse("<html>\n#EXT-X-ENDLIST"),
            Err(Invalid::Syntax)
        );
        assert_eq!(Playlist::parse("a\0.ts"), Err(Invalid::Syntax));
        assert_eq!(
            Playlist::parse(&"a".repeat(MAX_BYTES + 1)),
            Err(Invalid::Size)
        );
    }

    #[test]
    fn title_limits_do_not_split_utf8_code_points() {
        let input = format!("#EXTINF:-1,{}\ntest.ts", "🎵".repeat(257));
        let Playlist::Channels(items) = Playlist::parse(&input).unwrap() else {
            panic!()
        };
        assert_eq!(items[0].title.chars().count(), TITLE_CHARS);
    }

    #[test]
    fn pls_pairs_fields_by_index_without_trusting_counts_or_splitting_urls() {
        let text = "\u{feff}; note\r\n[PlayList]\r\nNumberOfEntries=999999999\n\
                    Title3 = 東京\nFILE3=radio?key=a=b\nLength3=-1\nFile1=one.ts\n\
                    Title2=orphan\n; comment\nVersion=2";
        let Playlist::Channels(items) = Playlist::parse(text).unwrap() else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].reference, "one.ts");
        assert_eq!(items[0].title, "");
        assert_eq!(items[1].reference, "radio?key=a=b");
        assert_eq!(items[1].title, "東京");
    }

    #[test]
    fn pls_rejects_ambiguous_or_excessive_indices() {
        for field in ["File0=x", "File-1=x", "File1=x\nfile1=y", "File1"] {
            assert_eq!(
                Playlist::parse(&format!("[playlist]\n{field}")),
                Err(Invalid::Syntax)
            );
        }
        assert_eq!(
            Playlist::parse(&format!("[playlist]\nTitle{}=x", MAX_ENTRIES + 1)),
            Err(Invalid::Entries)
        );
        assert_eq!(
            Playlist::parse("[playlist]\nFile1=x\n#EXT-X-ENDLIST"),
            Ok(Playlist::Hls)
        );
    }

    #[test]
    fn a_station_is_known_by_what_only_a_station_says() {
        let sound = ("Content-Type", "audio/mpeg; charset=x");
        let flow = |path, headers: &[(&'static str, &'static str)]| {
            Flow::new(path, headers.iter().copied())
        };
        for sign in [
            ("icy-name", "Night Radio"),
            ("Ice-Audio-Info", "bitrate=128"),
            ("Server", "Icecast 2.4.4"),
            ("server", "SHOUTcast/Linux"),
        ] {
            assert_eq!(flow("/stream", &[sign, sound]), Flow::Live);
            assert_eq!(flow("/stream", &[sound, sign]), Flow::Live);
            let length = ("Content-Length", "9000");
            assert_eq!(flow("/intro.mp3", &[sign, sound, length]), Flow::File);
        }
        assert_eq!(flow("/a/1.ts", &[]), Flow::Live);
        assert_eq!(flow("/a/1", &[("content-type", "Video/MP2T")]), Flow::Live);
        assert_eq!(flow("/stream", &[sound]), Flow::Unclear);
        // A podcast that a script makes has an end, and the server says where.
        let chunks = ("Transfer-Encoding", "chunked");
        assert_eq!(flow("/podcast", &[sound, chunks]), Flow::File);
        assert_eq!(flow("/podcast", &[chunks, sound]), Flow::File);
        assert_eq!(flow("/film", &[("content-type", "video/mp4")]), Flow::File);
    }

    #[test]
    fn classify_paths_without_partial_suffix_matches() {
        assert_eq!(Protocol::from_path("/radio.PLS"), Protocol::Playlist);
        assert_eq!(Protocol::from_path("/list.xspf"), Protocol::Playlist);
        assert_eq!(Protocol::from_path("/list.wMX"), Protocol::Playlist);
        assert_eq!(Protocol::from_path("/foo.M3u8"), Protocol::Hls);
        assert_eq!(Protocol::from_path("/foo.M3u"), Protocol::Playlist);
        assert_eq!(Protocol::from_path("/foo.ts.mp4"), Protocol::File);
        assert_eq!(Protocol::from_path("/live.TS"), Protocol::Broadcast);
        assert_eq!(Protocol::from_path("/dash.mpd"), Protocol::Dash);
        assert_eq!(Protocol::from_path("/a.b/c.ism/Manifest"), Protocol::Dash);
        assert_eq!(Protocol::from_path("/c.isml/manifest"), Protocol::Dash);
        assert_eq!(Protocol::from_path("/c.ism/Manifest/x"), Protocol::File);
    }
}
