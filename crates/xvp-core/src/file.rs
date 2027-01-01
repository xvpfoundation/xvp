//! Read media files without a general demuxer.
//!
//! [`Opening`] finds out what a file holds with a few small reads, and [`File`]
//! describes it: its tracks, chapters, tags and length. A [`Cursor`] then walks
//! one track in decoding order and tells where each packet lies.
//!
//! Nothing here opens a file. Each step either has a result or says which bytes
//! it needs, and the host supplies them from a disk, a server or an application.
//! So the same code reads a film on every platform, and a test can read one from
//! memory.
//!
//! These readers cover MP4 and QuickTime ([`movie`]), Matroska and WebM
//! ([`matroska`]) and AVI ([`avi`]). Whatever they do not understand they decline as a
//! whole, so that a host with a general demuxer can use that instead. A declined file
//! never plays differently. Only a host without one asks for the part that they do
//! understand, with [`Opening::alone`]. What no browser decodes is declined as well,
//! unless the host has the decoders of a device, see [`Opening::equipped`].
//!
//! A host that says both also gets FLV ([`flv`]), Ogg ([`ogg`]), what broadcasts and discs
//! store, which is MPEG transport streams and program streams, and files with nothing but
//! sound: WAV, AIFF, FLAC, and those that are only frames in a row ([`frames`]), which are MP3,
//! AAC, AC-3, E-AC-3 and AMR. Everybody else has a player for those. A library that is never
//! the only one leaves them out, without the feature `files`.

pub mod avi;
mod chapters;
#[cfg(test)]
mod damage;
mod flac;
pub mod flv;
pub mod frames;
mod id3;
mod jpeg;
mod labels;
pub mod matroska;
pub mod movie;
mod multiplex;
pub mod ogg;
mod only;
mod program;
#[cfg(test)]
mod tests;
mod track;
mod transport;
mod wave;
mod window;

use avi::Avi;
use chapters::Chapters;
use flac::Flac;
use flv::Flv;
use frames::Frames;
use jpeg::Look;
use matroska::Matroska;
use movie::{Movie, pieces, pieces::Pieces};
use multiplex::cursor::Multiplex;
use ogg::Ogg;
use only::Only;
pub use track::{Kind, Packing, Track};
use wave::Wave;

/// One encoded picture or block of sound, or one subtitle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Position in the file.
    pub offset: u64,
    /// Length in bytes.
    pub size: u32,
    /// When to present it, in ticks of the track.
    pub time: i64,
    /// How long it lasts, in ticks of the track. Zero if the file does not tell.
    pub duration: u64,
    /// Whether decoding can start here.
    pub key: bool,
    /// Whether the next sample continues this one. Some files cut sound at any place,
    /// and only all parts together are what a decoder wants. All of them have the time
    /// and the duration of the whole.
    pub more: bool,
}

/// A named part of a file, in seconds on the clock of the samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// Where it begins.
    pub start: f64,
    /// Where the next one begins, or the end of the file.
    pub end: f64,
    /// Its name.
    pub title: String,
}

/// Where something lies in a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// Position in the file.
    pub offset: u64,
    /// Length in bytes.
    pub size: usize,
}

/// The longest cover picture worth reading.
const MAX_COVER: usize = 2 * 1024 * 1024;

/// What a file says about itself. Only fields that describe the work: the others
/// can hold places, serial numbers or private data.
#[derive(Clone, Default)]
pub struct Tags {
    /// A field name as FFmpeg spells it, and its value.
    pub text: Vec<(&'static str, String)>,
}

impl Tags {
    // The first value of a field counts.
    fn push(&mut self, field: Option<&'static str>, text: &[u8]) {
        if let Some(field) = field
            && !text.is_empty()
            && text.len() <= 4096
            && self.text.iter().all(|&(known, _)| known != field)
        {
            self.text
                .push((field, String::from_utf8_lossy(text).into_owned()));
        }
    }
}

/// Everything that the header of a file says.
#[derive(Clone, Default)]
pub struct About {
    /// Every track, including the ones that no player can use. A track is known by
    /// its position in this list.
    pub tracks: Vec<Track>,
    /// Chapters in order.
    pub chapters: Vec<Chapter>,
    /// Title, artist and the like.
    pub tags: Tags,
    /// A cover picture as JPEG or PNG.
    pub cover: Option<Part>,
    /// The bytes of the cover, if the file has them in another form, so that they are not
    /// a part of it. Ogg stores a picture as text, on as many pages as it takes.
    pub picture: Option<Vec<u8>>,
    /// Fonts for the subtitles.
    pub fonts: Vec<Part>,
    /// Length of the presentation in seconds.
    pub duration: f64,
    /// Time of the earliest sound or picture in seconds. Sample times include it.
    pub origin: f64,
}

/// What a reader needs next, or has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<T> {
    /// These bytes. They lie within the file, and there are at most 256 KiB.
    Read {
        /// Position in the file.
        offset: u64,
        /// Number of bytes.
        count: usize,
    },
    /// The result.
    Done(T),
}

enum Format {
    Avi(Avi),
    Flac(Only<Flac>),
    Flv(Only<Flv>),
    Frames(Only<Frames>),
    Movie(Movie),
    Pieces(Pieces),
    Matroska(Matroska),
    Multiplex(Only<Multiplex>),
    Ogg(Only<Ogg>),
    Wave(Only<Wave>),
}

/// A file that a reader understands.
pub struct File {
    about: About,
    format: Format,
}

impl File {
    /// What the header says.
    pub fn about(&self) -> &About {
        &self.about
    }

    /// Whether a cursor finds its samples on a walk through the file. The others have a list of
    /// all of them.
    pub fn walks(&self) -> bool {
        !matches!(self.format, Format::Avi(_) | Format::Movie(_))
    }

    /// Whether the duration of a picture is how long it is shown, so that there can be a pause
    /// behind it. In MP4 and AVI it is how much later the next one is decoded.
    pub fn has_pauses(&self) -> bool {
        self.walks() && !matches!(self.format, Format::Pieces(_))
    }

    /// Where the last sound or picture ends. An index of any size can follow. None if only a
    /// walk through the file tells.
    pub fn end(&self) -> Option<u64> {
        match &self.format {
            Format::Avi(file) => file.end(),
            Format::Movie(movie) => movie.end(&self.about),
            _ => None,
        }
    }

    /// The short name of the format, as FFmpeg spells it.
    pub fn format(&self) -> &'static str {
        match &self.format {
            Format::Avi(_) => "avi",
            Format::Flac(_) => "flac",
            Format::Flv(_) => "flv",
            Format::Frames(file) => file.format(),
            Format::Movie(_) | Format::Pieces(_) => "mov,mp4,m4a,3gp,3g2,mj2",
            Format::Matroska(_) => "matroska,webm",
            Format::Multiplex(file) => file.name(),
            Format::Ogg(_) => "ogg",
            Format::Wave(file) => file.name(),
        }
    }

    /// Absolute presentation time, in track ticks, of the picture covering a
    /// seek. Only an indexed movie can prove this without reading more bytes.
    pub fn seek_picture(&self, cursor: &Cursor, seconds: f64) -> Option<i64> {
        let (Format::Movie(movie), Place::Movie(place)) = (&self.format, &cursor.place) else {
            return None;
        };
        movie.seek_picture(cursor.index, *place, seconds)
    }

    /// Start reading a track so that `seconds` can be shown or heard. For a picture
    /// that is the independent picture before it. For sound it is a few packets
    /// earlier, which settles the decoder.
    pub fn seek(&self, index: usize, seconds: f64) -> Option<Cursor> {
        let track = self.about.tracks.get(index)?;
        let place = match &self.format {
            Format::Avi(file) => Place::Avi(Box::new(file.cursor(track, index, seconds)?)),
            Format::Flac(file) => Place::Flac(Only::new(file.cursor(track, seconds))),
            Format::Flv(file) => Place::Flv(Only::new(file.cursor(index, seconds)?)),
            Format::Frames(file) => Place::Frames(Only::new(file.cursor(seconds))),
            Format::Movie(movie) => Place::Movie(movie.cursor(track, index, seconds)?),
            Format::Pieces(file) => Place::Pieces(Box::new(file.cursor(track, index, seconds)?)),
            Format::Matroska(file) => Place::Matroska(Box::new(file.cursor(index, seconds)?)),
            Format::Multiplex(file) => {
                Place::Multiplex(Only::new(file.cursor(track, index, seconds)?))
            }
            Format::Ogg(file) => Place::Ogg(Only::new(file.cursor(
                &self.about.tracks,
                index,
                seconds,
            )?)),
            Format::Wave(file) => Place::Wave(Only::new(file.cursor(track, seconds))),
        };
        Some(Cursor { index, place })
    }

    /// The next sample in decoding order, or nothing at the end of the track.
    pub fn next(&self, cursor: &mut Cursor) -> Step<Option<Sample>> {
        match (&self.format, &mut cursor.place) {
            (Format::Avi(file), Place::Avi(place)) => file.next(cursor.index, place),
            (Format::Flac(file), Place::Flac(place)) => file.next(place),
            (Format::Flv(file), Place::Flv(place)) => file.next(cursor.index, place),
            (Format::Frames(file), Place::Frames(place)) => file.next(place),
            (Format::Movie(movie), Place::Movie(place)) => {
                Step::Done(movie.next(cursor.index, place))
            }
            (Format::Pieces(file), Place::Pieces(place)) => file.next(cursor.index, place),
            (Format::Matroska(file), Place::Matroska(place)) => {
                let Some(track) = self.about.tracks.get(cursor.index) else {
                    return Step::Done(None);
                };
                file.next(cursor.index, track.kind, place)
            }
            (Format::Multiplex(file), Place::Multiplex(place)) => {
                let Some(track) = self.about.tracks.get(cursor.index) else {
                    return Step::Done(None);
                };
                file.next(track, place)
            }
            (Format::Ogg(file), Place::Ogg(place)) => file.next(cursor.index, place),
            (Format::Wave(file), Place::Wave(place)) => file.next(place),
            // A cursor of another file.
            _ => Step::Done(None),
        }
    }
}

enum Place {
    Avi(Box<avi::Cursor>),
    Flac(Only<flac::Cursor>),
    Flv(Only<flv::Cursor>),
    Frames(Only<frames::Cursor>),
    Movie(movie::Cursor),
    Pieces(Box<pieces::Cursor>),
    Matroska(Box<matroska::Cursor>),
    Multiplex(Only<multiplex::cursor::Cursor>),
    Ogg(Only<ogg::Cursor>),
    Wave(Only<wave::Cursor>),
}

/// A position in one track. It belongs to the file that it came from.
pub struct Cursor {
    index: usize,
    place: Place,
}

impl Cursor {
    /// Supply the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        match &mut self.place {
            Place::Avi(place) => place.provide(bytes),
            Place::Flac(place) => place.provide(bytes),
            Place::Flv(place) => place.provide(bytes),
            Place::Frames(place) => place.provide(bytes),
            Place::Matroska(place) => place.provide(bytes),
            Place::Pieces(place) => place.provide(bytes),
            Place::Multiplex(place) => place.provide(bytes),
            Place::Ogg(place) => place.provide(bytes),
            Place::Wave(place) => place.provide(bytes),
            Place::Movie(_) => {}
        }
    }

    /// Do without captions that began longer than this many seconds before the wanted
    /// moment. A file without an index for them has to be read from there on, which can
    /// take a slow host too long. Say so before the first step.
    pub fn lead(&mut self, seconds: f64) {
        match &mut self.place {
            Place::Matroska(place) => place.lead(seconds),
            Place::Pieces(place) => place.lead(seconds),
            Place::Multiplex(place) => place.lead(seconds),
            _ => {}
        }
    }

    /// Give captions from before the wanted moment even if they are over by then, as far as
    /// [`Self::lead`] allows. Later ones can need them. Say so before the first step.
    pub fn build_up(&mut self) {
        if let Place::Matroska(place) = &mut self.place {
            place.build_up();
        }
    }

    /// Whether it still looks for its place. Some files have no index, so that takes a few
    /// small reads all over them, and what lies behind each is of no use.
    pub fn is_hunting(&self) -> bool {
        match &self.place {
            Place::Matroska(place) => place.is_hunting(),
            Place::Pieces(place) => place.is_hunting(),
            Place::Multiplex(place) => place.is_hunting(),
            _ => false,
        }
    }

    /// The first byte that a coming sample can have, of those that were read. Where one
    /// ends can show only when the next one begins. So a host that lets go of what it read
    /// keeps everything from here on. None if nothing is left of that. Before its first
    /// sample a cursor can still go back.
    pub fn pending(&self) -> Option<u64> {
        match &self.place {
            Place::Multiplex(place) => place.pending(),
            _ => None,
        }
    }

    /// The track as the last sample needs it, if that is not what the one before it needed.
    /// The first one counts from what the file says about the track. A recording of a
    /// broadcast can go from stereo to surround where the film begins.
    pub fn changed(&self) -> Option<&Track> {
        match &self.place {
            Place::Multiplex(place) => place.changed(),
            _ => None,
        }
    }

    /// How far the file has been read, in ticks of the track, if its samples do not
    /// tell. Subtitles can be minutes apart.
    pub fn reached(&self) -> Option<i64> {
        match &self.place {
            Place::Matroska(place) => place.reached(),
            Place::Pieces(place) => place.reached(),
            Place::Multiplex(place) => place.reached(),
            _ => None,
        }
    }

    /// Whether the last sample is the first one of another recording within the same track,
    /// so that nothing a decoder knows from before is of use to it. Only Ogg has such
    /// tracks. The decoder starts anew, but its configuration stays.
    pub fn begins(&self) -> bool {
        match &self.place {
            Place::Ogg(place) => place.begins(),
            _ => false,
        }
    }
}

enum Search {
    /// Nothing is known but the length.
    New,
    Avi(Box<avi::Opening>),
    Flac(Only<flac::Opening>),
    Flv(Only<flv::Opening>),
    Frames(Only<frames::Opening>),
    Movie(movie::Scan),
    Pieces(Box<pieces::Opening>),
    Matroska(Box<matroska::Opening>),
    Multiplex(Only<multiplex::open::Opening>),
    Ogg(Only<ogg::Opening>),
    Wave(Only<wave::Opening>),
    /// The file is known, except for its pictures.
    Look(Box<Look>),
}

/// What a host said about itself before the first step.
#[derive(Clone, Copy, Default)]
struct Host {
    nearby: bool,
    in_order: bool,
    alone: bool,
    equipped: bool,
}

impl Host {
    /// Whether nothing plays what the readers here decline, and the device has decoders.
    /// Every other host has a player for whatever is not a movie, Matroska or AVI.
    fn is_only(self) -> bool {
        cfg!(feature = "files") && self.alone && self.equipped
    }
}

/// Find out what a file holds.
pub struct Opening {
    size: u64,
    host: Host,
    music: bool,
    recordings: bool,
    search: Search,
}

/// Whether a reader here can know a file that begins with these bytes. The first sixteen
/// are enough.
pub fn is_known(bytes: &[u8]) -> bool {
    movie::is(bytes) || matroska::is(bytes) || avi::is(bytes)
}

/// The same for a host that is [`alone`](Opening::alone) and
/// [`equipped`](Opening::equipped), which also gets files with nothing but sound. Those that
/// have no name at their start stay unknown.
pub fn is_known_alone(bytes: &[u8]) -> bool {
    is_known(bytes) || is_sound(bytes)
}

/// Whether a file that begins like this is a live stream or a radio station if nobody knows
/// how long it is. The readers here need its end, so nobody should wait for that.
pub fn is_live(bytes: &[u8]) -> bool {
    flv::is(bytes) || ogg::is(bytes)
}

fn is_sound(bytes: &[u8]) -> bool {
    wave::is(bytes) || flac::is(bytes)
}

impl Opening {
    /// Start with the length of the file in bytes.
    pub fn new(size: u64) -> Self {
        Self {
            size,
            host: Host::default(),
            music: false,
            recordings: false,
            search: Search::New,
        }
    }

    /// The file is on this device, where many small reads take no time. Say so before
    /// the first step.
    pub fn nearby(&mut self) {
        self.host.nearby = true;
    }

    /// The server cannot seek, so the end of the file is the last to arrive. A file with
    /// nothing but sound is not worth that wait for its title, nor is a recording of a
    /// broadcast for its exact length. Say so before the first step.
    pub fn in_order(&mut self) {
        self.host.in_order = true;
    }

    /// The host has no other reader. Rather than decline a film over a track that is
    /// not the film itself, list that one without samples, so that the rest plays.
    /// Chapters that only a text track names are left out. Say so before the first step.
    pub fn alone(&mut self) {
        self.host.alone = true;
    }

    /// Try the readers for sound files even when another player can take over.
    pub fn music(&mut self) {
        self.music = true;
    }

    /// Read transport and program streams so the player can find caption
    /// services in the video, even on a host with a fallback player.
    pub fn recordings(&mut self) {
        self.recordings = true;
    }

    fn reads_music(&self) -> bool {
        cfg!(feature = "files") && self.host.equipped && (self.music || self.host.alone)
    }

    /// The host has the decoders of a device, and asks it about every track before it
    /// plays one. So the readers also accept what no browser decodes, such as ProRes and
    /// plain sound in QuickTime. A host that does not say so has another reader for these,
    /// with decoders of its own. Say so before the first step.
    pub fn equipped(&mut self) {
        self.host.equipped = true;
    }

    /// The first read. Nothing if no file can be this short.
    pub fn start(&self) -> Step<Option<File>> {
        match self.size {
            0..16 => Step::Done(None),
            size => Step::Read {
                offset: 0,
                count: usize::try_from(size)
                    .unwrap_or(window::READ)
                    .min(window::READ),
            },
        }
    }

    /// Whether the first bytes of what the last step asked for are enough to go on, before
    /// the rest is here. A movie takes what there is. So a host learns at once where its
    /// header lies, and can load that while the first read is still on its way. Matroska goes
    /// on in small steps. The header of a file with nothing but sound is much shorter than
    /// that read, and its frames can begin to play as soon as some of them are here.
    pub fn enough(&self, bytes: &[u8]) -> bool {
        match &self.search {
            Search::New => {
                movie::is(bytes)
                    || matroska::is(bytes)
                    || self.reads_music()
                        && (is_sound(bytes)
                            || ogg::Opening::enough(bytes, self.size, self.host)
                                && self.host.is_only()
                            || frames::Opening::enough(bytes, self.size, self.host))
            }
            Search::Movie(scan) => scan.enough(bytes),
            _ => false,
        }
    }

    /// What to read next once there is a file. More of what it says about itself can lie
    /// behind the media: the index, chapters, tags, a cover and fonts. It plays without them,
    /// so nobody has to wait. [`Self::provide`] goes on with this read, and comes to the
    /// same file with all of that. Every cursor of the first one is good for the second one.
    /// Nothing if there is no more to know.
    pub fn later(&self) -> Step<Option<File>> {
        match &self.search {
            Search::Matroska(opening) => opening.later(),
            _ => Step::Done(None),
        }
    }

    /// Whether the last file has all that it says about itself. What can still come then is an
    /// index, and whoever goes somewhere before that reads it without this.
    pub fn is_told(&self) -> bool {
        match &self.search {
            Search::Matroska(opening) => opening.is_told(),
            _ => true,
        }
    }

    /// How many bytes from the last read on it takes for certain, with those of that
    /// read. A header can be longer than what one step asks for.
    pub fn ahead(&self) -> u64 {
        match &self.search {
            Search::Movie(scan) => scan.ahead(),
            Search::Pieces(opening) => opening.ahead(),
            _ => 0,
        }
    }

    /// Continue with the bytes that the last step asked for. The result is nothing
    /// for a file that no reader here understands.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Search::New = self.search {
            self.search = self.recognize(bytes);
        }
        let step = match &mut self.search {
            Search::New => Step::Done(None),
            Search::Avi(opening) => opening.provide(bytes),
            Search::Flac(opening) => opening.provide(bytes),
            Search::Flv(opening) => opening.provide(bytes),
            Search::Frames(opening) => match opening.provide(bytes) {
                // FLAC can have a tag in front as well. If that goes beyond the first read,
                // nobody knew before what comes behind it.
                Step::Done(None) if opening.is_tagged() => {
                    let opening = flac::Opening::new(self.size, self.host);
                    self.search = Search::Flac(Only::new(opening));
                    return self.start();
                }
                step => step,
            },
            Search::Matroska(opening) => opening.provide(bytes),
            Search::Multiplex(opening) => opening.provide(bytes),
            Search::Ogg(opening) => opening.provide(bytes),
            Search::Wave(opening) => opening.provide(bytes),
            Search::Movie(scan) => match scan.provide(bytes) {
                movie::Step::Read { offset, count } => Step::Read { offset, count },
                movie::Step::Header { bytes, offset } => {
                    Step::Done(Movie::open(bytes, offset, self.size, self.host))
                }
                movie::Step::Pieces {
                    header,
                    offset,
                    here,
                } => {
                    let opening = pieces::Opening::new(header, offset, here, self.size, self.host);
                    self.search = Search::Pieces(Box::new(opening));
                    return self.provide(&[]);
                }
                movie::Step::Declined => Step::Done(None),
            },
            Search::Pieces(opening) => match opening.provide(bytes) {
                Step::Done(None) if opening.is_untimed() => {
                    let mut scan = self.scan();
                    scan.list_all();
                    self.search = Search::Movie(scan);
                    return self.start();
                }
                step => step,
            },
            Search::Look(look) => look.provide(bytes),
        };
        let Step::Done(Some(file)) = step else {
            return step;
        };
        let Some(index) = jpeg::unknown(&file).filter(|_| self.host.equipped) else {
            return Step::Done(Some(file));
        };
        if let Step::Read { offset, count } = self.later() {
            // Such a file is looked at once, when all of it is known.
            return Step::Read { offset, count };
        }
        // Whoever plays everything alone has a decoder that puts two halves together.
        let weaves = self.host.is_only();
        let Some(mut look) = Look::new(file, index, self.size, weaves) else {
            return Step::Done(None);
        };
        let step = look.step();
        self.search = Search::Look(Box::new(look));
        step
    }

    /// Who reads a file that begins with these bytes. The order counts. Most formats have a mark
    /// at their start. Streams have none, only something that comes again and again, and frames
    /// of sound are last because nearly everything has something that looks like one. Whatever
    /// nobody knows goes to the reader of movies, which looks for a header elsewhere.
    fn recognize(&self, bytes: &[u8]) -> Search {
        let Self { size, host, .. } = *self;
        if matroska::is(bytes) {
            return Search::Matroska(Box::new(matroska::Opening::new(size, host)));
        }
        if avi::is(bytes) {
            return Search::Avi(Box::new(avi::Opening::new(size, host)));
        }
        if host.is_only() && !movie::is(bytes) {
            return self.additional(bytes, true);
        }
        if self.recordings
            && cfg!(feature = "files")
            && host.equipped
            && let Some(opening) = multiplex::open::Opening::new(size, host, bytes)
        {
            return Search::Multiplex(Only::new(opening));
        }
        if self.reads_music() && !movie::is(bytes) {
            return self.additional(bytes, false);
        }
        Search::Movie(self.scan())
    }

    fn additional(&self, bytes: &[u8], films: bool) -> Search {
        let Self { size, host, .. } = *self;
        if wave::is(bytes) {
            return Search::Wave(Only::new(wave::Opening::new(size, host)));
        }
        if flac::is(bytes) {
            return Search::Flac(Only::new(flac::Opening::new(size, host)));
        }
        if films {
            if ogg::is(bytes) {
                return Search::Ogg(Only::new(ogg::Opening::new(size, host)));
            }
            if flv::is(bytes) {
                return Search::Flv(Only::new(flv::Opening::new(size, host)));
            }
            if let Some(opening) = multiplex::open::Opening::new(size, host, bytes) {
                return Search::Multiplex(Only::new(opening));
            }
        }
        if frames::is(bytes, size) {
            return Search::Frames(Only::new(frames::Opening::new(size, host)));
        }
        Search::Movie(self.scan())
    }

    fn scan(&self) -> movie::Scan {
        let mut scan = movie::Scan::new(self.size);
        if self.host.nearby {
            scan.nearby();
        }
        if self.host.alone {
            scan.alone();
        }
        scan
    }
}

#[cfg(test)]
const ALONE: Host = Host {
    nearby: false,
    in_order: false,
    alone: true,
    equipped: false,
};

/// Read a whole file that lies in memory: what it is, and every sample of a track.
#[cfg(test)]
fn open(bytes: &[u8]) -> Option<File> {
    finish(Opening::new(bytes.len() as u64), bytes)
}

/// The same for a host with the decoders of a device.
#[cfg(test)]
fn open_equipped(bytes: &[u8]) -> Option<File> {
    let mut opening = Opening::new(bytes.len() as u64);
    opening.equipped();
    finish(opening, bytes)
}

/// The same for a host that has no other reader either.
#[cfg(test)]
fn open_alone(bytes: &[u8]) -> Option<File> {
    let mut opening = Opening::new(bytes.len() as u64);
    opening.alone();
    opening.equipped();
    finish(opening, bytes)
}

/// The same for a host that has decoders and no other player. It may go on as soon as the
/// first few bytes are here, and then it has to find out the same.
#[cfg(test)]
fn open_only(bytes: &[u8]) -> Option<File> {
    let open = |first: usize| {
        let mut opening = Opening::new(bytes.len() as u64);
        opening.equipped();
        opening.alone();
        let step = match opening.start() {
            Step::Read { count, .. } => opening.provide(&bytes[..count.min(first)]),
            step => step,
        };
        go_on(opening, step, bytes)
    };
    let about = |file: &Option<File>| {
        let about = file.as_ref()?.about();
        let covers = (about.cover, about.picture.clone());
        let texts = (about.tags.text.clone(), about.chapters.clone());
        Some((about.duration, about.tracks.clone(), texts, covers))
    };
    let (all, few) = (open(usize::MAX), open(16));
    assert_eq!(about(&few), about(&all));
    all
}

#[cfg(test)]
fn finish(opening: Opening, bytes: &[u8]) -> Option<File> {
    let step = opening.start();
    go_on(opening, step, bytes)
}

#[cfg(test)]
fn go_on(mut opening: Opening, mut step: Step<Option<File>>, bytes: &[u8]) -> Option<File> {
    for _ in 0..10_000 {
        match step {
            Step::Read { offset, count } => {
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(Some(_)) if let Step::Read { offset, count } = opening.later() => {
                step = Step::Read { offset, count };
            }
            Step::Done(file) => return file,
        }
    }
    panic!("The header never ends");
}

#[cfg(test)]
fn samples(file: &File, bytes: &[u8], index: usize, seconds: f64) -> Vec<Sample> {
    let mut cursor = file.seek(index, seconds).expect("a track with samples");
    let mut found = Vec::new();
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => cursor.provide(&bytes[offset as usize..][..count]),
            Step::Done(Some(sample)) => found.push(sample),
            Step::Done(None) => return found,
        }
    }
}
