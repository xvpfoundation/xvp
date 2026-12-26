//! What belongs to a download: from the texts that were read to a list of files, and to
//! the manifests that lead a player to them.

use super::{
    Document, Error, Job, MAX_FILES, PIECE, Purpose, Wishes, dash, hls, offline::path, state::sum,
};
use crate::{
    adaptive::{MAX_MANIFEST_BYTES, Resource, Rung, ladder, preferred_audio_track, smooth},
    address,
    engine::{self, Missing},
    map::Map,
    order::sort_by_key,
    playlist::Protocol,
    time::Time,
};

/// How much of a source to look at before it is known what it is.
const HEAD: u64 = 4096;
/// What everything that comes before the media weighs, if nobody says.
const LIGHT: u64 = 1000;
/// What a segment weighs at most. A manifest can claim any bitrate.
const HEAVY: u64 = 1 << 32;

pub(super) type Result<T> = std::result::Result<T, Error>;

/// What there is to plan with.
pub(super) struct Known<'a> {
    pub address: &'a str,
    pub wishes: &'a Wishes,
    pub formats: &'a [(String, bool)],
    pub documents: &'a [Document],
    /// The documents that nobody needs and that cannot be read.
    pub lost: &'a [String],
}

/// How far the texts lead.
pub(super) enum Draft {
    /// These have to be read first.
    Read(Vec<Job>),
    /// The device has to say which of these formats it plays.
    Inspect(Vec<String>),
    /// This is all of it.
    Ready(Vec<Job>, Layout),
}

/// What leads a player to the files.
pub(super) enum Layout {
    /// The files are the pieces of a film.
    Film,
    Hls(Box<hls::Layout>),
    Dash(Box<dash::Layout>),
}

/// Why a stream is refused whose copy would not say all that it says.
pub(super) const TOO_LONG: &str = "The stream is too long to be downloaded.";

impl Layout {
    /// Read the manifests back before anything is loaded for them. They list what the
    /// source only counts, so they can be too long for a player that reads the source.
    fn check(&self) -> Result<()> {
        match self {
            Self::Film => Ok(()),
            Self::Hls(layout) => layout.check(),
            Self::Dash(layout) => layout.check(),
        }
    }

    /// The manifests by the names of their files, without the tracks that are lost. The
    /// first one is where a player starts.
    pub fn manifests(self, lost: &[usize]) -> Vec<(String, String)> {
        match self {
            Self::Film => Vec::new(),
            Self::Hls(layout) => layout.manifests(lost),
            Self::Dash(layout) => layout.manifests(lost),
        }
    }
}

pub(super) fn media(reason: &'static str) -> Error {
    Error::Source(engine::Error::Media(reason))
}

pub(super) fn undecodable(formats: Vec<String>) -> Error {
    Error::Source(engine::Error::Unsupported(Missing::Decoder(formats)))
}

pub(super) fn absolute(base: &str, reference: &str) -> Result<String> {
    address::follow(base, reference).ok_or(media("Invalid media address."))
}

impl Known<'_> {
    pub fn document(&self, name: &str) -> Option<&Document> {
        self.documents.iter().find(|document| document.name == name)
    }

    pub fn is_lost(&self, name: &str) -> bool {
        self.lost.iter().any(|lost| lost == name)
    }

    /// Whether the device plays a format, if it has said so.
    pub fn plays(&self, format: &str) -> bool {
        self.formats
            .iter()
            .any(|(known, plays)| known == format && *plays)
    }

    /// The formats that nobody has asked the device about.
    pub fn unknown(&self, formats: impl Iterator<Item = String>) -> Vec<String> {
        let mut unknown = Vec::new();
        for format in formats.filter(|format| !format.is_empty()) {
            let known = self.formats.iter().any(|(known, _)| *known == format);
            if !known && !unknown.contains(&format) {
                unknown.push(format);
            }
        }
        unknown
    }

    pub fn draw(&self) -> Result<Draft> {
        if let Some(whole) = self.document("manifest") {
            return self.stream(whole);
        }
        let read = |name, range| {
            let path = self.address.to_owned();
            let job = Job::read(name, Resource { path, range }, None);
            Ok(Draft::Read(vec![job]))
        };
        let named = Protocol::from_path(path(self.address));
        if !matches!(named, Protocol::Hls | Protocol::Dash) {
            let Some(head) = self.document("head") else {
                return read("head", Some((0, HEAD - 1)));
            };
            let text = String::from_utf8_lossy(&head.body);
            let utf16 = matches!(head.body.get(..2), Some([0xff, 0xfe] | [0xfe, 0xff]));
            let start = text.trim_start_matches('\u{feff}').trim_start();
            let is_page = |name: &str| {
                let start = start.get(..name.len());
                start.is_some_and(|start| start.eq_ignore_ascii_case(name))
            };
            if is_page("<!doctype html") || is_page("<html") {
                // A hotel asks for the name of its guest like this.
                return Err(media("The address leads to a web page."));
            }
            if !(utf16 || start.starts_with("#EXTM3U") || start.starts_with('<')) {
                return film(head);
            }
            if head.total == Some(head.body.len() as u64) {
                return self.stream(head);
            }
        }
        read("manifest", None)
    }

    fn stream(&self, manifest: &Document) -> Result<Draft> {
        let text = smooth::manifest(manifest.body.clone()).map_err(media)?;
        let draft = if text.trim_start_matches('\u{feff}').starts_with("#EXTM3U") {
            hls::draw(self, &text, &manifest.address)
        } else {
            dash::draw(self, &text, &manifest.address)
        }?;
        if let Draft::Ready(_, layout) = &draft {
            layout.check()?;
        }
        Ok(draft)
    }

    /// Which sound to store: the best of every wished language, or else what a player
    /// chooses on its own.
    pub fn sounds<'a>(&self, tracks: impl Iterator<Item = (&'a str, bool)> + Clone) -> Vec<usize> {
        let mut chosen = Vec::new();
        for language in &self.wishes.audio {
            // One without a language is never a match, so it wins only if nothing is.
            let all = [("", false)].into_iter().chain(tracks.clone());
            let at = preferred_audio_track(all, language, Some(false));
            if let Some(at) = at.checked_sub(1)
                && !chosen.contains(&at)
            {
                chosen.push(at);
            }
        }
        if chosen.is_empty() {
            chosen.push(preferred_audio_track(tracks, "", None));
        }
        chosen
    }

    /// Whether to store subtitles in a language. Everybody needs the forced ones, in the
    /// language that they listen to.
    pub fn reads(&self, language: &str, forced: bool, heard: &[&str]) -> bool {
        let is = |wish: &str| {
            let both = [("", false), (language, false)].into_iter();
            preferred_audio_track(both, wish, None) == 1
        };
        self.wishes.subtitles.iter().any(|wish| is(wish))
            || forced && heard.iter().any(|heard| !heard.is_empty() && is(heard))
    }

    /// The best picture that is not larger than wished, or else the smallest one.
    pub fn picture(&self, rungs: &[(Rung<'_>, f64)]) -> usize {
        let heights = rungs.iter().map(|(_, height)| *height);
        let least = heights.fold(f64::MAX, f64::min);
        let wished = self.wishes.max_height.map_or(f64::MAX, f64::from);
        // The height comes first. A larger picture must not beat one that is small enough.
        let limit = wished.max(least);
        let (places, fits): (Vec<_>, Vec<_>) = (0..)
            .zip(rungs)
            .filter(|(_, (_, height))| *height <= limit)
            .map(|(at, (rung, _))| (at, *rung))
            .unzip();
        let good = ladder(&fits, self.wishes.high_dynamic_range).into_iter();
        let rate = |&at: &usize| fits[at].bandwidth;
        let best = if least > wished {
            good.min_by_key(rate)
        } else {
            good.max_by_key(rate)
        };
        best.map_or(0, |at| places[at])
    }
}

/// A film as pieces of one size, so that whatever interrupts a download costs little.
fn film(head: &Document) -> Result<Draft> {
    let total = head.total.filter(|total| *total > 0).ok_or(Error::Length)?;
    if total.div_ceil(PIECE) > MAX_FILES as u64 {
        return Err(media("The film is too large."));
    }
    let mut files = Files::default();
    // A film of another length is another film.
    let mut track = Track::new("film", &[&total.to_le_bytes()], Purpose::Media, None, 0);
    for first in (0..total).step_by(PIECE as usize) {
        let piece = Resource {
            path: head.address.clone(),
            range: Some((first, total.min(first + PIECE) - 1)),
        };
        files.add(&mut track, &head.address, &piece, Time::ZERO, Time::ZERO)?;
    }
    Ok(Draft::Ready(files.finish(), Layout::Film))
}

/// A track on its way to the disk.
pub(super) struct Track {
    /// How the names of its files begin.
    label: String,
    /// What is the same about it with every token.
    identity: u64,
    pub purpose: Purpose,
    /// Its number, if a player can do without it.
    optional: Option<usize>,
    /// Bits per second.
    rate: u64,
    count: usize,
    /// The file that the next bytes can go to, if they follow on its last ones.
    open: Option<usize>,
    /// The setups and keys that it has already.
    known: Map<u64, (usize, Resource)>,
}

impl Track {
    pub fn new(
        label: &str,
        identity: &[&[u8]],
        purpose: Purpose,
        optional: Option<usize>,
        rate: u64,
    ) -> Self {
        Self {
            label: label.to_owned(),
            identity: mix(identity),
            purpose,
            optional,
            rate,
            count: 0,
            open: None,
            known: Map::new(),
        }
    }
}

/// One number for several fields. Each one counts with its length.
fn mix(fields: &[&[u8]]) -> u64 {
    let sums = fields.iter().flat_map(|field| {
        let length = field.len() as u64;
        [length.to_le_bytes(), sum(field).to_le_bytes()]
    });
    sum(&sums.collect::<Vec<_>>().concat())
}

/// The files of a download.
#[derive(Default)]
pub(super) struct Files {
    jobs: Vec<Job>,
    /// The tracks that cannot be stored although a player would do without them.
    pub lost: Vec<usize>,
}

impl Files {
    /// All of them, in the order of their turns.
    pub fn finish(self) -> Vec<Job> {
        let Self { mut jobs, lost } = self;
        jobs.retain(|job| job.optional.is_none_or(|track| !lost.contains(&track)));
        sort_by_key(&mut jobs, |job| job.turn);
        jobs
    }

    /// Plan a segment, and tell where it will lie on the disk.
    pub fn add(
        &mut self,
        track: &mut Track,
        base: &str,
        what: &Resource,
        start: Time,
        length: Time,
    ) -> Result<Resource> {
        let address = absolute(base, &what.path)?;
        if is_inside(&address) {
            return Ok(what.clone());
        }
        let mark = smooth::mark(&what.path);
        let seconds = length.as_seconds().max(0.);
        let guess = ((track.rate as f64 * seconds / 8.) as u64).min(HEAVY);
        if let Some((first, last)) = what.range
            && let Some(job) = track.open.map(|at| &mut self.jobs[at])
            && let Some((begin, end)) = &mut job.fetch.from.range
            && job.fetch.from.path == address
            && *end + 1 == first
            && last - *begin < PIECE
        {
            // Parts of a file that follow on one another are one request.
            *end = last;
            job.weight = last - *begin + 1;
            return Ok(Resource {
                path: format!("{}{mark}", job.fetch.name),
                range: Some((first - *begin, last - *begin)),
            });
        }
        let turn = match track.purpose {
            Purpose::Subtitles => 1 << 56,
            Purpose::Preview => 3 << 56,
            _ => 2 << 56,
        };
        let moment = start.as_seconds().max(0.) * 1000.;
        let turn = turn + (moment as u64).min((1 << 56) - 1);
        let at = self.push(
            track,
            track.purpose,
            address,
            what.range,
            turn,
            guess,
            start,
        )?;
        track.open = Some(at);
        Ok(Resource {
            path: format!("{}{mark}", self.jobs[at].fetch.name),
            range: what.range.map(|(first, last)| (0, last - first)),
        })
    }

    /// Plan what many segments need, such as a setup or a key.
    pub fn add_once(
        &mut self,
        track: &mut Track,
        purpose: Purpose,
        base: &str,
        what: &Resource,
    ) -> Result<Resource> {
        let address = absolute(base, &what.path)?;
        if is_inside(&address) {
            return Ok(what.clone());
        }
        let (first, last) = what.range.unwrap_or((0, u64::MAX));
        let key = mix(&[
            address.as_bytes(),
            &first.to_le_bytes(),
            &last.to_le_bytes(),
        ]);
        if let Some((at, place)) = track.known.get(&key) {
            let from = &self.jobs[*at].fetch.from;
            if from.path == address && from.range == what.range {
                return Ok(place.clone());
            }
        }
        let at = self.push(track, purpose, address, what.range, 0, LIGHT, Time::ZERO)?;
        let place = Resource {
            path: self.jobs[at].fetch.name.clone(),
            range: what.range.map(|(first, last)| (0, last - first)),
        };
        track.known.insert(key, (at, place.clone()));
        Ok(place)
    }

    #[expect(clippy::too_many_arguments, reason = "each one is used once")]
    fn push(
        &mut self,
        track: &mut Track,
        purpose: Purpose,
        address: String,
        range: Option<(u64, u64)>,
        turn: u64,
        guess: u64,
        start: Time,
    ) -> Result<usize> {
        if self.jobs.len() >= MAX_FILES {
            return Err(media("The stream has too many files."));
        }
        // Folders and queries hold tokens. The name of the file, its place and what the
        // manifest says about the track stay the same.
        let file = path(&address).rsplit('/').next().unwrap_or_default();
        let first = range.map_or(u64::MAX, |(first, _)| first);
        let print = mix(&[
            &track.identity.to_le_bytes(),
            file.as_bytes(),
            &first.to_le_bytes(),
            &start.units().to_le_bytes(),
        ]);
        let ending = file
            .rsplit_once('.')
            .map(|(_, ending)| ending.to_ascii_lowercase());
        let plain = |ending: &String| {
            (1..=5).contains(&ending.len()) && ending.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        let ending = match purpose {
            _ if track.label == "film" => "part".to_owned(),
            Purpose::Key => "key".to_owned(),
            _ => ending.filter(plain).unwrap_or("bin".to_owned()),
        };
        let name = format!("{}-{:05}-{print:016x}.{ending}", track.label, track.count);
        track.count += 1;
        let weight = range.map_or(guess, |(first, last)| last - first + 1).max(1);
        let from = Resource {
            path: address,
            range,
        };
        self.jobs.push(Job {
            turn,
            weight,
            ..Job::new(name, from, purpose, track.optional)
        });
        Ok(self.jobs.len() - 1)
    }
}

/// Whether an address holds its own bytes.
fn is_inside(address: &str) -> bool {
    address
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("data:"))
}

/// The text of a document, as far as it is one.
pub(super) fn text(document: &Document) -> Result<std::borrow::Cow<'_, str>> {
    if document.body.len() > MAX_MANIFEST_BYTES {
        return Err(media("The manifest is too large."));
    }
    Ok(String::from_utf8_lossy(&document.body))
}

/// A playlist or an index to read, which a manifest refers to.
pub(super) fn job(name: &str, base: &str, what: &Resource, optional: Option<usize>) -> Result<Job> {
    let from = Resource {
        path: absolute(base, &what.path)?,
        range: what.range,
    };
    Ok(Job::read(name, from, optional))
}
