//! What the author wrote about a stream: names, chapters and pictures.
//!
//! All codecs share the list that Vorbis began with, a row of `NAME=value`. A picture is
//! the same block that FLAC has, written as text.

use crate::{
    base64,
    file::{Chapter, MAX_COVER, Tags},
};

/// The number of the picture that is meant as a cover. Others show the band, or a page of
/// the booklet.
const FRONT: u32 = 3;
/// A block has some text of its own besides the picture.
const MAX_WORDS: usize = 64 * 1024;

/// What the comments say.
#[derive(Default)]
pub struct Notes {
    pub tags: Tags,
    /// By the number that the file gives them. Nobody says when they end.
    pub chapters: Vec<(u16, Chapter)>,
    /// The cover, and whether it was meant to be one.
    cover: Option<(bool, Vec<u8>)>,
}

impl Notes {
    /// Read the comments of a stream, and get its language. A list that was cut off still
    /// has those before that.
    pub fn read(&mut self, list: &[u8]) -> String {
        let mut rest = list;
        let mut spoken = String::new();
        // The name of the encoder and the count, which the length of the list tells too.
        if text(&mut rest).is_none() || rest.split_off(..4).is_none() {
            return spoken;
        }
        while let Some(comment) = text(&mut rest) {
            let mut parts = comment.splitn(2, |&byte| byte == b'=');
            if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                let name = String::from_utf8_lossy(name).to_ascii_uppercase();
                if name != "LANGUAGE" {
                    self.comment(&name, value);
                } else if spoken.is_empty() {
                    spoken = language(value).unwrap_or_default();
                }
            }
        }
        spoken
    }

    fn comment(&mut self, name: &str, value: &[u8]) {
        let field = match name {
            "TITLE" => "title",
            "ARTIST" => "artist",
            "ALBUM" => "album",
            "ALBUMARTIST" | "ALBUM ARTIST" | "ALBUM_ARTIST" => "album_artist",
            "COMPOSER" => "composer",
            "GENRE" => "genre",
            "DATE" => "date",
            "COPYRIGHT" => "copyright",
            "TRACKNUMBER" | "TRACK" => "track",
            "DISCNUMBER" | "DISC" => "disc",
            "METADATA_BLOCK_PICTURE" => {
                if value.len() <= (MAX_COVER + MAX_WORDS) / 3 * 4
                    && let Some(block) = base64::decode(value)
                {
                    self.picture(&block);
                }
                return;
            }
            _ => {
                if let Some(rest) = name.strip_prefix("CHAPTER") {
                    self.chapter(rest, value);
                }
                return;
            }
        };
        self.tags.push(Some(field), value);
    }

    /// Take a picture out of its block, unless there is a better one.
    pub fn picture(&mut self, block: &[u8]) {
        let is_front = block.first_chunk().map(|kind| u32::from_be_bytes(*kind)) == Some(FRONT);
        if self
            .cover
            .as_ref()
            .is_none_or(|(front, _)| is_front && !front)
            && let Some(image) = image(block)
        {
            self.cover = Some((is_front, image.to_vec()));
        }
    }

    /// The cover as JPEG or PNG.
    pub fn cover(self) -> Option<Vec<u8>> {
        self.cover.map(|(_, image)| image)
    }

    // One comment has the start of a chapter and another one its name: `CHAPTER01` and
    // `CHAPTER01NAME`.
    fn chapter(&mut self, rest: &str, value: &[u8]) {
        let count = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Some((number, rest)) = rest.split_at_checked(count).filter(|_| count <= 3) else {
            return;
        };
        let (Ok(number), Ok(value)) = (number.parse(), std::str::from_utf8(value)) else {
            return;
        };
        let mut chapters = self.chapters.iter_mut();
        let known = chapters.find(|(known, _)| *known == number);
        match (rest, known, seconds(value)) {
            ("", None, Some(start)) => {
                let chapter = Chapter {
                    start,
                    end: start,
                    title: String::new(),
                };
                self.chapters.push((number, chapter));
            }
            ("NAME", Some((_, chapter)), _) => value.clone_into(&mut chapter.title),
            _ => {}
        }
    }
}

/// Text with its length in front.
fn text<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = u32::from_le_bytes(*rest.split_off(..4)?.first_chunk()?);
    rest.split_off(..usize::try_from(length).ok()?)
}

/// The same in a block of FLAC, where numbers begin with their highest byte.
fn part<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = u32::from_be_bytes(*rest.split_off(..4)?.first_chunk()?);
    rest.split_off(..usize::try_from(length).ok()?)
}

/// The image in a block with a picture.
fn image(mut block: &[u8]) -> Option<&[u8]> {
    // Its kind, its format, a description, and its width, height, depth and colors.
    block.split_off(..4)?;
    part(&mut block)?;
    part(&mut block)?;
    block.split_off(..16)?;
    let image = part(&mut block)?;
    let known = image.starts_with(b"\xff\xd8\xff") || image.starts_with(b"\x89PNG\r\n\x1a\n");
    (known && image.len() <= MAX_COVER).then_some(image)
}

/// A code such as `eng` or `pt-BR`. Some files spell out the name, which is no code.
fn language(value: &[u8]) -> Option<String> {
    let code = std::str::from_utf8(value).ok()?.trim();
    let mut parts = code.split('-');
    let first = parts.next()?;
    let letters = first.bytes().all(|byte| byte.is_ascii_alphabetic());
    let known = (2..=3).contains(&first.len()) && letters && code.len() <= 35;
    let rest = parts.all(|part| part.bytes().all(|byte| byte.is_ascii_alphanumeric()));
    (known && rest && !code.eq_ignore_ascii_case("und")).then(|| code.to_owned())
}

/// A time such as `01:02:03.456`.
fn seconds(value: &str) -> Option<f64> {
    let mut parts = value.trim().split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    let hours: u16 = hours.parse().ok()?;
    let minutes: u16 = minutes.parse().ok()?;
    let plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
    let seconds: f64 = Some(seconds)
        .filter(|s| s.bytes().all(plain))?
        .parse()
        .ok()?;
    let whole = f64::from(hours) * 3600. + f64::from(minutes) * 60. + seconds;
    parts.next().is_none().then_some(whole)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a picture";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n another one";

    /// A list of comments, as it follows the name of the codec.
    pub fn list(comments: &[(&str, &[u8])]) -> Vec<u8> {
        let mut list = b"\x03\0\0\0Me!".to_vec();
        list.extend((comments.len() as u32).to_le_bytes());
        for (name, value) in comments {
            let size = name.len() + 1 + value.len();
            list.extend((size as u32).to_le_bytes());
            list.extend([name.as_bytes(), b"=", value].concat());
        }
        list
    }

    /// A block with a picture.
    pub fn block(kind: u32, image: &[u8]) -> Vec<u8> {
        let mut block = kind.to_be_bytes().to_vec();
        for text in [&b"image/jpeg"[..], b"The \xc3\xa9nd"] {
            block.extend((text.len() as u32).to_be_bytes());
            block.extend(text);
        }
        block.extend([0; 16]);
        block.extend((image.len() as u32).to_be_bytes());
        block.extend(image);
        block
    }

    fn read(comments: &[(&str, &[u8])]) -> Notes {
        let mut notes = Notes::default();
        notes.read(&list(comments));
        notes
    }

    #[test]
    fn comments_tell_what_a_file_is_about() {
        let notes = read(&[
            ("Title", b"Night".as_slice()),
            ("ENCODER", b"none"),
            ("title", b"Day"),
            ("ARTIST", b""),
            ("ARTIST", b"Caf\xc3\xa9 = more"),
            ("ALBUM", b"Hours"),
            ("ALBUMARTIST", b"All"),
            ("TRACKNUMBER", b"3"),
            ("DISCNUMBER", b"1/2"),
            ("DATE", b"1999-01-02"),
            ("LOCATION", b"home"),
        ]);
        let expected = [
            ("title", "Night"),
            ("artist", "Caf\u{e9} = more"),
            ("album", "Hours"),
            ("album_artist", "All"),
            ("track", "3"),
            ("disc", "1/2"),
            ("date", "1999-01-02"),
        ];
        let expected = expected.map(|(name, value)| (name, value.to_owned()));
        assert_eq!(notes.tags.text, expected);
    }

    #[test]
    fn only_a_code_is_a_language() {
        for (value, code) in [
            ("eng", "eng"),
            ("pt-BR", "pt-BR"),
            (" de ", "de"),
            ("English", ""),
            ("und", ""),
            ("", ""),
            ("e", ""),
            ("en-<b>", ""),
            ("x\u{e9}", ""),
        ] {
            let list = list(&[("Language", value.as_bytes())]);
            assert_eq!(Notes::default().read(&list), code, "{value}");
        }
    }

    #[test]
    fn chapters_have_a_time_and_a_name() {
        let notes = read(&[
            ("CHAPTER001", b"00:00:00.000".as_slice()),
            ("CHAPTER001NAME", b"One"),
            ("CHAPTER002", b"01:02:03.5"),
            ("chapter002name", b"Two"),
            // None of these is one.
            ("CHAPTER002URL", b"https://a.test/"),
            ("CHAPTER003", b"00:-1:00"),
            ("CHAPTER004", b"1:2"),
            ("CHAPTER005", b"1:2:inf"),
            ("CHAPTER006NAME", b"Lost"),
            ("CHAPTER0007", b"00:00:01"),
            ("CHAPTERS", b"2"),
            ("CHAPTER08", b"0:1:2:3"),
        ]);
        let chapters = notes.chapters.iter();
        let chapters = chapters.map(|(number, one)| (*number, one.start, &*one.title));
        let chapters: Vec<_> = chapters.collect();
        assert_eq!(chapters, [(1, 0., "One"), (2, 3723.5, "Two")]);
    }

    #[test]
    fn the_cover_is_the_picture_that_was_meant_as_one() {
        let text = |kind, image| base64::encode(&block(kind, image)).into_bytes();
        let (back, front) = (text(4, PNG), text(3, JPEG));
        let other = text(3, b"GIF89a");
        let name = "METADATA_BLOCK_PICTURE";
        let cover = |all: &[&[u8]]| {
            let all: Vec<_> = all.iter().map(|text| (name, *text)).collect();
            read(&all).cover()
        };
        assert_eq!(cover(&[&back, &front]).as_deref(), Some(JPEG));
        assert_eq!(cover(&[&front, &back]).as_deref(), Some(JPEG));
        assert_eq!(cover(&[&other, &back]).as_deref(), Some(PNG));
        assert_eq!(cover(&[&other]), None);
        assert_eq!(cover(&[b"", b"&&&&", b"A"]), None);
        for size in 0..front.len() {
            let _ = cover(&[&front[..size]]);
        }
        let large = [JPEG, &vec![0; MAX_COVER]].concat();
        assert_eq!(cover(&[&text(3, &large)]), None);
    }

    #[test]
    fn a_list_that_was_cut_off_keeps_what_came_before() {
        let whole = list(&[("TITLE", b"Night"), ("ARTIST", b"Nobody")]);
        for size in 0..whole.len() {
            let mut notes = Notes::default();
            notes.read(&whole[..size]);
            let count = usize::from(size >= whole.len() - 17);
            assert_eq!(notes.tags.text.len(), count, "{size}");
        }
        // A length that promises too much.
        let mut huge = whole.clone();
        huge[11..15].fill(0xff);
        let mut notes = Notes::default();
        notes.read(&huge);
        assert!(notes.tags.text.is_empty());
    }
}
