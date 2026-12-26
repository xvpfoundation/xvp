//! Tags behind the sound. The oldest version of ID3 comes last, and APE stands in front of
//! that.

use super::tags::{OLD, is_old};
use crate::file::labels::{Labels, plain, until_zero};
use crate::file::window::{Need, Window};

/// How much of an APE tag to read. Pictures come behind the texts.
const MAX_ITEMS: usize = 16 * 1024;
/// More tags than any file has.
const MAX_TAGS: usize = 8;

/// The head of an APE tag, which also stands at its end.
#[derive(Clone, Copy, Debug)]
pub struct Ape {
    /// How long the items are, with the head at the end.
    size: u32,
    /// Whether there is one in front of them, and whether this is it.
    headed: bool,
    first: bool,
}

impl Ape {
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut data = data.first_chunk::<32>()?.strip_prefix(b"APETAGEX")?;
        let mut number = || {
            let bytes = data.split_off(..4)?;
            Some(u32::from_le_bytes(*bytes.first_chunk()?))
        };
        let (version, size, _count, flags) = (number()?, number()?, number()?, number()?);
        // The head at the end counts as well.
        (matches!(version, 1000 | 2000) && size >= 32).then_some(Self {
            size,
            headed: flags >> 31 == 1,
            first: flags >> 29 & 1 == 1,
        })
    }

    /// How long all of it is, seen from its head.
    pub fn whole(&self) -> u64 {
        let head = if self.first || self.headed { 32 } else { 0 };
        u64::from(self.size) + head
    }
}

/// Read the items of an APE tag, which begin at a place in the file and end at another one.
fn read(mut data: &[u8], mut place: u64, end: u64, labels: &mut Labels) {
    while let Some(([a, b, c, d, flags, ..], rest)) = data.split_first_chunk::<8>() {
        let size = u32::from_le_bytes([*a, *b, *c, *d]);
        let name = until_zero(rest);
        let Some(value) = rest.get(name.len() + 1..) else {
            return;
        };
        let from = place + 9 + name.len() as u64;
        place = from.saturating_add(size.into());
        if place > end {
            return;
        }
        // Not all of a long one is here.
        let here = value.get(..size as usize).unwrap_or(value);
        let field = match name.to_ascii_lowercase().as_slice() {
            b"title" => Some("title"),
            b"artist" => Some("artist"),
            b"album" => Some("album"),
            b"album artist" => Some("album_artist"),
            b"composer" => Some("composer"),
            b"genre" => Some("genre"),
            b"year" => Some("date"),
            b"track" => Some("track"),
            b"disc" => Some("disc"),
            b"copyright" => Some("copyright"),
            b"cover art (front)" => {
                // The name of the file that it was comes first.
                let name = until_zero(here).len() + 1;
                let picture = here.get(name..).unwrap_or_default();
                labels.show(picture, from + name as u64, place, true);
                None
            }
            _ => None,
        };
        let Some((value, rest)) = value.split_at_checked(size as usize) else {
            return;
        };
        // Anything but text has a number in these bits.
        if flags & 6 == 0 {
            labels.tags.push(field, until_zero(value));
        }
        data = rest;
    }
}

/// Read a tag of the oldest version of ID3. Its fields have fixed places.
fn read_old(tag: &[u8; OLD], labels: &mut Labels) {
    for (field, place) in [
        ("title", 3..33),
        ("artist", 33..63),
        ("album", 63..93),
        ("date", 93..97),
    ] {
        let text = plain(until_zero(tag.get(place).unwrap_or_default()));
        labels.tags.push(Some(field), text.trim_end().as_bytes());
    }
    // The last letters of the note became a number.
    if let Some(&[0, track]) = tag.get(125..127)
        && track > 0
    {
        let track = track.to_string();
        labels.tags.push(Some("track"), track.as_bytes());
    }
}

/// The way back from the end of a file across its tags.
#[derive(Clone, Copy, Debug)]
pub struct Tail {
    /// Where there is sound for certain, and where it ends as far as anybody knows.
    pub start: u64,
    pub end: u64,
    /// How many tags there were.
    count: usize,
    /// The oldest kind of tag. It cuts off long names, so the others go first.
    old: Option<[u8; OLD]>,
    /// The tag that ends here. It can be too long to look at both of its ends at once.
    ape: Option<Ape>,
}

impl Tail {
    pub fn new(start: u64, end: u64) -> Self {
        Self {
            start,
            end,
            count: 0,
            old: None,
            ape: None,
        }
    }

    /// Go on with the last tag. False if there is none.
    pub fn step(&mut self, window: &Window, labels: &mut Labels) -> Result<bool, Need> {
        if let Some(ape) = self.ape {
            let from = self.end - ape.whole();
            let head = if ape.headed { 32 } else { 0 };
            let items = (ape.size as usize).saturating_sub(32);
            let (_, data) = self.around(window, from, head + items.min(MAX_ITEMS))?;
            let place = from + head as u64;
            let data = data.get(head..).unwrap_or_default();
            read(data, place, place + items as u64, labels);
            (self.end, self.ape) = (from, None);
            return Ok(true);
        }
        let (last, _) = self.around(window, self.end, 0)?;
        let left = self.end.saturating_sub(self.start);
        let fits = |size: u64| self.count < MAX_TAGS && size <= left;
        let ape = last.last_chunk::<32>().and_then(|foot| Ape::read(foot));
        let ape = ape.filter(|ape| !ape.first && fits(ape.whole()));
        let old = last.last_chunk::<OLD>().filter(|tag| is_old(*tag));
        if ape.is_some() {
            self.ape = ape;
        } else if let Some(tag) = old.filter(|_| fits(OLD as u64)) {
            self.old.get_or_insert(*tag);
            self.end -= OLD as u64;
        } else {
            if let Some(tag) = self.old.take() {
                read_old(&tag, labels);
            }
            return Ok(false);
        }
        self.count += 1;
        Ok(true)
    }

    /// What ends at a place, and so many bytes behind it. If a tag begins there, another
    /// one can end there.
    fn around<'a>(
        &self,
        window: &'a Window,
        at: u64,
        count: usize,
    ) -> Result<(&'a [u8], &'a [u8]), Need> {
        let room = at.saturating_sub(self.start).min(OLD as u64) as usize;
        let data = window.view(at - room as u64, room + count)?;
        Ok(data.split_at_checked(room).unwrap_or((data, &[])))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::file::Part;
    use crate::file::id3::tests::jpeg;

    /// A tag of the oldest version of ID3, with the number of a track.
    pub fn old(title: &str, artist: &str, track: u8) -> Vec<u8> {
        let mut tag = b"TAG".to_vec();
        for (text, size) in [
            (title, 30),
            (artist, 30),
            ("Early  ", 30),
            ("1999", 4),
            ("", 28),
        ] {
            let end = tag.len() + size;
            tag.extend(text.chars().map(|letter| letter as u8));
            tag.resize(end, 0);
        }
        tag.extend([0, track, 17]);
        tag
    }

    /// An APE tag of items with a name, a kind and a value. It can begin with a head.
    pub fn ape(items: &[(&str, u8, &[u8])], headed: bool) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, kind, value) in items {
            body.extend((value.len() as u32).to_le_bytes());
            body.extend([kind << 1, 0, 0, 0]);
            body.extend([name.as_bytes(), b"\0", value].concat());
        }
        let head = |first: bool| {
            let flags = u32::from(headed) << 31 | u32::from(first) << 29;
            let numbers = [
                2000,
                body.len() as u32 + 32,
                items.len() as u32,
                flags,
                0,
                0,
            ];
            [&b"APETAGEX"[..], &numbers.map(u32::to_le_bytes).concat()].concat()
        };
        let front = if headed { head(true) } else { Vec::new() };
        [&front[..], &body, &head(false)].concat()
    }

    /// Where the sound ends, what the tags say, and how many reads that took after the one
    /// of the last bytes.
    fn strip(bytes: &[u8]) -> (usize, Labels, usize) {
        let size = bytes.len() as u64;
        let mut window = Window::new(size, 4096);
        let first = window.view(size.saturating_sub(4096), 4096).unwrap_err();
        window.fill(first, &bytes[first.offset as usize..]);
        let (mut tail, mut labels) = (Tail::new(100, size), Labels::default());
        for reads in 0..20 {
            let need = loop {
                match tail.step(&window, &mut labels) {
                    Ok(true) => {}
                    Ok(false) => return (tail.end as usize, labels, reads),
                    Err(need) => break need,
                }
            };
            window.fill(need, &bytes[need.offset as usize..][..need.count]);
        }
        panic!("the tags never end");
    }

    #[test]
    fn any_tags_can_follow_on_the_sound() {
        let sound = vec![1; 5000];
        let texts = ape(&[("Title", 0, b"Ode")], true);
        for tags in [
            vec![],
            vec![old("Ode", "Ada", 1)],
            vec![texts.clone()],
            vec![ape(&[("Title", 0, b"Ode")], false)],
            vec![texts.clone(), old("Ode", "Ada", 1)],
            // The name of this one has that of the oldest kind where that would begin.
            vec![ape(&[("Title", 0, &[b'a'; 53])], true)],
            // Somebody put a second one behind the first.
            vec![old("Ode", "Ada", 1), old("Ode", "Ada", 1)],
        ] {
            let bytes = [&sound[..], &tags.concat()].concat();
            let (end, _, reads) = strip(&bytes);
            assert_eq!(end, sound.len(), "{} bytes of tags", tags.concat().len());
            assert_eq!(reads, 0);
        }
        // More of them than anybody writes, and one that reaches into the sound.
        let bytes = [&sound[..], &old("Ode", "Ada", 1).repeat(9)].concat();
        assert_eq!(strip(&bytes).0, sound.len() + 128);
        // The end of this one hides that it has a head, which is not the end of another one.
        let mut hidden = texts.clone();
        let flags = hidden.len() - 9;
        hidden[flags] = 0;
        let bytes = [&sound[..], &hidden].concat();
        assert_eq!(strip(&bytes).0, sound.len() + 32);
        let mut long = texts;
        let size = long.len() - 20;
        long[size..size + 4].copy_from_slice(&6000_u32.to_le_bytes());
        let bytes = [&sound[..], &long].concat();
        assert_eq!(strip(&bytes).0, bytes.len());
    }

    #[test]
    fn long_names_win_over_the_ones_that_were_cut_off() {
        let name = "A name that does not fit into thirty letters";
        let items: [(&str, u8, &[u8]); 7] = [
            ("TITLE", 0, name.as_bytes()),
            ("Album Artist", 0, "Zoë".as_bytes()),
            ("Year", 0, b"2001-02-03"),
            ("Track", 0, b"3/9"),
            ("Disc", 0, b"1"),
            ("Genre", 0, b"Jazz\0Blues"),
            ("Comment", 0, b"nobody asks"),
        ];
        let oldest = old(&name[..30], "Ad\u{e8}le", 7);
        let bytes = [&[1; 500][..], &ape(&items, true), &oldest].concat();
        let (end, labels, _) = strip(&bytes);
        assert_eq!(end, 500);
        let expected = [
            ("title", name),
            ("album_artist", "Zoë"),
            ("date", "2001-02-03"),
            ("track", "3/9"),
            ("disc", "1"),
            ("genre", "Jazz"),
            ("artist", "Adèle"),
            ("album", "Early"),
        ];
        let found = labels
            .tags
            .text
            .iter()
            .map(|(field, text)| (*field, &**text));
        assert_eq!(found.collect::<Vec<_>>(), expected);
        // Alone, the oldest one tells everything it has.
        let (_, labels, _) = strip(&[&[1; 500][..], &oldest].concat());
        let found = labels
            .tags
            .text
            .iter()
            .map(|(field, text)| (*field, &**text));
        let expected = [
            ("title", name[..30].trim_end()),
            ("artist", "Adèle"),
            ("album", "Early"),
            ("date", "1999"),
            ("track", "7"),
        ];
        assert_eq!(found.collect::<Vec<_>>(), expected);
        // Of two, somebody wrote the last one later.
        let both = [old("Another", "Bob", 1), oldest].concat();
        let (_, labels, _) = strip(&[&[1; 500][..], &both].concat());
        assert_eq!(labels.tags.text[1].1, "Adèle");
    }

    #[test]
    fn an_ape_tag_can_have_the_cover() {
        let picture = [b"front.jpg\0", &jpeg(30_000)[..]].concat();
        let items: [(&str, u8, &[u8]); 3] = [
            ("Artist", 0, b"Ada"),
            ("Cover Art (Front)", 1, &picture),
            // Behind so much, nobody looks for it.
            ("Title", 0, b"Ode"),
        ];
        let bytes = [&[1; 500][..], &ape(&items, false)].concat();
        let (end, labels, reads) = strip(&bytes);
        assert_eq!((end, reads), (500, 1));
        assert_eq!(labels.tags.text, [("artist", "Ada".to_owned())]);
        let offset = bytes
            .windows(4)
            .position(|part| part == b"\xff\xd8\xff\xe0");
        let offset = offset.unwrap() as u64;
        let cover = Part {
            offset,
            size: 30_000,
        };
        assert_eq!(labels.cover(), Some(cover));
    }

    #[test]
    fn a_picture_that_claims_more_than_its_tag_has_is_none() {
        let named = [b"front.jpg\0", &jpeg(3000)[..]].concat();
        let show = |name: &str, picture: &[u8], more: u32| {
            let items: [(&str, u8, &[u8]); 2] = [(name, 1, picture), ("Title", 0, b"Ode")];
            let mut tag = ape(&items, true);
            let size = picture.len() as u32 + more;
            tag[32..36].copy_from_slice(&size.to_le_bytes());
            strip(&[&[1; 500][..], &tag].concat()).1.cover()
        };
        let name = "Cover Art (Front)";
        assert_eq!(show(name, &named, 0).unwrap().size, 3000);
        for more in [100, 100_000, u32::MAX - 4000] {
            assert_eq!(show(name, &named, more), None, "{more}");
        }
        // Without the end of its name, what follows would be another item.
        assert_eq!(show(name, b"front.jpg", 0), None);
    }
}
