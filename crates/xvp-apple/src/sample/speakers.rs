//! Which speaker each channel of plain sound is for.
//!
//! The system wants the words of an `AudioChannelLayout`: a tag, a map of bits, a count and
//! as many descriptions of a channel.

use super::system::places;
use xvp_core::file::Track;

/// The words of one description. The first one names the speaker.
const EACH: usize = 5;

/// The layout that the file states, or else the usual one for so many channels. It only has
/// zeros if there is none. A single channel is for both ears, also if it is the left or the
/// right one of several tracks, since only one track plays at a time.
pub fn layout(track: &Track, channels: u32) -> Vec<u32> {
    let record = |wanted: &[u8; 4]| {
        let mut all = track.records.iter();
        all.find(|(name, _)| name == wanted)
            .map(|(_, body)| &**body)
    };
    let stated = match (record(b"chan"), record(b"chnl")) {
        (Some(chan), _) => quicktime(chan),
        (_, Some(chnl)) => positions(chnl, channels as usize).and_then(|names| list(&names)),
        _ => None,
    };
    stated
        .filter(|layout| channels > 1 && places(layout) == Some(channels))
        .unwrap_or_else(|| vec![usual(channels), 0, 0])
}

/// A layout in the order that WAV and most files use, as a tag. Zero if there is none.
fn usual(channels: u32) -> u32 {
    let tag = match channels {
        1 => 100, // Mono.
        2 => 101, // Stereo.
        3 => 113, // Left, right, center.
        4 => 185, // And two in the back, without a center.
        5 => 117, // Left, right, center and two at the sides.
        6 => 121, // The same with bass before the sides.
        7 => 188, // The same with one in the back.
        8 => 189, // The same with two in the back, before the sides.
        _ => return 0,
    };
    tag << 16 | channels
}

/// The box `chan` of QuickTime, which has the same words. None if it only counts channels.
fn quicktime(chan: &[u8]) -> Option<Vec<u32>> {
    /// Channels that have a number instead of a speaker.
    const DISCRETE: u32 = 147;
    /// Tags from here on are for the system itself, or say that nothing is known.
    const RESERVED: u32 = 0xf000;
    let words = chan.get(4..)?.as_chunks().0;
    let mut words = words.iter().map(|word| u32::from_be_bytes(*word));
    let (tag, map, count) = (words.next()?, words.next()?, words.next()?);
    match tag >> 16 {
        0 => {
            let names: Vec<_> = words.step_by(EACH).take(count as usize).collect();
            (names.len() == count as usize).then(|| list(&names))?
        }
        DISCRETE | RESERVED.. => None,
        _ => Some(vec![tag, map, 0]),
    }
}

/// A layout that names the speakers one by one.
fn list(names: &[u32]) -> Option<Vec<u32>> {
    /// From here on they stand for something else, for example a recording in a sphere.
    const LAST: u32 = 200;
    let known = |at: usize| (1..LAST).contains(&names[at]) && !names[..at].contains(&names[at]);
    if !(0..names.len()).all(known) {
        return None;
    }
    let mut layout = vec![0, 0, names.len() as u32];
    for &name in names {
        layout.extend([name, 0, 0, 0, 0]);
    }
    Some(layout)
}

/// The names of the speakers in the box `chnl` of MP4: clause 12.2.4 of ISO/IEC 14496-12
/// with the numbers of ISO/IEC 23091-3.
fn positions(chnl: &[u8], channels: usize) -> Option<Vec<u32>> {
    /// How the system numbers the positions: left, right, center and bass, the sides, the
    /// ones beside the center, the rear, its center, two between, the sides again, the
    /// wide ones, those above the first three, above the rear and its center, above the
    /// sides and above the listener, and a second one for the bass.
    const NAMES: [u32; 27] = [
        1, 2, 3, 4, 5, 6, 7, 8, 33, 34, 9, 10, 11, 5, 6, 35, 36, 13, 15, 14, 16, 18, 17, 49, 51,
        12, 37,
    ];
    let (&version, body) = chnl.split_first()?;
    let (shape, body) = body.get(3..)?.split_first()?;
    let (is_sorted, body) = match version {
        0 => (shape & 1 == 1, body),
        // It has the number of channels as well.
        1 => (shape >> 4 & 1 == 1, body.get(1..)?),
        _ => return None,
    };
    let (&known, body) = body.split_first().filter(|_| is_sorted)?;
    let places: &[u8] = match (known, version) {
        (0, 0) => body.get(..channels)?,
        (0, _) => body.get(1..)?.get(..channels)?,
        // Some channels of a known layout can be missing.
        (_, 0) if body.get(..8)? != [0; 8] => return None,
        (_, 1) if body.first()? & 1 != 0 => return None,
        (1, _) => &[2],
        (2, _) => &[0, 1],
        (3, _) => &[2, 0, 1],
        (4, _) => &[2, 0, 1, 10],
        (5, _) => &[2, 0, 1, 4, 5],
        (6, _) => &[2, 0, 1, 4, 5, 3],
        (7, _) => &[2, 6, 7, 0, 1, 4, 5, 3],
        (9, _) => &[0, 1, 10],
        (10, _) => &[0, 1, 4, 5],
        (11, _) => &[2, 0, 1, 4, 5, 10, 3],
        (12, _) => &[2, 0, 1, 4, 5, 8, 9, 3],
        (14, _) => &[2, 0, 1, 4, 5, 3, 17, 18],
        _ => return None,
    };
    let names = places.iter().map(|&at| NAMES.get(usize::from(at)).copied());
    names.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box `chan`.
    fn chan(words: &[u32]) -> Vec<u8> {
        let words = words.iter().flat_map(|word| word.to_be_bytes());
        [0; 4].into_iter().chain(words).collect()
    }

    fn named(names: &[u32]) -> Vec<u32> {
        list(names).unwrap()
    }

    #[test]
    fn quicktime_has_a_tag_or_a_map_or_a_list() {
        let film = 124 << 16 | 6;
        assert_eq!(quicktime(&chan(&[film, 0, 0])), Some(vec![film, 0, 0]));
        let map = 1 << 16;
        assert_eq!(quicktime(&chan(&[map, 0x3f, 0])), Some(vec![map, 0x3f, 0]));
        let two = [0, 0, 2, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        assert_eq!(quicktime(&chan(&two)), Some(named(&[2, 1])));
        for layout in [
            vec![film, 0, 0],
            vec![map, 0x3f, 0],
            named(&[1, 2, 3, 4, 5, 6]),
        ] {
            assert_eq!(places(&layout), Some(6), "{layout:?}");
        }
    }

    #[test]
    fn a_layout_that_names_no_speakers_is_none() {
        for words in [
            // Only a number of channels, nothing known, and names for the system.
            &[147 << 16 | 2, 0, 0][..],
            &[0xffff_0002, 0, 0],
            &[0xf000_0002, 0, 0],
            // More channels than there are.
            &[0, 0, 2, 1, 0, 0, 0, 0],
            &[0, 0, u32::MAX, 1, 0, 0, 0, 0],
            // The same speaker twice, one without a name, and a number.
            &[0, 0, 2, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0],
            &[0, 0, 1, 0, 0, 0, 0, 0],
            &[0, 0, 1, u32::MAX, 0, 0, 0, 0],
            &[0, 0, 1, 1 << 16 | 1, 0, 0, 0, 0],
        ] {
            assert_eq!(quicktime(&chan(words)), None, "{words:?}");
        }
        let whole = chan(&[124 << 16 | 6, 0, 0]);
        for size in 0..whole.len() {
            assert_eq!(quicktime(&whole[..size]), None);
        }
    }

    #[test]
    fn mp4_names_the_positions_or_a_known_layout() {
        // Each speaker, in both versions of the box.
        let film = Some(vec![3, 1, 2, 5, 6, 4]);
        assert_eq!(positions(&[0, 0, 0, 0, 1, 0, 2, 0, 1, 4, 5, 3], 6), film);
        let newer = [1, 0, 0, 0, 0x10, 6, 0, 6, 2, 0, 1, 4, 5, 3];
        assert_eq!(positions(&newer, 6), film);
        // Four of them are above the listener.
        let high = [0, 0, 0, 0, 1, 0, 0, 1, 2, 3, 4, 5, 17, 18, 20, 21];
        assert_eq!(
            positions(&high, 10),
            Some(vec![1, 2, 3, 4, 5, 6, 13, 15, 16, 18])
        );
        // The numbers of a known one, with nothing left out.
        assert_eq!(
            positions(&[0, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 0], 6),
            film
        );
        assert_eq!(positions(&[1, 0, 0, 0, 0x10, 6, 6, 0], 6), film);
        for (known, count) in [
            (1, 1),
            (2, 2),
            (3, 3),
            (4, 4),
            (5, 5),
            (6, 6),
            (7, 8),
            (9, 3),
            (10, 4),
            (11, 7),
            (12, 8),
            (14, 8),
        ] {
            let names = positions(&[1, 0, 0, 0, 0x10, 8, known, 0], count).unwrap();
            assert_eq!(names.len(), count);
            assert_eq!(places(&named(&names)), Some(count as u32), "{known}");
        }
    }

    #[test]
    fn positions_that_nobody_knows_are_none() {
        for body in [
            // A later version, objects in place of channels, and an unknown layout.
            &[2, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 0][..],
            &[0, 0, 0, 0, 2, 6, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0, 0, 0, 0, 1, 99, 0, 0, 0, 0, 0, 0, 0, 0],
            // Channels that are left out.
            &[0, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 1],
            &[1, 0, 0, 0, 0x10, 6, 6, 1, 0, 0, 0, 0, 0, 0, 0, 1],
            // An angle in place of a speaker.
            &[0, 0, 0, 0, 1, 0, 126, 0, 30, 0, 1, 2],
        ] {
            assert_eq!(positions(body, 6), None, "{body:?}");
        }
        for whole in [
            &[0, 0, 0, 0, 1, 0, 2, 0, 1, 4, 5, 3][..],
            &[0, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 0],
            &[1, 0, 0, 0, 0x10, 6, 6, 0],
        ] {
            for size in 0..whole.len() {
                assert_eq!(positions(&whole[..size], 6), None);
            }
        }
        assert_eq!(positions(&[0, 0, 0, 0, 1, 0, 0], usize::MAX), None);
    }
}
