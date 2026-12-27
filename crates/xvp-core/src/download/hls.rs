//! What belongs to an HLS stream.

use super::{
    Error, Purpose,
    plan::{self, Draft, Files, Known, Result, Track, job, media, undecodable},
};
use crate::{
    adaptive::{
        Resource, Rung,
        hls::{self, Encryption, Manifest, Preview, SessionData, Variables, Variant, Window},
    },
    engine::format_of,
    time::Time,
};
use std::sync::Arc;

/// What to guess for sound, because a master does not say.
const SOUND: u64 = 128_000;

/// A playlist, and what it is for.
struct List {
    label: String,
    /// What the master says about the track, without an address.
    identity: String,
    purpose: Purpose,
    optional: Option<usize>,
    rate: u64,
}

/// What a player starts with.
struct Master {
    variant: Variant,
    start: Option<Time>,
    images: Option<Preview>,
    data: Vec<SessionData>,
}

/// The playlists of a download, whose places are files already.
pub(in crate::download) struct Layout {
    master: Option<Master>,
    /// Each with its name, and its number if a player can do without it.
    lists: Vec<(String, Option<usize>, Window)>,
}

fn refused(reason: &'static str) -> Error {
    if reason == hls::PROTECTED {
        Error::Protected
    } else {
        media(reason)
    }
}

/// The name of a playlist on the disk. Plain names such as `video.m3u8` are those of many
/// sources, and the address of the source leads to the master.
fn file(label: &str) -> String {
    format!("{label}.xvp.m3u8")
}

pub(super) fn draw(known: &Known<'_>, text: &str, base: &str) -> Result<Draft> {
    let (text, variables) = hls::substitute(text, base, &Variables::new()).map_err(media)?;
    let video = |rate, identity| List {
        label: "video".to_owned(),
        identity,
        purpose: Purpose::Media,
        optional: None,
        rate,
    };
    let (variants, extras) = match hls::parse_with_keys(&text, false).map_err(refused)? {
        Manifest::Master(variants, extras) => (variants, extras),
        Manifest::Media(window) => {
            let list = video(0, String::new());
            return store(None, vec![(list, base.to_owned(), check(window)?)]);
        }
    };
    let unknown = known.unknown(variants.iter().map(format_of));
    if !unknown.is_empty() {
        return Ok(Draft::Inspect(unknown));
    }
    let mut variant = choose(known, variants)?;
    let formats = format!("{} {}", variant.codecs, variant.resolution);
    let mut lists = vec![(
        video(
            variant.bandwidth,
            format!("{} {formats}", variant.bandwidth),
        ),
        variant.playlist.clone(),
    )];

    let mut audio = Arc::unwrap_or_clone(std::mem::take(&mut variant.audio));
    let tracks = audio.iter().map(|a| (a.language.as_str(), a.description));
    let sounds = if audio.is_empty() {
        Vec::new()
    } else {
        known.sounds(tracks)
    };
    audio = sounds.iter().map(|&at| audio[at].clone()).collect();
    // From here on a track names its file, and the list says where to load it from.
    for (at, track) in (1..).zip(&mut audio) {
        // Sound inside the video comes with it.
        let Some(playlist) = &mut track.playlist else {
            continue;
        };
        let list = List {
            label: format!("sound{at}"),
            identity: format!("{} {} {}", track.language, track.description, track.label),
            purpose: Purpose::Media,
            optional: None,
            rate: SOUND,
        };
        let from = std::mem::replace(playlist, beside(&list.label));
        lists.push((list, from));
    }

    let heard: Vec<_> = audio.iter().map(|audio| audio.language.as_str()).collect();
    let mut subtitles = Arc::unwrap_or_clone(std::mem::take(&mut variant.subtitles));
    subtitles.retain(|track| known.reads(&track.language, track.forced, &heard));
    // Any key frame is near on a disk, so only images are worth more than the video.
    let images = extras.previews.into_iter().filter(|preview| preview.images);
    let mut images = images.min_by_key(|preview| preview.bandwidth);
    for (at, track) in subtitles.iter_mut().enumerate() {
        let list = List {
            label: format!("text{}", at + 1),
            identity: format!("{} {} {}", track.language, track.forced, track.label),
            purpose: Purpose::Subtitles,
            optional: Some(at),
            rate: 0,
        };
        let from = std::mem::replace(&mut track.playlist, beside(&list.label));
        lists.push((list, from));
    }
    if let Some(images) = &mut images {
        let list = List {
            label: "preview".to_owned(),
            identity: String::new(),
            purpose: Purpose::Preview,
            optional: Some(subtitles.len()),
            rate: images.bandwidth,
        };
        let from = std::mem::replace(&mut images.playlist, beside(&list.label));
        lists.push((list, from));
    }

    let mut missing = Vec::new();
    let mut read = Vec::new();
    for (list, playlist) in lists {
        if known.is_lost(&list.label) {
            continue;
        }
        let Some(document) = known.document(&list.label) else {
            match job(&list.label, base, &playlist, list.optional) {
                Ok(job) => missing.push(job),
                Err(error) if list.optional.is_none() => return Err(error),
                Err(_) => {}
            }
            continue;
        };
        let window = plan::text(document).and_then(|text| {
            let read = hls::substitute(&text, &document.address, &variables);
            match hls::parse_with_keys(&read.map_err(media)?.0, false).map_err(refused)? {
                Manifest::Media(window) => check(window),
                Manifest::Master(..) => Err(media("Nested HLS master playlist.")),
            }
        });
        match window {
            Ok(window) => read.push((list, document.address.clone(), window)),
            Err(error) if list.optional.is_none() => return Err(error),
            Err(_) => {}
        }
    }
    if !missing.is_empty() {
        return Ok(Draft::Read(missing));
    }
    variant.playlist.path = file("video");
    variant.audio = Arc::new(audio);
    variant.subtitles = Arc::new(subtitles);
    let master = Master {
        variant,
        start: extras.start,
        images,
        data: extras.data,
    };
    store(Some(master), read)
}

fn beside(label: &str) -> Resource {
    Resource {
        path: file(label),
        range: None,
    }
}

/// Refuse a playlist that goes on.
fn check(window: Window) -> Result<Window> {
    if window.refresh.is_some() {
        return Err(Error::Live);
    }
    Ok(window)
}

/// The best quality that the device plays and that is not larger than wished.
fn choose(known: &Known<'_>, mut variants: Vec<Variant>) -> Result<Variant> {
    let plays = |variant: &Variant| {
        let format = format_of(variant);
        format.is_empty() || known.plays(&format)
    };
    if !variants.iter().any(plays) {
        let mut formats: Vec<_> = variants.iter().map(format_of).collect();
        formats.dedup();
        return Err(undecodable(formats));
    }
    variants.retain(plays);
    // One without a picture serves audio players.
    let picture = |v: &Variant| {
        !v.resolution.is_empty()
            || v.codecs.is_empty()
            || v.codecs.split(',').any(|codec| !hls::sound_only(codec))
    };
    if variants.iter().any(picture) {
        variants.retain(picture);
    }
    let rungs = variants.iter().map(|variant| {
        let size = variant.shape.size.unwrap_or_default();
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let rung = Rung {
            bandwidth: variant.bandwidth,
            size: width * height,
            range: variant.formats.video_range,
            codecs: &variant.codecs,
        };
        (rung, height)
    });
    let best = known.picture(&rungs.collect::<Vec<_>>());
    Ok(variants.swap_remove(best))
}

/// Give every place in the playlists a file.
fn store(master: Option<Master>, all: Vec<(List, String, Window)>) -> Result<Draft> {
    let mut files = Files::default();
    let mut lists = Vec::new();
    for (list, base, mut window) in all {
        let is_text = list.purpose == Purpose::Subtitles;
        if is_text && window.segments.iter().any(|s| s.encryption.is_some()) {
            // No player opens those.
            continue;
        }
        let identity = [list.identity.as_bytes()];
        let mut track = Track::new(
            &list.label,
            &identity,
            list.purpose,
            list.optional,
            list.rate,
        );
        match place(&mut files, &mut track, &base, &mut window) {
            Ok(()) => lists.push((file(&list.label), list.optional, window)),
            Err(error) if list.optional.is_none() => return Err(error),
            Err(_) => files.lost.extend(list.optional),
        }
    }
    let layout = plan::Layout::Hls(Box::new(Layout { master, lists }));
    Ok(Draft::Ready(files.finish(), layout))
}

fn place(files: &mut Files, track: &mut Track, base: &str, window: &mut Window) -> Result<()> {
    // Ads bring addresses of their own, and there is nobody to ask for them.
    window
        .ranges
        .retain(|range| range.fields().all(|(name, _)| !name.starts_with("X-ASSET")));
    let setups = track.purpose;
    let lock =
        |files: &mut Files, track: &mut Track, lock: &mut Option<Arc<Encryption>>, number| {
            if let Some(encryption) = lock {
                // The number of a segment can change with the parts that it came in.
                let iv = encryption.iv.unwrap_or(u128::from(number));
                let key = files.add_once(track, Purpose::Key, base, &encryption.key)?;
                *lock = Some(Arc::new(Encryption { key, iv: Some(iv) }));
            }
            Ok::<_, Error>(())
        };
    // Where the last setup lies, and what it was called.
    let mut last: Option<(Setup, Setup)> = None;
    for segment in &mut window.segments {
        lock(files, track, &mut segment.encryption, segment.number)?;
        let setup = (segment.init.take(), segment.init_encryption.take());
        if last.as_ref().is_none_or(|(known, _)| *known != setup) {
            let (init, mut key) = setup.clone();
            lock(files, track, &mut key, segment.number)?;
            let init = match init {
                Some(init) => Some(Arc::new(files.add_once(track, setups, base, &init)?)),
                None => None,
            };
            last = Some((setup, (init, key)));
        }
        if let Some((_, (init, key))) = &last {
            segment.init.clone_from(init);
            segment.init_encryption.clone_from(key);
        }
        let (start, length) = (segment.start, segment.duration);
        segment.media = files.add(track, base, &segment.media, start, length)?;
    }
    Ok(())
}

type Setup = (Option<Arc<Resource>>, Option<Arc<Encryption>>);

impl Layout {
    /// The master says less than the one that was read, so only the playlists can be too
    /// long: every place has a longer name, and every key a number.
    pub fn check(&self) -> Result<()> {
        for (_, _, window) in &self.lists {
            let copy = hls::parse_with_keys(&window.text(), false).map_err(refused)?;
            let sizes = |window: &Window| (window.segments.len(), window.gaps.len());
            if !matches!(copy, Manifest::Media(copy) if sizes(&copy) == sizes(window)) {
                return Err(media(plan::TOO_LONG));
            }
        }
        Ok(())
    }

    pub fn manifests(self, lost: &[usize]) -> Vec<(String, String)> {
        let there = |optional: &Option<usize>| optional.is_none_or(|at| !lost.contains(&at));
        let lists = self
            .lists
            .into_iter()
            .filter(|(_, optional, _)| there(optional));
        let mut all: Vec<_> = lists
            .map(|(name, _, window)| (name, window.text()))
            .collect();
        if let Some(Master {
            mut variant,
            start,
            images,
            data,
        }) = self.master
        {
            let is_here = |list: &Resource| all.iter().any(|(name, _)| *name == list.path);
            Arc::make_mut(&mut variant.subtitles).retain(|track| is_here(&track.playlist));
            let images = images.filter(|images| is_here(&images.playlist));
            let text = hls::master(&variant, start, images.as_ref(), &data);
            all.insert(0, (file("master"), text));
        }
        all
    }
}
