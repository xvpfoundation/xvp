//! These run against the FFmpeg of the computer, version 9 with its headers. Without that,
//! there is nothing to test here.

use super::{
    decoder::Error,
    library::{Library, Missing},
    pictures::{Drawn, Pictures},
    reader::Scout,
    sound::Sounds,
};
use crate::track::tests::read;
use std::{
    env,
    ffi::CString,
    fs,
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};
use xvp_core::{
    file::{Kind, Track},
    time::Time,
};
use xvp_native::{
    playback::{Bytes, Contents, Reader, Sample},
    render::Depth,
};

/// Windows Media: nobody else here reads it, and nobody else decodes what is in it.
const OLD: &[u8] = include_bytes!("../../../../testdata/Old.wmv");
/// ProRes and DTS in Matroska, which our own reader finds.
const STUDIO: &[u8] = include_bytes!("../../../../testdata/Studio.mkv");
const CLIP: &[u8] = include_bytes!("../../../../testdata/Clip.mp4");
/// MPEG-2 as on a DVD. Such a file has no index.
const DISC: &[u8] = include_bytes!("../../../../testdata/Disc.mpg");
const AV1: &[u8] = include_bytes!("../../../../testdata/AV1.mp4");

/// The add-on, built for this computer.
pub(crate) fn library() -> Option<Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    *LIBRARY.get_or_init(|| {
        let library = build();
        if library.is_none() {
            eprintln!("Without FFmpeg 9 on this computer, this tests nothing");
        }
        library
    })
}

fn build() -> Option<Library> {
    // On a device it is the one that apps get, wherever LD_LIBRARY_PATH says.
    if cfg!(target_os = "android") {
        return super::library();
    }
    let words = |command: &mut Command| {
        let output = command.output().ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let words: Vec<_> = text.split_whitespace().map(str::to_owned).collect();
        output.status.success().then_some(words)
    };
    let flags = words(Command::new("pkg-config").args([
        "--cflags",
        "--libs",
        "libavformat >= 63",
        "libavcodec >= 63",
        "libswscale",
        "libavutil",
    ]))?;
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/ffmpeg/xvp_ffmpeg.c");
    Some(compile(Path::new(source), &flags).unwrap())
}

/// Make a library of a C file and load it.
fn compile(source: &Path, flags: &[String]) -> Result<Library, Missing> {
    let name = source.file_stem().unwrap().to_str().unwrap();
    let path = env::temp_dir().join(format!("lib{name}.{}.so", process::id()));
    let mut compiler = Command::new("cc");
    compiler
        .args(["-std=c11", "-O1", "-Wall", "-Wextra", "-Werror"])
        .args(["-shared", "-fPIC", "-fvisibility=hidden", "-o"])
        .arg(&path)
        .arg(source)
        .args(flags);
    assert!(
        compiler.status().unwrap().success(),
        "{name} does not compile"
    );
    let library = load(&path);
    // It stays in memory without its file.
    fs::remove_file(path).unwrap();
    library
}

fn load(path: &Path) -> Result<Library, Missing> {
    Library::load(&CString::new(path.to_str().unwrap()).unwrap())
}

/// A reader that has no file yet.
pub(crate) fn reader(library: Library) -> Box<dyn Reader> {
    Box::new(Scout::new(library))
}

fn open(library: Library, bytes: impl Bytes + 'static) -> io::Result<(Scout, Contents)> {
    let mut reader = Scout::new(library);
    let contents = reader.open(Box::new(bytes))?;
    let all: Vec<_> = (0..contents.tracks.len()).collect();
    reader.select(&all);
    Ok((reader, contents))
}

fn whole(clip: &[u8]) -> io::Cursor<Vec<u8>> {
    io::Cursor::new(clip.to_vec())
}

/// Everything until the end, without what is damaged.
fn rest(reader: &mut Scout) -> Vec<Sample> {
    let mut samples = Vec::new();
    loop {
        match reader.next() {
            Ok(Some(sample)) => samples.push(sample),
            Ok(None) => return samples,
            Err(error) => assert_eq!(error.kind(), ErrorKind::InvalidData),
        }
    }
}

/// What is the same each time. FFmpeg finds out late how long a picture lasts, and it does not
/// always go back to the sound before zero, which nobody hears.
fn known(samples: &[Sample]) -> Vec<(usize, Option<Time>, bool, &[u8])> {
    let samples = samples
        .iter()
        .filter(|sample| sample.present >= Some(Time::ZERO));
    let known = samples.map(|sample| {
        let bytes = &sample.bytes[..];
        (sample.track, sample.present, sample.key, bytes)
    });
    known.collect()
}

/// Decode packets, and give each its place as its time.
fn pictures<'a>(
    library: Library,
    track: &Track,
    packets: impl IntoIterator<Item = &'a [u8]>,
) -> Vec<Drawn> {
    let mut decoder = Pictures::open(library, track).unwrap();
    let mut all = Vec::new();
    for (at, packet) in packets.into_iter().enumerate() {
        decoder.decode(packet, at as i64, at == 0).unwrap();
        all.extend(std::iter::from_fn(|| decoder.next()));
    }
    decoder.finish();
    all.extend(std::iter::from_fn(|| decoder.next()));
    all
}

/// Decode packets, and tell how many seconds that are and how loud it gets.
fn sound<'a>(
    library: Library,
    track: &Track,
    packets: impl IntoIterator<Item = &'a [u8]>,
) -> (f64, f32) {
    let mut decoder = Sounds::open(library, track).unwrap();
    let mut parts = Vec::new();
    for (at, packet) in packets.into_iter().enumerate() {
        let part = decoder.decode(packet, at as i64).unwrap();
        assert!(part.iter().all(|part| part.time == at as i64));
        parts.extend(part);
    }
    parts.extend(decoder.finish());
    let (mut length, mut peak) = (0., 0_f32);
    for part in parts {
        let frames = part.bytes.len() / part.shape.frame();
        length += frames as f64 / f64::from(part.shape.rate.get());
        peak = match part.shape.depth {
            Depth::Float => {
                let samples = part.bytes.as_chunks::<4>().0.iter();
                samples.fold(peak, |peak, one| peak.max(f32::from_ne_bytes(*one).abs()))
            }
            _ => {
                let samples = part.bytes.as_chunks::<2>().0.iter();
                samples.fold(peak, |peak, one| {
                    peak.max(f32::from(i16::from_ne_bytes(*one)).abs() / 32768.)
                })
            }
        };
    }
    (length, peak)
}

/// Whether there is something to see, and not only one color.
fn is_painted(drawn: &Drawn) -> bool {
    drawn.picture.planes.iter().all(|plane| {
        let samples = plane.samples.iter();
        samples.clone().max().unwrap() - samples.min().unwrap() > 60
    })
}

fn bytes_of(samples: &[Sample], track: usize) -> impl Iterator<Item = &[u8]> {
    let samples = samples.iter().filter(move |sample| sample.track == track);
    samples.map(|sample| &sample.bytes[..])
}

#[test]
fn an_old_film_is_read_and_decoded() {
    let Some(library) = library() else { return };
    let (mut reader, contents) = open(library, whole(OLD)).unwrap();
    let tags = contents.tags.iter().map(|(name, text)| (*name, &text[..]));
    let tags: Vec<_> = tags.collect();
    assert_eq!(tags, [("title", "An old film"), ("artist", "Somebody")]);
    let end = contents.end.unwrap().as_seconds();
    assert!((3. ..3.2).contains(&end), "{end}");
    let [film, song] = &contents.tracks[..] else {
        panic!("{:?}", contents.tracks)
    };
    assert_eq!((film.codec, film.width, film.height), ("wmv2", 96, 64));
    let shape = (song.codec, song.sample_rate, song.channels);
    assert_eq!(shape, ("wmav2", 44_100, 1));

    let samples = rest(&mut reader);
    assert_eq!(samples[0].present, Some(Time::ZERO));
    for track in [0, 1] {
        let mut own = samples.iter().filter(|sample| sample.track == track);
        assert!(own.clone().is_sorted_by_key(|sample| sample.present));
        assert!(own.next().unwrap().key);
    }
    let shown = pictures(library, film, bytes_of(&samples, 0));
    let times: Vec<_> = shown.iter().map(|one| one.time).collect();
    assert_eq!(times, (0..45).collect::<Vec<_>>());
    assert!(shown.iter().all(is_painted));
    let size = (shown[0].picture.width, shown[0].picture.height);
    assert_eq!(size, (96, 64));
    let (length, peak) = sound(library, song, bytes_of(&samples, 1));
    assert!((2.95..3.2).contains(&length), "{length}");
    // The tone in the file is an eighth as loud as it could be.
    assert!((0.1..0.16).contains(&peak), "{peak}");
}

#[test]
fn only_the_tracks_that_somebody_wants_come() {
    let Some(library) = library() else { return };
    let (mut reader, _) = open(library, whole(OLD)).unwrap();
    let all = rest(&mut reader);
    for track in [0, 1] {
        reader.select(&[track]);
        reader.seek(Time::ZERO).unwrap();
        let some = rest(&mut reader);
        assert!(some.iter().all(|sample| sample.track == track));
        assert!(bytes_of(&some, track).eq(bytes_of(&all, track)));
    }
    reader.select(&[]);
    reader.seek(Time::ZERO).unwrap();
    assert_eq!(reader.next().unwrap(), None);
}

#[test]
fn a_seek_leads_to_the_last_picture_that_stands_alone() {
    let Some(library) = library() else { return };
    let (mut reader, _) = open(library, whole(OLD)).unwrap();
    let all = rest(&mut reader);
    let film: Vec<_> = all.iter().filter(|sample| sample.track == 0).collect();
    assert_eq!(film.iter().filter(|sample| sample.key).count(), 3);
    // Forward, back, and far behind the end.
    for moment in (0..34).chain((0..34).rev()).chain([600]) {
        let to = Time::from_millis(moment * 100);
        reader.seek(to).unwrap();
        let found = rest(&mut reader);
        // The first one is a bit later than the sound.
        let best = film
            .iter()
            .rposition(|one| one.key && one.present.unwrap() <= to);
        let best = &film[best.unwrap_or(0)..];
        let pictures = found.iter().filter(|sample| sample.track == 0);
        assert!(bytes_of(&found, 0).eq(best.iter().map(|one| &one.bytes[..])));
        assert!(
            pictures
                .map(|one| one.present)
                .eq(best.iter().map(|one| one.present))
        );
        // The sound begins with them, and nothing of it is missing.
        let sound = found.iter().find(|sample| sample.track == 1).unwrap();
        assert!(sound.present <= best[0].present, "at {moment}");
    }
}

#[test]
fn a_small_file_is_the_same_the_second_time() {
    let Some(library) = library() else { return };
    // FFmpeg has all of these in its memory, and goes back there.
    for clip in [AV1, STUDIO, OLD] {
        let (mut reader, _) = open(library, whole(clip)).unwrap();
        let first = rest(&mut reader);
        assert!(!first.is_empty());
        for _ in 0..2 {
            reader.seek(Time::ZERO).unwrap();
            assert!(known(&rest(&mut reader)) == known(&first));
        }
    }
}

#[test]
fn what_our_own_readers_find_is_decoded_as_well() {
    let Some(library) = library() else { return };
    let all = |packets: &[Vec<u8>]| packets.len();
    let (film, packets) = read(STUDIO, Kind::Video, 100);
    assert_eq!((film.codec, all(&packets)), ("prores", 8));
    let shown = pictures(library, &film, packets.iter().map(|packet| &packet[..]));
    assert_eq!(shown.len(), 8);
    assert!(shown.iter().all(is_painted));

    let (song, packets) = read(STUDIO, Kind::Audio, 1000);
    assert_eq!(song.codec, "dts");
    let (length, peak) = sound(library, &song, packets.iter().map(|packet| &packet[..]));
    assert!((0.75..0.9).contains(&length), "{length}");
    assert!((0.08..0.16).contains(&peak), "{peak}");

    let (film, packets) = read(AV1, Kind::Video, 1000);
    assert_eq!(film.codec, "av1");
    let shown = pictures(library, &film, packets.iter().map(|packet| &packet[..]));
    assert_eq!(shown.len(), packets.len());
    assert!(shown.is_sorted_by_key(|one| one.time));
}

#[test]
fn a_track_looks_the_same_to_a_decoder_of_the_device() {
    let Some(library) = library() else { return };
    let (mut reader, contents) = open(library, whole(CLIP)).unwrap();
    let samples = rest(&mut reader);
    for kind in [Kind::Video, Kind::Audio] {
        let (own, packets) = read(CLIP, kind, 1000);
        let mut tracks = contents.tracks.iter();
        let at = tracks.position(|track| track.kind == kind).unwrap();
        let track = &contents.tracks[at];
        assert_eq!((track.codec, &track.config), (own.codec, &own.config));
        assert_eq!((track.width, track.height), (own.width, own.height));
        let shape = (track.sample_rate, track.channels, track.profile);
        assert_eq!(shape, (own.sample_rate, own.channels, own.profile));
        assert!(bytes_of(&samples, at).eq(packets.iter().map(|packet| &packet[..])));
    }
}

/// Bytes that come in small pieces, and only so many of these.
struct Line {
    file: io::Cursor<Vec<u8>>,
    piece: usize,
    left: Arc<AtomicUsize>,
}

impl Read for Line {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let left = self
            .left
            .try_update(SeqCst, SeqCst, |left| left.checked_sub(1));
        left.map_err(|_| ErrorKind::ConnectionAborted)?;
        let size = to.len().min(self.piece);
        self.file.read(&mut to[..size])
    }
}

impl Seek for Line {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

fn line(clip: &[u8], piece: usize, left: usize) -> (Line, Arc<AtomicUsize>) {
    let left = Arc::new(AtomicUsize::new(left));
    let line = Line {
        file: whole(clip),
        piece,
        left: Arc::clone(&left),
    };
    (line, left)
}

#[test]
fn bytes_can_come_one_by_one() {
    let Some(library) = library() else { return };
    let (mut reader, contents) = open(library, whole(OLD)).unwrap();
    let samples = rest(&mut reader);
    let (slow, _) = line(OLD, 1, usize::MAX);
    let (mut reader, same) = open(library, slow).unwrap();
    assert_eq!(same, contents);
    assert!(rest(&mut reader) == samples);
}

#[test]
fn a_reader_goes_on_after_a_seek_when_bytes_come_again() {
    let Some(library) = library() else { return };
    const PIECE: usize = 512;
    let (mut reader, _) = open(library, whole(OLD)).unwrap();
    let all = rest(&mut reader);
    for count in 0..OLD.len() / PIECE + 8 {
        let (broken, left) = line(OLD, PIECE, count);
        let (mut reader, _) = match open(library, broken) {
            Ok(open) => open,
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::ConnectionAborted);
                continue;
            }
        };
        let error = loop {
            match reader.next() {
                Ok(Some(_)) => (),
                Ok(None) => break None,
                Err(error) => break Some(error.kind()),
            }
        };
        assert!(matches!(error, None | Some(ErrorKind::ConnectionAborted)));
        left.store(usize::MAX, SeqCst);
        reader.seek(Time::ZERO).unwrap();
        let again = rest(&mut reader);
        assert!(known(&again) == known(&all), "after {count} pieces");
    }
}

/// Bytes that come one after the other, as from a server that only sends a whole file.
struct Stream {
    line: Line,
    /// How far somebody has read.
    furthest: Arc<AtomicUsize>,
}

impl Read for Stream {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let count = self.line.read(to)?;
        let at = self.line.file.position() as usize;
        self.furthest.fetch_max(at, SeqCst);
        Ok(count)
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match to {
            SeekFrom::End(_) => Err(ErrorKind::Unsupported.into()),
            _ => self.line.seek(to),
        }
    }
}

fn stream(clip: &[u8]) -> (Stream, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let (line, left) = line(clip, 512, usize::MAX);
    let furthest = Arc::new(AtomicUsize::new(0));
    let stream = Stream {
        line,
        furthest: Arc::clone(&furthest),
    };
    (stream, furthest, left)
}

#[test]
fn nobody_looks_at_the_end_of_bytes_that_come_in_order() {
    let Some(library) = library() else { return };
    for clip in [CLIP, DISC] {
        let (mut reader, _) = open(library, whole(clip)).unwrap();
        let all = rest(&mut reader);
        let (bytes, furthest, _) = stream(clip);
        let (mut reader, _) = open(library, bytes).unwrap();
        let furthest = furthest.load(SeqCst);
        assert!(
            furthest < clip.len() * 2 / 3,
            "{furthest} of {}",
            clip.len()
        );
        assert!(known(&rest(&mut reader)) == known(&all));
        // By now all of it is here.
        reader.seek(Time::from_millis(3000)).unwrap();
        let first = reader.next().unwrap().unwrap();
        assert!(first.key && first.present > Some(Time::from_millis(2000)));
        reader.seek(Time::ZERO).unwrap();
        assert!(known(&rest(&mut reader)) == known(&all));
    }
}

#[test]
fn a_reader_goes_on_after_a_seek_that_was_interrupted() {
    let Some(library) = library() else { return };
    let (mut reader, _) = open(library, whole(DISC)).unwrap();
    let all = rest(&mut reader);
    let mut count = 0;
    for pieces in 0..DISC.len() / 512 {
        let (bytes, _, left) = stream(DISC);
        let (mut reader, _) = open(library, bytes).unwrap();
        left.store(pieces, SeqCst);
        // Without an index and a size, it opens the file again for that.
        let error = reader.seek(Time::from_millis(1000)).err();
        left.store(usize::MAX, SeqCst);
        let kind = error.map(|error| error.kind());
        assert!(matches!(kind, None | Some(ErrorKind::ConnectionAborted)));
        count += usize::from(kind.is_some());
        reader.seek(Time::ZERO).unwrap();
        assert!(known(&rest(&mut reader)) == known(&all), "{pieces}");
    }
    assert!(count > 10, "{count}");
}

/// Read and decode a file, however it looks, and go back once.
fn devour(library: Library, clip: Vec<u8>) {
    let is_of_file = |error: &io::Error| {
        matches!(
            error.kind(),
            ErrorKind::InvalidData | ErrorKind::Unsupported
        )
    };
    let (mut reader, contents) = match open(library, io::Cursor::new(clip)) {
        Ok(open) => open,
        Err(error) => return assert!(is_of_file(&error), "{error:?}"),
    };
    let tracks = &contents.tracks;
    let mut films: Vec<_> = tracks
        .iter()
        .map(|track| Pictures::open(library, track).ok())
        .collect();
    let mut songs: Vec<_> = tracks
        .iter()
        .map(|track| Sounds::open(library, track).ok())
        .collect();
    for moment in [0, 1200] {
        if let Err(error) = reader.seek(Time::from_millis(moment)) {
            assert!(is_of_file(&error), "{error:?}");
        }
        for at in 0.. {
            assert!(at < 100_000, "It does not end");
            let sample = match reader.next() {
                Ok(Some(sample)) => sample,
                Ok(None) => break,
                Err(error) => {
                    assert!(is_of_file(&error), "{error:?}");
                    continue;
                }
            };
            if let Some(film) = &mut films[sample.track] {
                let _ = film.decode(&sample.bytes, at, sample.key);
                while film.next().is_some() {}
            }
            if let Some(song) = &mut songs[sample.track] {
                let _ = song.decode(&sample.bytes, at);
            }
        }
        films.iter_mut().flatten().for_each(Pictures::forget);
        songs.iter_mut().flatten().for_each(Sounds::forget);
    }
}

#[test]
fn a_file_that_was_cut_off_does_no_harm() {
    let Some(library) = library() else { return };
    for clip in [OLD, STUDIO, AV1] {
        for part in 0..60 {
            devour(library, clip[..clip.len() * part / 60].to_vec());
        }
    }
}

#[test]
fn damage_at_any_place_does_no_harm() {
    let Some(library) = library() else { return };
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut roll = |sides: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % sides as u64) as usize
    };
    for clip in [OLD, STUDIO, AV1] {
        for _ in 0..60 {
            let mut clip = clip.to_vec();
            // Half of it is where the file says what is in it.
            for _ in 0..1 + roll(12) {
                let size = if roll(2) == 0 { clip.len() } else { 1500 };
                clip[roll(size)] = roll(256) as u8;
            }
            devour(library, clip);
        }
    }
}

/// How much memory this program has, in kilobytes.
#[cfg(unix)]
fn memory() -> u64 {
    let process = process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &process])
        .output();
    let text = String::from_utf8(output.unwrap().stdout).unwrap();
    text.trim().parse().unwrap()
}

#[cfg(unix)]
#[test]
#[ignore = "other tests need memory at the same time. Run it alone"]
fn nothing_is_left_after_a_thousand_files() {
    let library = library().unwrap();
    let round = || {
        let (mut reader, contents) = open(library, whole(OLD)).unwrap();
        let film = Pictures::open(library, &contents.tracks[0]);
        let song = Sounds::open(library, &contents.tracks[1]);
        let (mut film, mut song) = (film.unwrap(), song.unwrap());
        for at in 0..20 {
            let sample = reader.next().unwrap().unwrap();
            if sample.track == 0 {
                film.decode(&sample.bytes, at, sample.key).unwrap();
            } else {
                song.decode(&sample.bytes, at).unwrap();
            }
        }
        // This one has nothing to close.
        assert!(open(library, whole(&OLD[..100])).is_err());
    };
    (0..200).for_each(|_| round());
    let before = memory();
    (0..1000).for_each(|_| round());
    let after = memory();
    assert!(after < before + 8000, "{before} kB became {after} kB");
}

#[test]
fn a_track_that_nobody_decodes_gets_no_decoder() {
    let Some(library) = library() else { return };
    let mut track = crate::track::tests::film("nonsense", &[]);
    assert!(matches!(
        Pictures::open(library, &track),
        Err(Error::Unsupported)
    ));
    assert!(library.decodes("h264").is_some() && library.decodes("nonsense").is_none());
    assert!(library.reads("asf") && !library.reads("nonsense"));
    // Far too large for anybody.
    (track.codec, track.width, track.height) = ("rawvideo", 60_000, 60_000);
    let opened = Pictures::open(library, &track);
    let decoded = opened.and_then(|mut decoder| {
        decoder.decode(&[0; 100], 0, true)?;
        Ok(decoder.next().is_some())
    });
    assert_ne!(decoded.ok(), Some(true));
}

#[cfg(unix)]
#[test]
fn a_library_has_to_be_there_and_to_fit() {
    let nowhere = env::temp_dir().join("libxvp_nowhere.so");
    assert!(matches!(load(&nowhere), Err(Missing::Absent)));
    let misfit = |name: &str, code: &str| {
        let folder = env::temp_dir().join(format!("xvp-{name}-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let source: PathBuf = folder.join(format!("{name}.c"));
        fs::write(&source, code).unwrap();
        let library = compile(&source, &[]);
        fs::remove_dir_all(folder).unwrap();
        match library {
            Err(Missing::Misfit(why)) => why,
            _ => panic!("{name} fits"),
        }
    };
    if Command::new("cc").arg("--version").output().is_err() {
        return;
    }
    let other = "__attribute__((visibility(\"default\"))) int other(void) { return 1; }";
    assert!(misfit("other", other).contains("no xvp_ffmpeg"));
    let newer = "__attribute__((visibility(\"default\"))) \
        const void *xvp_ffmpeg(unsigned version) { return version == 0 ? \"\" : 0; }";
    assert!(misfit("newer", newer).contains("another version"));
}
