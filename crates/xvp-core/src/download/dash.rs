//! What belongs to a DASH presentation, and to Smooth Streaming, which is read as one.

use super::{
    Error, Purpose,
    plan::{self, Draft, Files, Known, Result, Track, absolute, job, media, undecodable},
};
use crate::{
    adaptive::{
        MAX_SEGMENTS, Rung,
        dash::{self, IndexBudget, IndexStep, Presentation, Rendition},
        dimensions, smooth,
    },
    captions::segment::Format,
    engine::{align_audio, keep_playable, lead_with_rich_sound},
    time::Time,
};

/// The manifest of a download, whose places are files already.
pub(in crate::download) struct Layout {
    film: Presentation,
    /// The numbers of the subtitles in every period. Images have the number zero.
    numbers: Vec<Vec<usize>>,
}

fn refused(text: &str, reason: &'static str) -> Error {
    match reason {
        dash::PROTECTED | smooth::PROTECTED => Error::Protected,
        // Without a clock, a live one often has other faults as well.
        _ if dash::is_live(text) => Error::Live,
        _ => media(reason),
    }
}

/// What the parts of a track in different periods have in common.
fn name(track: &Rendition) -> (String, String, String) {
    let language = track.language.to_ascii_lowercase();
    (track.mime.clone(), track.label.clone(), language)
}

pub(super) fn draw(known: &Known<'_>, text: &str, base: &str) -> Result<Draft> {
    let film = dash::parse_at(text, false, |_| None);
    let mut film = film.map_err(|reason| refused(text, reason))?;
    if film.refresh.is_some() {
        return Err(Error::Live);
    }
    start_at_zero(&mut film);
    let all = film
        .periods
        .iter()
        .flat_map(|p| p.video.iter().chain(&p.audio));
    let unknown = known.unknown(all.map(|r| r.mime.clone()));
    if !unknown.is_empty() {
        return Ok(Draft::Inspect(unknown));
    }
    choose(known, &mut film)?;
    let missing = read_indexes(known, &mut film, base)?;
    if !missing.is_empty() {
        return Ok(Draft::Read(missing));
    }

    let first = &film.periods[0];
    let heard: Vec<_> = first.audio.iter().map(|r| r.language.clone()).collect();
    let heard: Vec<_> = heard.iter().map(String::as_str).collect();
    let mut texts: Vec<(_, Track)> = Vec::new();
    let mut sounds = Vec::new();
    for (at, sound) in (1..).zip(&first.audio) {
        let (mime, label, language) = name(sound);
        let identity = [&*mime, &*label, &*language].map(str::as_bytes);
        let label = format!("sound{at}");
        sounds.push(Track::new(
            &label,
            &identity,
            Purpose::Media,
            None,
            sound.bandwidth,
        ));
    }
    let mut video = first.video.first().map(|video| {
        let (mime, label, rate) = (&video.mime, &video.label, video.bandwidth);
        let identity = [mime.as_bytes(), label.as_bytes(), &rate.to_le_bytes()];
        Track::new("video", &identity, Purpose::Media, None, rate)
    });
    let mut images = Track::new("preview", &[], Purpose::Preview, Some(0), 0);

    let mut files = Files::default();
    let mut numbers = Vec::new();
    for period in &mut film.periods {
        let start = period.start;
        let tracks = video.iter_mut().chain(&mut sounds);
        for (rendition, track) in period.video.iter_mut().chain(&mut period.audio).zip(tracks) {
            place(&mut files, track, base, start, rendition)?;
        }
        let mut seen = Vec::new();
        let mut stored = Vec::new();
        for mut rendition in std::mem::take(&mut period.text) {
            let own = name(&rendition);
            let wished = known.reads(&rendition.language, false, &heard);
            if !wished || Format::of(&rendition.mime).is_none() || seen.contains(&own) {
                continue;
            }
            let at = texts.iter().position(|(known, _)| *known == own);
            let at = at.unwrap_or_else(|| {
                let identity = [&*own.0, &*own.1, &*own.2].map(str::as_bytes);
                // The images are number zero.
                let label = format!("text{}", texts.len() + 1);
                let number = Some(texts.len() + 1);
                let track = Track::new(&label, &identity, Purpose::Subtitles, number, 0);
                texts.push((own.clone(), track));
                texts.len() - 1
            });
            seen.push(own);
            match place(&mut files, &mut texts[at].1, base, start, &mut rendition) {
                Ok(()) => {
                    period.text.push(rendition);
                    stored.push(at + 1);
                }
                Err(_) => files.lost.push(at + 1),
            }
        }
        numbers.push(stored);
        let mut offered = std::mem::take(&mut period.images).into_iter();
        if let Some(mut rendition) = offered.find(|images| !images.segments.is_empty()) {
            match place(&mut files, &mut images, base, start, &mut rendition) {
                Ok(()) => period.images.push(rendition),
                Err(_) => files.lost.push(0),
            }
        }
    }
    let mut layout = Layout { film, numbers };
    layout.leave_out(&files.lost);
    let layout = plan::Layout::Dash(Box::new(layout));
    Ok(Draft::Ready(files.finish(), layout))
}

/// An ended live show can have lost its first periods, and only a live one may begin later
/// than zero. So a position in the copy is less than the same one on the server.
fn start_at_zero(film: &mut Presentation) {
    let first = film.periods.first().map_or(Time::ZERO, |first| first.start);
    film.duration = film.duration.map(|end| end - first);
    for period in &mut film.periods {
        period.start -= first;
        period.end = period.end.map(|end| end - first);
        for event in &mut period.events {
            event.start -= first;
        }
    }
}

/// Leave one picture and the wished sound in every period.
fn choose(known: &Known<'_>, film: &mut Presentation) -> Result<()> {
    let plays = |format: &String| known.plays(format);
    for period in &mut film.periods {
        keep_playable(&mut period.video, plays)?;
        keep_playable(&mut period.audio, plays)?;
        lead_with_rich_sound(&mut period.audio);
    }
    let Some((first, later)) = film.periods.split_first_mut() else {
        return Err(media("The manifest has no period."));
    };
    for period in later {
        if period.video.is_empty() != first.video.is_empty() {
            return Err(media("The tracks of this film change on the way."));
        }
        align_audio(&first.audio, &mut period.audio)?;
    }
    let mut sounds = Vec::new();
    if !first.audio.is_empty() {
        let tracks = first
            .audio
            .iter()
            .map(|r| (r.language.as_str(), r.description));
        sounds = known.sounds(tracks);
    }
    let has_picture = !first.video.is_empty();
    if has_picture {
        film.align_video_ladders().map_err(media)?;
    }
    let rungs = film.periods[0].video.iter().map(|video| {
        let (width, height) = dimensions(&video.label);
        let size = video.shape.size.map(|(w, h)| (f64::from(w), f64::from(h)));
        let (width, height) = size.unwrap_or((width, height));
        let rung = Rung {
            bandwidth: video.bandwidth,
            size: if width > 0. { width * height } else { height },
            range: video.range,
            codecs: &video.mime,
        };
        (rung, height)
    });
    let best = known.picture(&rungs.collect::<Vec<_>>());
    for period in &mut film.periods {
        if has_picture {
            if best >= period.video.len() {
                return Err(undecodable(Vec::new()));
            }
            period.video.swap(0, best);
            period.video.truncate(1);
        }
        let mut audio: Vec<_> = std::mem::take(&mut period.audio)
            .into_iter()
            .map(Some)
            .collect();
        let chosen = sounds.iter().filter_map(|&at| audio.get_mut(at)?.take());
        period.audio = chosen.collect();
    }
    Ok(())
}

/// Read the indexes inside of files, as far as they are here. Gives what is missing.
fn read_indexes(known: &Known<'_>, film: &mut Presentation, base: &str) -> Result<Vec<super::Job>> {
    let mut missing = Vec::new();
    let mut budget = IndexBudget::default();
    for (number, period) in film.periods.iter_mut().enumerate() {
        for (at, rendition) in period.video.iter_mut().chain(&mut period.audio).enumerate() {
            if rendition.index_range.is_none() {
                continue;
            }
            let base = place_of(base, rendition)?;
            let mut reader = rendition
                .index_reader(MAX_SEGMENTS, &mut budget)
                .map_err(media)?;
            loop {
                let first = reader.request().range.map_or(0, |(first, _)| first);
                let name = format!("index-{number}-{at}-{first}");
                let Some(document) = known.document(&name) else {
                    missing.push(job(&name, &base, reader.request(), None)?);
                    break;
                };
                match reader.provide(&document.body, &mut budget).map_err(media)? {
                    IndexStep::More(more) => reader = *more,
                    IndexStep::Done(index) => {
                        rendition.indexed(index);
                        break;
                    }
                }
            }
        }
    }
    Ok(missing)
}

/// The address that the places of a representation start from.
fn place_of(base: &str, rendition: &Rendition) -> Result<String> {
    let mut bases = rendition.bases.iter();
    bases.try_fold(base.to_owned(), |base, next| absolute(&base, next))
}

/// Give every segment a file.
fn place(
    files: &mut Files,
    track: &mut Track,
    base: &str,
    period: Time,
    rendition: &mut Rendition,
) -> Result<()> {
    let base = place_of(base, rendition)?;
    let index = &mut rendition.segments;
    if index.is_empty() {
        return Err(media("The manifest lists no segments."));
    }
    let is_document = index.is_document();
    let mut setup = None;
    let mut all = Vec::with_capacity(index.len());
    for at in 0..index.len() {
        let segment = index.get(at).map_err(media)?;
        if at == 0
            && let Some(init) = &segment.init
        {
            let purpose = track.purpose;
            setup = Some(files.add_once(track, purpose, &base, init)?);
        }
        let start = period + segment.start;
        all.push(files.add(track, &base, &segment.media, start, segment.duration)?);
    }
    rendition.mirrors.clear();
    rendition.bases.clear();
    match all.pop() {
        Some(only) if is_document => rendition.bases.push(only.path),
        last => {
            all.extend(last);
            index.relocate(setup, all);
        }
    }
    Ok(())
}

/// How many segments each track has in every period.
fn outline(film: &Presentation) -> Vec<[Vec<usize>; 4]> {
    let periods = film.periods.iter().map(|period| {
        let sets = [&period.video, &period.audio, &period.text, &period.images];
        sets.map(|set| set.iter().map(|track| track.segments.len()).collect())
    });
    periods.collect()
}

impl Layout {
    /// Take the subtitles and images with these numbers out.
    fn leave_out(&mut self, lost: &[usize]) {
        for (period, numbers) in self.film.periods.iter_mut().zip(&mut self.numbers) {
            let mut all = numbers.iter();
            let mut is_here = |_: &Rendition| all.next().is_some_and(|at| !lost.contains(at));
            period.text.retain(&mut is_here);
            numbers.retain(|at| !lost.contains(at));
            if lost.contains(&0) {
                period.images.clear();
            }
        }
    }

    pub fn check(&self) -> Result<()> {
        let copy = dash::parse_at(&self.film.text(), false, |_| None).map_err(media)?;
        // Subtitles that go over a limit disappear without a word.
        if outline(&copy) == outline(&self.film) {
            Ok(())
        } else {
            Err(media(plan::TOO_LONG))
        }
    }

    pub fn manifests(mut self, lost: &[usize]) -> Vec<(String, String)> {
        self.leave_out(lost);
        vec![("manifest.mpd".to_owned(), self.film.text())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_would_lose_subtitles_is_refused() {
        let text = r#"<MPD mediaPresentationDuration="PT4S"><Period>
<AdaptationSet mimeType="video/mp4" codecs="avc1.42c01e"><Representation id="v">
<SegmentList duration="2"><SegmentURL media="a"/><SegmentURL media="b"/></SegmentList></Representation></AdaptationSet>
<AdaptationSet mimeType="text/vtt"><Representation id="t"><BaseURL>words.vtt</BaseURL>
</Representation></AdaptationSet></Period></MPD>"#;
        let film = dash::parse_at(text, false, |_| None).unwrap();
        let numbers = vec![vec![1]];
        let mut layout = Layout { film, numbers };
        assert_eq!(layout.check(), Ok(()));
        layout.film.periods[0].text[0].mime = "text/unknown".to_owned();
        assert_eq!(layout.check(), Err(media(plan::TOO_LONG)));
    }
}
