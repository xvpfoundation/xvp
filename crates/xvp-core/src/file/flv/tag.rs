//! One tag: the head that all have, the head that its codec needs, and the data.
//!
//! The old form numbers its codecs. The enhanced one, which came with
//! [E-RTMP](https://github.com/veovera/enhanced-rtmp), has four letters for each. They
//! make a number too, and a codec that has both goes by the old one here.

use crate::file::Kind;

/// The head that every tag has.
pub const HEAD: usize = 11;
/// As much of a tag as it takes to know it. Extensions can make the second head longer.
pub const LOOK: usize = 96;
/// How long the size is that follows each tag.
pub const TAIL: u64 = 4;
/// Nanoseconds in a millisecond.
pub const MILLI: i64 = 1_000_000;

/// The nanoseconds of a time in milliseconds. Damaged clocks can go further than that.
pub fn nanos(time: i64) -> i64 {
    time.saturating_mul(MILLI)
}

/// Codecs of pictures.
pub const SORENSON: u32 = 2;
pub const SCREEN: u32 = 3;
pub const VP6: u32 = 4;
pub const VP6_ALPHA: u32 = 5;
pub const SCREEN_2: u32 = 6;
pub const AVC: u32 = 7;
pub const HEVC: u32 = 12;
pub const VP8: u32 = letters(*b"vp08");
pub const VP9: u32 = letters(*b"vp09");
pub const AV1: u32 = letters(*b"av01");
/// Codecs of sound.
pub const PCM: u32 = 0;
pub const ADPCM: u32 = 1;
pub const MP3: u32 = 2;
pub const PCM_LITTLE: u32 = 3;
pub const NELLYMOSER_16K: u32 = 4;
pub const NELLYMOSER_8K: u32 = 5;
pub const NELLYMOSER: u32 = 6;
pub const ALAW: u32 = 7;
pub const MULAW: u32 = 8;
pub const AAC: u32 = 10;
pub const SPEEX: u32 = 11;
pub const OPUS: u32 = letters(*b"Opus");
pub const FLAC: u32 = letters(*b"fLaC");
pub const AC3: u32 = letters(*b"ac-3");
pub const EAC3: u32 = letters(*b"ec-3");

const fn letters(name: [u8; 4]) -> u32 {
    u32::from_be_bytes(name)
}

/// What the data of a tag are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A decoder has to know this before it gets what follows.
    Config,
    /// A picture, or some sound.
    Media,
    /// The colors that the pictures were made for.
    Colors,
    /// Values of a script.
    Notes,
    /// Nothing to play: the end of a sequence, a word to the player, or no data.
    Nothing,
}

/// A tag, as far as its heads tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    /// Where it begins.
    pub at: u64,
    /// Sound, pictures, or [`Kind::Other`] for notes.
    pub kind: Kind,
    /// Only someone with a license can read it.
    pub locked: bool,
    /// Milliseconds on the clock of the writer, which has 32 bits.
    pub stamp: u32,
    /// The number of the stream. All tags of a file have the same, mostly zero.
    pub stream: [u8; 3],
    pub what: What,
    pub codec: u32,
    /// Which of several tracks of its kind it belongs to.
    pub track: u8,
    /// How sound of the old form is stored: its codec, rate, depth and channels.
    pub form: u8,
    /// How much of the last blocks of a picture of VP6 is too much.
    pub cut: u8,
    /// Whether decoding can start here.
    pub key: bool,
    /// How much later than its stamp it is shown, in nanoseconds.
    pub later: i64,
    /// Where the data begin, and their length in bytes.
    pub offset: u64,
    pub size: u32,
    /// Where the next tag begins.
    pub next: u64,
}

impl Tag {
    /// Read a tag from its first [`LOOK`] bytes, or from fewer at the end of the file.
    /// None if no tag begins with these.
    pub fn read(at: u64, bytes: &[u8]) -> Option<Self> {
        let (head, body) = bytes.split_first_chunk::<HEAD>()?;
        let &[first, a, b, c, d, e, f, g, x, y, z] = head;
        // What a server and its clients tell each other can be among the notes.
        let kind = match first & 0xdf {
            8 => Kind::Audio,
            9 => Kind::Video,
            15..=20 | 22 => Kind::Other,
            _ => return None,
        };
        let size = u32::from_be_bytes([0, a, b, c]);
        let start = at + HEAD as u64;
        let mut tag = Self {
            at,
            kind,
            locked: first & 0x20 != 0,
            stamp: u32::from_be_bytes([g, d, e, f]),
            stream: [x, y, z],
            what: What::Nothing,
            codec: 0,
            track: 0,
            form: 0,
            cut: 0,
            key: false,
            later: 0,
            offset: start,
            size,
            next: start + u64::from(size) + TAIL,
        };
        let body = body.get(..size as usize).unwrap_or(body);
        let mut rest = body;
        let what = match kind {
            _ if tag.locked => None,
            Kind::Audio => tag.sound(&mut rest),
            Kind::Video => tag.picture(&mut rest),
            _ => (first == 18).then_some(What::Notes),
        };
        // Its own head can state a size, which must not reach further than the tag.
        let head = (body.len() - rest.len()) as u32;
        tag.offset += u64::from(head);
        tag.size = tag.size.min(size - head);
        if let Some(what) = what.filter(|_| tag.size > 0) {
            tag.what = what;
        }
        Some(tag)
    }

    /// Whether it has something for a decoder.
    pub fn is_media(&self) -> bool {
        self.what == What::Media
    }

    // The second head of a tag with sound.
    fn sound(&mut self, rest: &mut &[u8]) -> Option<What> {
        self.form = *rest.split_off_first()?;
        self.key = true;
        self.codec = match self.form >> 4 {
            9 => return self.enhanced(rest),
            // The same at 8 kHz, for which the form has no number.
            14 => MP3,
            codec => codec.into(),
        };
        if self.codec != AAC {
            return Some(What::Media);
        }
        Some(match rest.split_off_first()? {
            0 => What::Config,
            1 => What::Media,
            _ => What::Nothing,
        })
    }

    // The second head of a tag with a picture.
    fn picture(&mut self, rest: &mut &[u8]) -> Option<What> {
        self.form = *rest.split_off_first()?;
        let kind = self.form >> 4 & 7;
        self.key = kind == 1;
        if self.form & 0x80 != 0 {
            return self.enhanced(rest);
        }
        if kind == 5 {
            return None;
        }
        self.codec = (self.form & 15).into();
        match self.codec {
            AVC | HEVC => {
                let what = rest.split_off_first()?;
                self.later = delay(rest)?;
                Some(match what {
                    0 => What::Config,
                    1 => What::Media,
                    _ => What::Nothing,
                })
            }
            VP6 | VP6_ALPHA => {
                self.cut = *rest.split_off_first()?;
                Some(What::Media)
            }
            _ => Some(What::Media),
        }
    }

    // The second head of the enhanced form, behind its first byte.
    fn enhanced(&mut self, rest: &mut &[u8]) -> Option<What> {
        const TRACKS: [u8; 2] = [6, 5];
        let sound = self.kind == Kind::Audio;
        let mut packet = self.form & 15;
        // Extensions come first, and each says how long it is.
        while packet == 7 {
            let mut size = usize::from(*rest.split_off_first()?) + 1;
            if size == 256 {
                size = usize::from(u16::from_be_bytes(take(rest)?)) + 1;
            }
            let more = rest.split_off(..size)?;
            let next = *rest.split_off_first()?;
            if let (0, Some(&[a, b, c])) = (next >> 4, more.first_chunk()) {
                self.later = u32::from_be_bytes([0, a, b, c]).min(999_999).into();
            }
            packet = next & 15;
        }
        if !sound && self.form >> 4 & 7 == 5 && packet != 4 {
            return None;
        }
        // Of several tracks in one tag, the first one counts.
        let many = if packet == TRACKS[usize::from(sound)] {
            let all = *rest.split_off_first()?;
            packet = all & 15;
            Some(all >> 4)
        } else {
            None
        };
        self.codec = match &take(rest)? {
            b"avc1" => AVC,
            b"hvc1" => HEVC,
            b"mp4a" => AAC,
            b".mp3" => MP3,
            name => letters(*name),
        };
        if let Some(many) = many {
            self.track = *rest.split_off_first()?;
            if many > 0 {
                let [a, b, c] = take(rest)?;
                self.size = u32::from_be_bytes([0, a, b, c]);
            }
        }
        Some(match (packet, sound) {
            (0, _) => What::Config,
            (1, false) if matches!(self.codec, AVC | HEVC) => {
                self.later += delay(rest)?;
                What::Media
            }
            // For pictures, the third is the first without a delay.
            (1, _) | (3, false) => What::Media,
            (4, false) => What::Colors,
            _ => What::Nothing,
        })
    }
}

// How much later than it is decoded a picture is shown, in nanoseconds.
fn delay(rest: &mut &[u8]) -> Option<i64> {
    let [a, b, c] = take(rest)?;
    let delay = i32::from_be_bytes([a, b, c, 0]) >> 8;
    Some(i64::from(delay) * MILLI)
}

fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (part, after) = rest.split_first_chunk()?;
    *rest = after;
    Some(*part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: u8, body: &[u8]) -> Tag {
        let size = (body.len() as u32).to_be_bytes();
        let head = [kind, size[1], size[2], size[3], 2, 3, 4, 1, 0, 0, 0];
        let tag = Tag::read(100, &[&head[..], body, &[0xee; 8]].concat()).unwrap();
        assert_eq!((tag.at, tag.stamp), (100, 0x0102_0304));
        assert_eq!(tag.next, 100 + 11 + body.len() as u64 + 4);
        tag
    }

    /// What it is, its codec, the length of its second head and that of its data.
    fn heads(tag: &Tag) -> (What, u32, u64, u32) {
        (tag.what, tag.codec, tag.offset - 111, tag.size)
    }

    #[test]
    fn old_sound_has_a_head_of_one_byte_and_aac_one_of_two() {
        let sound = |body: &[u8]| tag(8, body);
        assert_eq!(heads(&sound(&[0x2f, 1, 2])), (What::Media, MP3, 1, 2));
        assert_eq!(heads(&sound(&[0xef, 1, 2])), (What::Media, MP3, 1, 2));
        assert_eq!(
            heads(&sound(&[0x3e, 1, 2])),
            (What::Media, PCM_LITTLE, 1, 2)
        );
        assert_eq!(heads(&sound(&[0xaf, 0, 9, 9])), (What::Config, AAC, 2, 2));
        assert_eq!(heads(&sound(&[0xaf, 1, 9])), (What::Media, AAC, 2, 1));
        assert_eq!(sound(&[0xaf, 2, 9]).what, What::Nothing);
        assert!(sound(&[0x2f, 1]).key);
    }

    #[test]
    fn old_pictures_have_the_head_of_their_codec() {
        let picture = |body: &[u8]| tag(9, body);
        let config = picture(&[0x17, 0, 0, 0, 0, 1, 2, 3]);
        assert_eq!(heads(&config), (What::Config, AVC, 5, 3));
        let shown = picture(&[0x27, 1, 0, 0, 80, 1, 2]);
        assert_eq!(heads(&shown), (What::Media, AVC, 5, 2));
        assert_eq!((shown.key, shown.later), (false, 80 * MILLI));
        let early = picture(&[0x1c, 1, 0xff, 0xff, 0xfe, 1]);
        assert_eq!(heads(&early), (What::Media, HEVC, 5, 1));
        assert_eq!((early.key, early.later), (true, -2 * MILLI));
        assert_eq!(picture(&[0x17, 2, 0, 0, 0]).what, What::Nothing);
        let plain = picture(&[0x12, 1, 2]);
        assert_eq!(heads(&plain), (What::Media, SORENSON, 1, 2));
        let blocks = picture(&[0x24, 0x84, 7]);
        assert_eq!(heads(&blocks), (What::Media, VP6, 2, 1));
        assert_eq!(blocks.cut, 0x84);
        // One that a player may leave out is no start, and a command is no picture.
        assert!(!picture(&[0x32, 1, 2]).key);
        assert_eq!(picture(&[0x52, 0]).what, What::Nothing);
    }

    #[test]
    fn the_enhanced_form_names_its_codec_with_four_letters() {
        let config = tag(9, b"\x90av01\x81\0");
        assert_eq!(heads(&config), (What::Config, AV1, 5, 2));
        let picture = tag(9, b"\x91hvc1\0\0\x28picture");
        assert_eq!(heads(&picture), (What::Media, HEVC, 8, 7));
        assert_eq!((picture.key, picture.later), (true, 40 * MILLI));
        // The same without a delay, and a codec that has none.
        let picture = tag(9, b"\xa3hvc1picture");
        assert_eq!(heads(&picture), (What::Media, HEVC, 5, 7));
        assert_eq!((picture.key, picture.later), (false, 0));
        assert_eq!(heads(&tag(9, b"\x91vp09abc")), (What::Media, VP9, 5, 3));
        assert_eq!(heads(&tag(9, b"\xd4hvc1abc")), (What::Colors, HEVC, 5, 3));
        assert_eq!(tag(9, b"\xd1hvc1\0").what, What::Nothing);
        assert_eq!(tag(9, b"\x92avc1").what, What::Nothing);
        assert_eq!(heads(&tag(8, b"\x90Opusabc")), (What::Config, OPUS, 5, 3));
        assert_eq!(heads(&tag(8, b"\x91mp4aabc")), (What::Media, AAC, 5, 3));
        // The arrangement of the channels, which is number three for no sound.
        assert_eq!(tag(8, b"\x94Opusabc").what, What::Nothing);
        assert_eq!(tag(8, b"\x93Opusabc").what, What::Nothing);
    }

    #[test]
    fn extensions_come_before_the_letters() {
        // A part of a millisecond, and then something that nobody knows.
        let body = b"\x97\x02\x03\xd0\x90\x07\x01ab\x11fLaCabc";
        let sound = tag(8, body);
        assert_eq!(heads(&sound), (What::Media, FLAC, 14, 3));
        assert_eq!(sound.later, 250_000);
        let picture = tag(9, b"\x97\x02\x03\xd0\x90\x01avc1\0\0\x01x");
        assert_eq!(picture.later, 1_250_000);
        // One that is longer than what anyone looks at.
        let long = [&b"\x97\xff\0\xf0"[..], &[0; 0xf1], b"\x01av01abc"].concat();
        assert_eq!(tag(9, &long).what, What::Media);
        let head = [9, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        let cut = [&head[..], &long[..LOOK - HEAD]].concat();
        assert_eq!(Tag::read(0, &cut).unwrap().what, What::Nothing);
    }

    #[test]
    fn the_first_of_several_tracks_counts() {
        let one = tag(8, b"\x95\x01Opus\x03abc");
        assert_eq!(heads(&one), (What::Media, OPUS, 7, 3));
        assert_eq!(one.track, 3);
        let many = tag(9, b"\x96\x13vp09\0\0\0\x02ab\x01\0\0\x01c");
        assert_eq!(heads(&many), (What::Media, VP9, 10, 2));
        // A size that cannot be true.
        let many = tag(8, b"\x95\x21Opus\0\0\xff\0ab");
        assert_eq!(heads(&many), (What::Media, OPUS, 10, 2));
    }

    #[test]
    fn a_tag_without_data_holds_nothing() {
        for kind in [8, 9, 18] {
            assert_eq!(tag(kind, &[]).what, What::Nothing);
        }
        for body in [&[0x17][..], &[0x17, 1], &[0x17, 1, 0, 0, 0], &[0x14, 0]] {
            let tag = tag(9, body);
            assert_eq!(
                (tag.what, tag.next),
                (What::Nothing, 115 + body.len() as u64)
            );
        }
        // The size that follows is not part of it.
        let all = [9, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0x14, 0, 0, 0, 12, 8];
        assert_eq!(Tag::read(0, &all).unwrap().what, What::Nothing);
    }

    #[test]
    fn notes_and_licensed_tags_are_told_apart() {
        assert_eq!(tag(18, &[2, 0]).what, What::Notes);
        assert_eq!(tag(15, &[2, 0]).what, What::Nothing);
        let locked = tag(0x29, &[0x17, 1, 0, 0, 0, 5]);
        assert_eq!((locked.kind, locked.what), (Kind::Video, What::Nothing));
        assert!(locked.locked);
        for kind in [0, 7, 10, 21, 0x48, 0x89, 0xff] {
            assert_eq!(Tag::read(0, &[kind; 40]), None, "{kind}");
        }
        assert_eq!(Tag::read(0, &[9; 10]), None);
    }
}
