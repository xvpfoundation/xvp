//! Tracks whose subtitles are pictures: those of Blu-ray discs, of DVDs and of European
//! television.
//!
//! Their packets say what is on the screen from a moment on. How long that stays is often
//! only clear once the next packet is here. So [`Pictures`] keeps a list of cues up to date
//! in place of making them one by one, and the last cue can have an end that lies at
//! infinity.

use super::{
    Cue, dvb, pgs,
    picture::{MOST, Picture, shape},
    vobsub,
};
use crate::{file::Track, time::Time};
pub use pgs::Sup;
use std::sync::Arc;
pub use vobsub::describe as describe_dvd;

/// Two pictures with less than this between them, in seconds, follow each other at once.
/// Files round their times.
const GAP: f64 = 0.05;

/// What is on the screen from a moment on, in place of all that was there.
pub(super) struct Screen {
    pub start: Time,
    /// Until then, or until the next one.
    pub end: Option<Time>,
    pub pictures: Vec<Arc<Picture>>,
}

enum Format {
    Disc(pgs::Reader),
    Dvd(vobsub::Reader),
    Broadcast(dvb::Reader),
}

/// Reads the packets of such a track.
pub struct Pictures {
    format: Format,
}

/// Whether the subtitles of a codec are pictures that [`Pictures`] reads.
pub fn are_pictures(codec: &str) -> bool {
    matches!(codec, "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle")
}

/// Whether a packet can need those before it. Then a seek has to read some of them, also if
/// their subtitles are over by then.
pub fn build_up(codec: &str) -> bool {
    matches!(codec, "hdmv_pgs_subtitle" | "dvb_subtitle")
}

impl Pictures {
    /// Read a track of subtitles that belongs to these pictures. None if it is no such track.
    pub fn new(track: &Track, film: Option<&Track>) -> Option<Self> {
        let shape = shape(film);
        let format = match track.codec {
            "hdmv_pgs_subtitle" => Format::Disc(pgs::Reader::new(shape)),
            "dvd_subtitle" => {
                let size = (track.width, track.height);
                let size = Some(size).filter(|(width, height)| *width > 0 && *height > 0);
                Format::Dvd(vobsub::Reader::new(&track.config, size, film))
            }
            "dvb_subtitle" => Format::Broadcast(dvb::Reader::new(&track.config, shape)),
            _ => return None,
        };
        Some(Self { format })
    }

    /// Take the next packet and bring a list of cues up to date. A duration of zero means
    /// that the file states none. Tells whether the list is another one now.
    pub fn read(&mut self, data: &[u8], start: Time, duration: Time, cues: &mut Vec<Cue>) -> bool {
        let end = (duration > Time::ZERO).then(|| start + duration);
        let screens = match &mut self.format {
            Format::Disc(reader) => reader.read(data, start, end),
            Format::Dvd(reader) => reader.read(data, start, end),
            Format::Broadcast(reader) => reader.read(data, start, end),
        };
        let shown = screens.into_iter().map(|screen| show(cues, screen));
        shown.fold(false, |any, one| any | one)
    }

    /// Forget all packets, because the next one comes from another place.
    pub fn restart(&mut self) {
        match &mut self.format {
            Format::Disc(reader) => reader.restart(),
            Format::Dvd(_) => {}
            Format::Broadcast(reader) => reader.restart(),
        }
    }
}

/// Apply the same pixel budget to tracks and separate files.
pub(super) fn limit(pictures: &mut Vec<Arc<Picture>>) {
    let mut room = MOST;
    pictures.retain(|picture| {
        let size = picture.width as usize * picture.height as usize;
        let fits = size <= room;
        room -= if fits { size } else { 0 };
        fits
    });
}

/// Add a screen to a list of cues, which ends what was there before. What stays on the
/// screen stays the same cue.
fn show(cues: &mut Vec<Cue>, screen: Screen) -> bool {
    let start = screen.start.as_seconds();
    let end = screen.end.map_or(f64::INFINITY, Time::as_seconds);
    let mut pictures = screen.pictures;
    limit(&mut pictures);
    let is_empty = pictures.is_empty();
    let mut news = false;
    let ends = cues.iter().filter(|cue| cue.picture.is_some());
    let last = ends.map(|cue| cue.end).fold(f64::NEG_INFINITY, f64::max);
    cues.retain_mut(|cue| {
        let Some(old) = &cue.picture else {
            return true;
        };
        // A sign that fades has screens that are closer to each other than the gap. Only the
        // last one of them goes on until now.
        let is_over = cue.end <= start && cue.end < last;
        if is_over || cue.end + GAP < start {
            return true;
        }
        let before = (cue.start, cue.end);
        if let Some(at) = pictures.iter().position(|new| new == old) {
            pictures.remove(at);
            (cue.start, cue.end) = (cue.start.min(start), end);
        } else if !is_empty || cue.end > start {
            cue.end = start;
        }
        news |= before != (cue.start, cue.end);
        cue.start < cue.end
    });
    if start < end {
        news |= !pictures.is_empty();
        cues.extend(pictures.into_iter().map(|picture| cue(start, end, picture)));
    }
    news
}

pub(super) fn cue(start: f64, end: f64, picture: Arc<Picture>) -> Cue {
    Cue {
        start,
        end,
        text: String::new(),
        styles: Vec::new(),
        placement: None,
        appearance: None,
        picture: Some(picture),
    }
}

/// Read a Blu-ray subtitle file. Each segment has two 90 kHz times in front of it.
/// A partial last segment leaves the preceding display sets intact.
pub fn parse_sup(file: &[u8]) -> Option<Vec<Cue>> {
    let mut track = Sup::parse(file)?;
    let mut room = 64 * 1024 * 1024usize;
    let mut cues = Vec::new();
    while let Some(screen) = track.next_screen() {
        for picture in &screen.pictures {
            room = room.checked_sub(picture.size())?;
        }
        show(&mut cues, screen);
        if cues.len() > super::MAX_CUES {
            return None;
        }
    }
    (!cues.is_empty()).then_some(cues)
}

#[cfg(test)]
mod tests {
    use super::{super::pgs::studio, *};
    use crate::file::Kind;

    fn track(codec: &'static str) -> Track {
        Track {
            codec,
            ..Track::new(Kind::Text, 1000)
        }
    }

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    /// When each cue is there, in milliseconds, and how wide its picture is.
    fn times(cues: &[Cue]) -> Vec<(i64, i64, u32)> {
        let time = |seconds: f64| (seconds * 1000.).round() as i64;
        let width = |cue: &Cue| cue.picture.as_ref().unwrap().width;
        let all = cues.iter();
        all.map(|cue| (time(cue.start), time(cue.end), width(cue)))
            .collect()
    }

    /// The segments of a display set as they are in a file of their own.
    fn disc(mut set: &[u8], at: i64) -> Vec<u8> {
        let mut file = Vec::new();
        while !set.is_empty() {
            let size = usize::from(u16::from_be_bytes([set[1], set[2]])) + 3;
            file.extend(b"PG");
            file.extend(((at * 90) as u32).to_be_bytes());
            file.extend([0; 4]);
            file.extend(&set[..size]);
            set = &set[size..];
        }
        file
    }

    #[test]
    fn a_repeated_object_stays_within_the_screen_budget_in_a_disc_file() {
        let mut file = Vec::new();
        for segment in [
            studio::composition((1920, 1600), studio::EPOCH, &[(0, 0, 0), (0, 1, 1)]),
            studio::palette(&[(1, 235, 255)]),
            studio::object(0, 1536, &vec![1; 1536 * 1536], 0xf000),
            studio::END.to_vec(),
        ] {
            file.extend(b"PG");
            file.extend([0; 8]);
            file.extend(segment);
        }
        let mut track = Sup::parse(&file).unwrap();
        track.update(0.);
        assert_eq!(track.pictures().len(), 1);
    }

    #[test]
    fn separate_disc_subtitles_match_the_track_even_if_the_file_ends_early() {
        let mut reader = Pictures::new(&track("hdmv_pgs_subtitle"), None).unwrap();
        let mut track = Vec::new();
        let mut file = Vec::new();
        let mut cut = 0;
        for (at, data) in [
            (1_250, studio::shown(100, 40, (0, 0))),
            (2_000, studio::over()),
        ] {
            reader.read(&data, ms(at), Time::ZERO, &mut track);
            file.extend(disc(&data, at));
            if at == 1_250 {
                cut = file.len();
            }
        }
        assert_eq!(times(&track), [(1_250, 2_000, 98)]);
        let mut sidecar = Sup::parse(&file).unwrap();
        for at in [1.25, 1.99, 2., 35., 1., 1.25] {
            sidecar.update(at);
            if (1.25..2.).contains(&at) {
                assert_eq!(sidecar.pictures().first(), track[0].picture.as_ref());
                assert_eq!(sidecar.next_change(), 2.);
                assert_eq!(sidecar.cues_at(ms(1_250)), track);
                assert_eq!(sidecar.next_after(ms(1_250)), Some(ms(2_000)));
            } else {
                assert!(sidecar.pictures().is_empty());
            }
        }
        assert_eq!(parse_sup(&file), Some(track));
        for end in cut..cut + 14 {
            let mut partial = Sup::parse(&file[..end]).unwrap();
            assert_eq!(times(&partial.cues_at(ms(2_000))), [(1_250, i64::MAX, 98)]);
            assert_eq!(
                times(&parse_sup(&file[..end]).unwrap()),
                [(1_250, i64::MAX, 98)]
            );
        }
        assert_eq!(parse_sup(&file[..cut.min(15)]), None);
        // The rest makes no sense, but its size counts.
        file.resize(Sup::MAX_BYTES, 0);
        assert!(Sup::parse(&file).is_some());
        file.push(0);
        assert!(Sup::parse(&file).is_none());
    }

    #[test]
    fn separate_disc_subtitles_lie_where_the_track_does_on_a_film_without_black_bars() {
        let film = Track {
            width: 1920,
            height: 804,
            ..Track::new(Kind::Video, 1000)
        };
        let data = studio::shown(100, 40, (900, 850));
        let mut inside = Vec::new();
        let mut reader = Pictures::new(&track("hdmv_pgs_subtitle"), Some(&film)).unwrap();
        reader.read(&data, ms(1_000), Time::ZERO, &mut inside);
        let mut sidecar = Sup::parse(&disc(&data, 1_000)).unwrap();
        // The picture can come after the first screen.
        assert_ne!(sidecar.cues_at(ms(1_000)), inside);
        sidecar.fit((film.width, film.height));
        assert_eq!(sidecar.cues_at(ms(1_000)), inside);
        sidecar.fit((film.width, film.height));
        assert!(!sidecar.update(1.));
    }

    #[test]
    fn a_cue_ends_where_the_next_one_begins() {
        let mut pictures = Pictures::new(&track("hdmv_pgs_subtitle"), None).unwrap();
        let mut cues = Vec::new();
        let mut read = |width: usize, at: i64, lasts: i64, cues: &mut Vec<Cue>| {
            let data = match width {
                0 => studio::over(),
                width => studio::shown(width, 40, (0, 0)),
            };
            pictures.read(&data, ms(at), ms(lasts), cues)
        };
        assert!(read(100, 1_000, 0, &mut cues));
        assert_eq!(times(&cues), [(1_000, i64::MAX, 98)]);
        assert!(read(0, 3_000, 0, &mut cues));
        assert_eq!(times(&cues), [(1_000, 3_000, 98)]);
        assert!(!read(0, 4_000, 0, &mut cues));
        // The file states when this one ends, and rounds that.
        assert!(read(200, 5_000, 999, &mut cues));
        assert!(read(300, 6_000, 2_000, &mut cues));
        assert!(!read(0, 9_000, 0, &mut cues));
        let all = [(1_000, 3_000, 98), (5_000, 6_000, 198), (6_000, 8_000, 298)];
        assert_eq!(times(&cues), all);
        // The same picture once more, as streams repeat it.
        assert!(read(300, 8_010, 1_000, &mut cues));
        assert_eq!(times(&cues)[2], (6_000, 9_010, 298));
        // Two for the same moment: the second one counts.
        assert!(read(400, 20_000, 0, &mut cues));
        assert!(read(500, 20_000, 0, &mut cues));
        assert_eq!(times(&cues)[3..], [(20_000, i64::MAX, 498)]);
    }

    #[test]
    fn pictures_in_quick_succession_do_not_cover_each_other() {
        let mut pictures = Pictures::new(&track("hdmv_pgs_subtitle"), None).unwrap();
        let mut cues = Vec::new();
        // As a sign that moves or fades with every picture of the film, and comes back.
        for (width, at) in [(100, 1_000), (200, 1_042), (100, 1_083), (300, 1_125)] {
            let data = studio::shown(width, 40, (0, 0));
            assert!(pictures.read(&data, ms(at), ms(0), &mut cues));
        }
        assert!(pictures.read(&studio::over(), ms(1_167), ms(0), &mut cues));
        let all = [
            (1_000, 1_042, 98),
            (1_042, 1_083, 198),
            (1_083, 1_125, 98),
            (1_125, 1_167, 298),
        ];
        assert_eq!(times(&cues), all);
    }

    /// Packets of a kind that belong together.
    fn packets(codec: &str) -> Vec<Vec<u8>> {
        let dots: Vec<_> = (0..60 * 20).map(|at| (at / 7 % 4) as u8).collect();
        match codec {
            "hdmv_pgs_subtitle" => vec![
                studio::shown(60, 20, (100, 900)),
                studio::shown(90, 20, (100, 900)),
                studio::over(),
            ],
            "dvd_subtitle" => vec![
                vobsub::studio::packet(60, &dots, (100, 500), Some(90)),
                vobsub::studio::packet(30, &dots, (100, 500), None),
            ],
            _ => vec![
                [
                    dvb::studio::page(5, dvb::studio::NEW, &[(0, 100, 500), (1, 100, 400)]),
                    dvb::studio::region(0, (60, 20), 4, Some(0), &[(1, 0, 0)]),
                    dvb::studio::region(1, (60, 20), 8, Some(3), &[(1, 0, 0), (2, 8, 8)]),
                    dvb::studio::object(1, 60, &dots, 2),
                    dvb::studio::object(2, 30, &dots, 4),
                    dvb::studio::end(),
                ]
                .concat(),
                [
                    dvb::studio::page(5, dvb::studio::NORMAL, &[(0, 100, 500)]),
                    dvb::studio::object(1, 20, &dots, 8),
                ]
                .concat(),
            ],
        }
    }

    /// Damaged packets in any order show something or nothing, and never too much of it.
    #[test]
    fn a_damaged_track_does_no_harm() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut roll = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % below
        };
        for codec in ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"] {
            let samples = packets(codec);
            let mut seen = 0;
            for _ in 0..300 {
                let mut track = track(codec);
                let size = if roll(4) == 0 { roll(70) } else { 0 };
                track.config = (0..size).map(|_| roll(256) as u8).collect();
                let mut pictures = Pictures::new(&track, None).unwrap();
                let mut cues = Vec::new();
                for at in 0..20 {
                    let mut data = samples[roll(samples.len())].clone();
                    for _ in 0..roll(4) {
                        let place = roll(data.len());
                        data[place] = [0, 0xff, 1, 0x80, roll(256) as u8][roll(5)];
                    }
                    if roll(8) == 0 {
                        data.truncate(roll(data.len()));
                    }
                    if roll(20) == 0 {
                        pictures.restart();
                    }
                    pictures.read(&data, ms(at * 1_000), ms(roll(3_000) as i64), &mut cues);
                }
                for cue in &cues {
                    assert!(cue.start < cue.end, "{cue:?}");
                    let picture = cue.picture.as_ref().unwrap();
                    let size = picture.width as usize * picture.height as usize;
                    assert!((1..=MOST).contains(&size));
                    assert_eq!(picture.pixels().len(), 4 * size);
                    let place = picture.place;
                    for part in [place.left, place.top, place.width, place.height] {
                        assert!((0. ..=1.).contains(&part), "{place:?}");
                    }
                }
                seen += cues.len();
            }
            // Most of them can be read.
            assert!(seen > 1_000, "{codec} {seen}");
        }
    }

    #[test]
    fn other_codecs_are_no_pictures() {
        for codec in ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"] {
            assert!(are_pictures(codec) && Pictures::new(&track(codec), None).is_some());
        }
        for codec in ["subrip", "", "hdmv_text_subtitle", "dvb_teletext"] {
            assert!(!are_pictures(codec) && Pictures::new(&track(codec), None).is_none());
        }
    }
}
