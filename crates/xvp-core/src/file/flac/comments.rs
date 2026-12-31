//! Tags in the way of Vorbis: a row of names with values. RFC 9639, section 8.6.

use crate::file::{Tags, chapters::Chapters};

/// The fields of each name, in the order of their worth.
const FIELDS: [(&str, &str); 13] = [
    ("title", "TITLE"),
    ("artist", "ARTIST"),
    ("album", "ALBUM"),
    ("album_artist", "ALBUMARTIST"),
    ("album_artist", "ALBUM ARTIST"),
    ("album_artist", "ALBUM_ARTIST"),
    ("composer", "COMPOSER"),
    ("genre", "GENRE"),
    ("date", "DATE"),
    ("date", "YEAR"),
    ("track", "TRACKNUMBER"),
    ("disc", "DISCNUMBER"),
    ("copyright", "COPYRIGHT"),
];

/// Take in the tags of a block. It can end early.
pub fn read(data: &[u8], tags: &mut Tags) {
    let comments: Vec<_> = Comments::new(data).collect();
    let value = |name: &str| {
        let own = |(known, _): &&(&[u8], &[u8])| known.eq_ignore_ascii_case(name.as_bytes());
        let found = comments.iter().find(own);
        found
            .map(|(_, value)| value.trim_ascii())
            .unwrap_or_default()
    };
    for (field, name) in FIELDS {
        let text = value(name);
        let total = match field {
            "track" => [value("TRACKTOTAL"), value("TOTALTRACKS")],
            "disc" => [value("DISCTOTAL"), value("TOTALDISCS")],
            _ => [&[][..]; 2],
        };
        let total = total.into_iter().find(|total| !total.is_empty());
        // Others write both numbers into one.
        match total.filter(|_| !text.is_empty() && !text.contains(&b'/')) {
            Some(total) => tags.push(Some(field), &[text, b"/", total].concat()),
            None => tags.push(Some(field), text),
        }
    }
}

/// Take in the chapters of a block.
pub fn chapters(data: &[u8], chapters: &mut Chapters) {
    for (name, value) in Comments::new(data) {
        let name = String::from_utf8_lossy(name).to_ascii_uppercase();
        chapters.comment(&name, value);
    }
}

/// The mask of a WAV file that says which speaker each channel is for: section 8.6.2. Only
/// files with another order than the usual one have it.
pub fn speakers(data: &[u8]) -> Option<u32> {
    const NAME: &[u8] = b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK";
    let (_, value) = Comments::new(data).find(|(name, _)| name.eq_ignore_ascii_case(NAME))?;
    let value = std::str::from_utf8(value).ok()?.trim();
    match value.strip_prefix("0x").or(value.strip_prefix("0X")) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => value.parse().ok(),
    }
}

/// The name and the value of each tag.
struct Comments<'a>(&'a [u8]);

impl<'a> Comments<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut all = Self(data);
        // The program that wrote them comes first, and then how many there are.
        let known = all.value().and_then(|_| all.0.split_at_checked(4));
        Self(known.map(|(_, rest)| rest).unwrap_or_default())
    }

    // A length, and as many bytes.
    fn value(&mut self) -> Option<&'a [u8]> {
        let (size, rest) = self.0.split_first_chunk()?;
        let size = usize::try_from(u32::from_le_bytes(*size)).ok()?;
        let (value, rest) = rest.split_at_checked(size)?;
        self.0 = rest;
        Some(value)
    }
}

impl<'a> Iterator for Comments<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let mut parts = self.value()?.splitn(2, |&byte| byte == b'=');
            if let Some(comment) = parts.next().zip(parts.next()) {
                return Some(comment);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A block of these tags.
    pub fn block(comments: &[&str]) -> Vec<u8> {
        let long = |text: &str| [&(text.len() as u32).to_le_bytes()[..], text.as_bytes()].concat();
        let mut all = long("a program");
        all.extend((comments.len() as u32).to_le_bytes());
        all.extend(comments.iter().flat_map(|comment| long(comment)));
        all
    }

    fn read(data: &[u8]) -> Vec<(&'static str, String)> {
        let mut tags = Tags::default();
        super::read(data, &mut tags);
        tags.text
    }

    fn check(comments: &[&str], expected: &[(&str, &str)]) {
        let text = read(&block(comments));
        let text: Vec<_> = text
            .iter()
            .map(|(field, text)| (*field, &text[..]))
            .collect();
        assert_eq!(text, expected, "{comments:?}");
    }

    #[test]
    fn a_name_can_have_small_and_large_letters() {
        check(
            &[
                "title=One = 1",
                "Artist=Björk",
                "ALBUM ARTIST= Two ",
                "YEAR=1999",
            ],
            &[
                ("title", "One = 1"),
                ("artist", "Björk"),
                ("album_artist", "Two"),
                ("date", "1999"),
            ],
        );
    }

    #[test]
    fn the_first_value_of_a_name_counts() {
        check(&["ARTIST=One", "ARTIST=Two"], &[("artist", "One")]);
        // Whatever its place is, the usual name goes before others.
        check(&["YEAR=1999", "DATE=1999-05-01"], &[("date", "1999-05-01")]);
        check(&["TITLE=", "no name", "=x", "LOCATION=here"], &[]);
    }

    #[test]
    fn a_track_can_say_how_many_there_are() {
        check(&["TRACKNUMBER=3"], &[("track", "3")]);
        check(&["TRACKNUMBER=3", "TOTALTRACKS=9"], &[("track", "3/9")]);
        check(&["TRACKTOTAL=9", "tracknumber=3/10"], &[("track", "3/10")]);
        check(&["DISCTOTAL=2"], &[]);
        check(&["DISCNUMBER=1", "DISCTOTAL=2"], &[("disc", "1/2")]);
    }

    #[test]
    fn a_file_can_say_which_speakers_its_channels_are_for() {
        let mask = |text: &str| speakers(&block(&["TITLE=One", text]));
        let name = "WAVEFORMATEXTENSIBLE_CHANNEL_MASK";
        assert_eq!(mask(&format!("{name}=0x0603")), Some(0x603));
        assert_eq!(mask(&format!("{}= 0X3 ", name.to_lowercase())), Some(3));
        assert_eq!(mask(&format!("{name}=63")), Some(63));
        for wrong in ["", "0x", "left", "0x1ffffffff"] {
            assert_eq!(mask(&format!("{name}={wrong}")), None, "{wrong}");
        }
        assert_eq!(mask("ARTIST=0x3"), None);
    }

    #[test]
    fn a_block_can_end_anywhere() {
        let data = block(&["TITLE=One", "ARTIST=Two"]);
        for end in 0..data.len() {
            let text = read(&data[..end]);
            assert!(text.len() < 2);
            assert!(text.iter().all(|(_, text)| text == "One"));
        }
        // Lengths beyond the end.
        let mut bad = data.clone();
        bad[..4].fill(0xff);
        assert!(read(&bad).is_empty());
    }
}
