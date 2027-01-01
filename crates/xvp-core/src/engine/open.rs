//! Turn a manifest into the tracks and qualities that this device can play.

use super::{
    Error, Inside, Making, Message, Missing, Preferences, Quality, Subtitle, Track,
    list::{List, Part, Playlist, Rendition},
    missing, preview,
    routes::Route,
    text::{self, Source},
};
use crate::{
    adaptive::{Shape, dash, hls, preferred_audio_track},
    address,
    captions::segment::Format,
    order::sort_by_key,
    time::Time,
};
use std::{sync::Arc, time::Duration};

type Lanes = Vec<(Track, Vec<Rendition>)>;

const CHANGES: &str = "DASH whose tracks change on the way";

/// A manifest that was read, before it is known what the device decodes.
pub(super) enum Offer {
    Dash {
        manifest: Box<dash::Presentation>,
        base: String,
    },
    Hls {
        variants: Vec<hls::Variant>,
        variables: Arc<hls::Variables>,
        base: String,
        /// Playlists that hold only pictures.
        previews: Vec<hls::Preview>,
    },
}

/// What a DASH manifest says about the whole stream. Times are on its own clock.
pub(super) struct Service {
    /// Where it starts. Live media from before joining lies before that.
    pub earliest: Time,
    pub length: Option<Time>,
    pub window: Option<(Time, Time)>,
    pub refresh: Option<Duration>,
    /// Stay this far from the end.
    pub delay: Time,
    /// The least distance at which the next batch of media still comes in time.
    pub least: Time,
    pub location: Option<String>,
    /// The date at its time zero.
    pub began: Option<Time>,
}

pub(super) fn absolute(base: &str, reference: &str) -> Result<String, Error> {
    let address = address::follow(base, reference);
    address.ok_or(Error::Media("Invalid media address."))
}

impl Offer {
    /// Every format in it, once.
    pub fn formats(&self) -> Vec<String> {
        let mut formats = Vec::new();
        let mut add = |mime: String| {
            if !mime.is_empty() && !formats.contains(&mime) {
                formats.push(mime);
            }
        };
        match self {
            Self::Dash { manifest, .. } => {
                for period in &manifest.periods {
                    let all = period
                        .video
                        .iter()
                        .chain(&period.audio)
                        .chain(&period.trick);
                    all.for_each(|r| add(r.mime.clone()));
                }
            }
            Self::Hls { variants, .. } => variants.iter().for_each(|v| add(mime(v))),
        }
        formats
    }

    /// The tracks and their qualities. The picture comes first, because it
    /// measures the connection. Playback calls the time `origin` zero.
    pub fn lanes(
        self,
        origin: Time,
        plays: impl Fn(&String) -> bool,
        preferences: &Preferences,
    ) -> Result<Lanes, Error> {
        // A quality that does not say what it costs cannot keep to a limit.
        let limit = preferences.max_bitrate;
        let permits = |rate: u64| limit.is_none_or(|most| rate > 0 && rate <= most);
        match self {
            Self::Dash { manifest, base } => dash_lanes(*manifest, &base, origin, plays, permits),
            Self::Hls {
                variants,
                variables,
                base,
                ..
            } => {
                let open =
                    |address| Playlist::new(address, Arc::clone(&variables), preferences.licences);
                hls_lanes(variants, open, &base, plays, permits, preferences)
            }
        }
    }

    /// What the manifest announces. Playlists do that with dates, which only their
    /// segments place on the timeline.
    pub fn messages(&mut self, origin: Time) -> impl Iterator<Item = Message> {
        let periods = match self {
            Self::Dash { manifest, .. } => manifest.periods.as_mut_slice(),
            Self::Hls { .. } => &mut [],
        };
        let events = periods
            .iter_mut()
            .flat_map(|p| std::mem::take(&mut p.events));
        events.map(move |mut event| {
            event.start -= origin;
            event
        })
    }

    /// The subtitles beside the picture and those inside it. Take them before the
    /// tracks. One that cannot be loaded is no reason to refuse the rest.
    pub fn subtitles(&mut self, origin: Time) -> Vec<text::Track> {
        match self {
            Self::Dash { manifest, base } => dash_subtitles(&mut manifest.periods, base, origin),
            Self::Hls {
                variants,
                variables,
                base,
                ..
            } => {
                let open = |address| Playlist::new(address, Arc::clone(variables), false);
                hls_subtitles(variants, open, base)
            }
        }
    }

    /// The cheapest source of pictures for the timeline: grids of images, then
    /// key frames, then the lowest quality. Take it before the tracks.
    pub fn previews(
        &mut self,
        origin: Time,
        plays: impl Fn(&String) -> bool,
    ) -> Option<preview::Source> {
        match self {
            Self::Dash { manifest, base } => {
                let mut tiles = Vec::new();
                let mut parts = Vec::new();
                for period in &mut manifest.periods {
                    let mut images = std::mem::take(&mut period.images).into_iter();
                    let images = images.find(|images| !images.segments.is_empty());
                    let mut trick = std::mem::take(&mut period.trick).into_iter();
                    let video = || trick.find(|r| plays(&r.mime));
                    let Some(picture) = images.or_else(video) else {
                        continue;
                    };
                    let mut bases = picture.bases.iter();
                    let Some(base) =
                        bases.try_fold(base.clone(), |base, next| address::follow(&base, next))
                    else {
                        continue;
                    };
                    tiles.push(picture.tiles);
                    parts.push(Part {
                        start: period.start - origin,
                        mime: picture.mime,
                        list: List::Dash {
                            base,
                            index: Box::new(picture.segments),
                            unread: None,
                            open: false,
                            growing: false,
                        },
                    });
                }
                // Sound alone has nothing to show.
                if parts.is_empty() && manifest.periods.iter().all(|p| p.video.is_empty()) {
                    return None;
                }
                Some(preview::Source {
                    images: false,
                    media: Rendition {
                        quality: Quality::default(),
                        parts,
                        routes: Vec::new(),
                        route: 0,
                        absent: Vec::new(),
                    },
                    single: false,
                    tiles,
                })
            }
            Self::Hls {
                variants,
                variables,
                base,
                previews,
            } => {
                let playable = |codecs: &str| {
                    let family = |codecs: &str| codecs.split('.').next().map(str::to_owned);
                    let known = |v: &hls::Variant| {
                        let mut all = v.codecs.split(',').map(str::trim);
                        plays(&mime(v)) && all.any(|codec| family(codec) == family(codecs))
                    };
                    codecs.is_empty() || variants.iter().any(known)
                };
                let listed = previews.iter().filter(|p| p.images || playable(&p.codecs));
                let listed = listed.min_by_key(|p| (!p.images, p.bandwidth));
                let shown = |v: &&hls::Variant| !v.resolution.is_empty() || v.codecs.is_empty();
                let lowest = || {
                    let known = |v: &&hls::Variant| mime(v).is_empty() || plays(&mime(v));
                    let variants = variants.iter().filter(shown).filter(known);
                    variants.min_by_key(|v| v.bandwidth)
                };
                let mut routes = Vec::new();
                let address = match listed {
                    Some(listed) => address::follow(base, &listed.playlist.path)?,
                    None => {
                        let lowest = lowest()?;
                        for twin in variants.iter().filter(|v| is_twin(v, lowest)) {
                            let address = address::follow(base, &twin.playlist.path)?;
                            routes.extend(spare(&routes, &twin.pathway, address));
                        }
                        routes.first()?.addresses.first()?.clone()
                    }
                };
                let list = Playlist::new(address, Arc::clone(variables), false);
                Some(preview::Source {
                    media: hls_rendition(list, Quality::default(), routes),
                    images: listed.is_some_and(|listed| listed.images),
                    single: listed.is_some(),
                    tiles: Vec::new(),
                })
            }
        }
    }

    pub fn service(&self) -> Option<Service> {
        let Self::Dash { manifest, .. } = self else {
            return None;
        };
        let last = manifest.periods.last()?;
        let ends = |p: &dash::Period| {
            let tracks = p.video.first().into_iter().chain(p.audio.first());
            tracks.map(|r| p.start + r.segments.end()).min()
        };
        let starts = |p: &dash::Period| {
            let tracks = p.video.first().into_iter().chain(p.audio.first());
            let starts = tracks.map(|r| p.start + r.segments.start(0).unwrap_or_default());
            starts.max()
        };
        let opening = manifest.periods.first()?;
        let first = starts(opening).unwrap_or_default().max(Time::ZERO);
        let window = manifest.window.map(|w| {
            let end = ends(last).unwrap_or(w.end).min(w.end);
            (w.start.max(first), end)
        });
        let batch = manifest
            .refresh
            .and_then(|refresh| batch_offset(&manifest.periods, manifest.delay, refresh));
        Some(Service {
            earliest: window.map_or(opening.start, |(start, _)| start),
            length: manifest.duration,
            window,
            refresh: manifest.refresh,
            delay: manifest.delay.max(batch.unwrap_or_default()),
            least: batch.unwrap_or_default(),
            location: manifest.location.clone(),
            began: manifest.began,
        })
    }
}

/// Some live services publish whole short periods in batches. Joining inside the
/// newest one can drain the buffer before the next manifest arrives.
fn batch_offset(periods: &[dash::Period], suggested: Time, refresh: Duration) -> Option<Time> {
    let [.., previous, last] = periods else {
        return None;
    };
    let batch = last.start - previous.start;
    // Limit extra latency to short, contiguous periods of equal length.
    let equal = |p: &dash::Period| {
        let first = p.video.first().or(p.audio.first());
        first.is_some_and(|r| r.segments.end().is_near(batch, Time::from_millis(10)))
    };
    (batch <= suggested + suggested && equal(previous) && equal(last))
        .then(|| batch + Time::from(refresh).min(batch))
}

/// The only quality of an HLS playlist that was opened without a master.
pub(super) fn single(list: Playlist) -> Lanes {
    vec![(
        Track::Video,
        vec![hls_rendition(list, Quality::default(), Vec::new())],
    )]
}

/// Whether two variants are the same quality at different addresses.
fn is_twin(one: &hls::Variant, other: &hls::Variant) -> bool {
    (one.bandwidth, &one.resolution, &one.formats)
        == (other.bandwidth, &other.resolution, &other.formats)
}

/// One more address for a quality, in case the others fail. None if it is known.
fn spare(known: &[Route], pathway: &str, address: String) -> Option<Route> {
    if known.iter().any(|route| route.addresses[0] == address) {
        return None;
    }
    let named = known.iter().map(|route| route.pathway.split('\n').next());
    let pathway = match named.filter(|name| *name == Some(pathway)).count() {
        0 => pathway.to_owned(),
        n => format!("{pathway}\n{n}"),
    };
    let addresses = vec![address];
    Some(Route { pathway, addresses })
}

/// The pictures of such a playlist are all that its timeline can show.
pub(super) fn alone(address: String) -> preview::Source {
    let list = Playlist::new(address, Arc::default(), false);
    preview::Source {
        media: hls_rendition(list, Quality::default(), Vec::new()),
        images: false,
        single: false,
        tiles: Vec::new(),
    }
}

fn hls_rendition(list: Playlist, quality: Quality, routes: Vec<Route>) -> Rendition {
    Rendition {
        routes,
        route: 0,
        absent: Vec::new(),
        parts: vec![Part {
            start: Time::ZERO,
            mime: quality.mime.clone(),
            list: List::Hls(Box::new(list)),
        }],
        quality,
    }
}

/// The format of an HLS variant. The engine reads text itself, so a text codec
/// is not a reason to refuse one.
pub(crate) fn mime(variant: &hls::Variant) -> String {
    let text = |codec: &&str| !matches!(codec.split('.').next(), Some("" | "wvtt" | "stpp") | None);
    let codecs: Vec<_> = variant
        .codecs
        .split(',')
        .map(str::trim)
        .filter(text)
        .collect();
    if codecs.is_empty() {
        return String::new();
    }
    format!("video/mp4; codecs=\"{}\"", codecs.join(","))
}

/// What the variants of a stream call their captions inside the picture. Many
/// share one group.
fn groups(variants: &[hls::Variant]) -> Vec<Arc<Vec<hls::ClosedCaption>>> {
    let mut groups = Vec::new();
    for captions in variants.iter().map(|variant| &variant.captions) {
        if !captions.is_empty() && !groups.contains(captions) {
            groups.push(Arc::clone(captions));
        }
    }
    groups
}

fn hls_subtitles(
    variants: &[hls::Variant],
    open: impl Fn(String) -> Playlist,
    base: &str,
) -> Vec<text::Track> {
    let mut tracks: Vec<text::Track> = Vec::new();
    for variant in variants {
        let codecs = || variant.codecs.split(',').map(str::trim);
        let has = |name| codecs().any(|codec| codec.split('.').next() == Some(name));
        let codec = if has("stpp") && !has("wvtt") {
            Format::Stpp
        } else {
            Format::WebVtt
        };
        for option in variant.subtitles.iter() {
            // Variants repeat what they share. The first address counts.
            let same = |track: &text::Track| {
                let info = &track.info;
                (&info.label, info.forced, info.making)
                    == (&option.label, option.forced, option.making)
                    && info.language.eq_ignore_ascii_case(&option.language)
            };
            let Ok(address) = absolute(base, &option.playlist.path) else {
                continue;
            };
            let route = Route {
                pathway: variant.pathway.clone(),
                addresses: vec![address.clone()],
            };
            if let Some(known) = tracks.iter_mut().find(|track| same(track)) {
                // Other servers can have the same.
                let routes = known.source.as_mut().map(|source| &mut source.media.routes);
                if let Some(routes) = routes
                    && routes.iter().all(|r| r.pathway != route.pathway)
                {
                    routes.push(route);
                }
                continue;
            }
            tracks.push(text::Track {
                info: Subtitle {
                    label: option.label.clone(),
                    language: option.language.clone(),
                    codec: codec.name(),
                    forced: option.forced,
                    making: option.making,
                    captions: false,
                    inside: None,
                },
                source: Some(Source {
                    format: Format::Hls,
                    media: hls_rendition(open(address), Quality::default(), vec![route]),
                    ends: vec![Time::MAX],
                }),
            });
        }
    }
    add_services(&mut tracks, groups(variants));
    tracks
}

fn add_services(tracks: &mut Vec<text::Track>, groups: Vec<Arc<Vec<hls::ClosedCaption>>>) {
    for (group, captions) in groups.into_iter().enumerate() {
        tracks.extend(captions.iter().map(|caption| text::Track {
            info: Subtitle {
                label: caption.label.clone(),
                language: caption.language.clone(),
                codec: caption.service.codec(),
                forced: false,
                making: Making::default(),
                captions: true,
                inside: Some(Inside {
                    group,
                    service: caption.service,
                }),
            },
            source: None,
        }));
    }
}

fn dash_groups(periods: &[dash::Period]) -> Vec<Arc<Vec<hls::ClosedCaption>>> {
    let mut groups = Vec::new();
    for version in periods.first().into_iter().flat_map(|p| &p.video) {
        if !version.captions.is_empty() && !groups.contains(&version.captions) {
            groups.push(Arc::clone(&version.captions));
        }
    }
    groups
}

fn dash_subtitles(periods: &mut [dash::Period], base: &str, origin: Time) -> Vec<text::Track> {
    let mut tracks: Vec<text::Track> = Vec::new();
    for at in 0..periods.len() {
        let next = periods.get(at + 1).map(|period| period.start);
        let period = &mut periods[at];
        let end = next.or(period.end).map_or(Time::MAX, |end| end - origin);
        let start = period.start - origin;
        for version in std::mem::take(&mut period.text) {
            let resolved = dash_routes(base, &version);
            let (Some(format), Ok((address, routes))) = (Format::of(&version.mime), resolved)
            else {
                continue;
            };
            if version.segments.is_empty() {
                continue;
            }
            let mut part = Part {
                start,
                mime: version.mime,
                list: List::Dash {
                    base: address,
                    index: Box::new(version.segments),
                    unread: None,
                    open: false,
                    growing: false,
                },
            };
            // A period can repeat a name, so each one counts once in it.
            let mut sources = tracks.iter_mut().filter_map(|track| {
                let same = track.info.codec == format.name()
                    && track.info.label == version.label
                    && track.info.language.eq_ignore_ascii_case(&version.language);
                let source = track.source.as_mut().filter(|_| same)?;
                let last = source.media.parts.last();
                last.is_some_and(|part| part.start < start)
                    .then_some(source)
            });
            if let Some(source) = sources.next() {
                extend_routes(&mut source.media.routes, &routes);
                // The next period can list the same servers in another order.
                if let List::Dash { base, .. } = &mut part.list {
                    base.clone_from(&source.media.routes[0].addresses[source.media.parts.len()]);
                }
                source.media.parts.push(part);
                source.ends.push(end);
                continue;
            }
            tracks.push(text::Track {
                info: Subtitle {
                    label: version.label,
                    language: version.language,
                    codec: format.name(),
                    forced: false,
                    making: Making::default(),
                    captions: false,
                    inside: None,
                },
                source: Some(Source {
                    format,
                    media: Rendition {
                        quality: Quality::default(),
                        parts: vec![part],
                        routes,
                        route: 0,
                        absent: Vec::new(),
                    },
                    ends: vec![end],
                }),
            });
        }
    }
    add_services(&mut tracks, dash_groups(periods));
    tracks
}

fn hls_lanes(
    mut variants: Vec<hls::Variant>,
    open: impl Fn(String) -> Playlist,
    base: &str,
    plays: impl Fn(&String) -> bool,
    permits: impl Fn(u64) -> bool,
    preferences: &Preferences,
) -> Result<Lanes, Error> {
    let groups = groups(&variants);
    variants.retain(|v| permits(v.bandwidth));
    if variants.is_empty() {
        return Err(Error::Unsupported(Missing::Quality));
    }
    let known = |mime: &String| mime.is_empty() || plays(mime);
    if !variants.iter().any(|v| known(&mime(v))) {
        let mut formats: Vec<_> = variants.iter().map(mime).collect();
        formats.dedup();
        return Err(Error::Unsupported(Missing::Decoder(formats)));
    }
    variants.retain(|v| known(&mime(v)));
    // Sound-only variants serve audio players. Beside a picture they would
    // become its lowest quality.
    let picture = |v: &hls::Variant| {
        !v.resolution.is_empty()
            || v.codecs.is_empty()
            || v.codecs.split(',').any(|codec| !hls::sound_only(codec))
    };
    if variants.iter().any(picture) {
        variants.retain(picture);
    }
    let audio = hls::sound_group(variants.iter());
    let tracks = audio.iter().map(|a| (a.language.as_str(), a.description));
    let (language, description) = (&preferences.language, preferences.description);
    let first = audio.get(preferred_audio_track(tracks, language, description));
    // Sound inside the video cannot change places with sound beside it, so the viewer gets
    // the kind that has the best match.
    let is_inside = first.is_none_or(|a| a.playlist.is_none());
    let has_inside = |v: &hls::Variant| {
        v.audio.is_empty() || v.audio.iter().any(|option| option.playlist.is_none())
    };
    variants.retain(|v| {
        if is_inside {
            has_inside(v)
        } else {
            !v.audio.is_empty()
        }
    });
    // How close each group of sound is to the one that plays. Of equals, the later one wins.
    let chosen: Vec<_> = variants.iter().filter(|v| v.audio == audio).collect();
    let mut ranks: Vec<(&Arc<Vec<hls::Audio>>, [usize; 3])> = Vec::new();
    for (at, v) in variants.iter().enumerate() {
        let distance = match chosen.iter().any(|other| is_twin(other, v)) {
            true => 0,
            false if chosen.iter().any(|other| other.formats == v.formats) => 1,
            false => 2,
        };
        match ranks.iter_mut().find(|(group, _)| **group == v.audio) {
            Some((_, [near, far, _])) => {
                (*near, *far) = (distance.min(*near), distance.max(*far));
            }
            None => ranks.push((&v.audio, [distance, distance, at])),
        }
    }
    let mut entries = Vec::new();
    for variant in &variants {
        let rank = ranks.iter().find(|(group, _)| **group == variant.audio);
        let [near, far, at] = rank.map_or([0; 3], |(_, rank)| *rank);
        let rank = ((near * 3 + far) * variants.len()).saturating_sub(at);
        entries.push((rank, absolute(base, &variant.playlist.path)?, variant));
    }
    let mut offered: Vec<(&hls::Variant, Vec<Route>)> = Vec::new();
    for entry in &entries {
        // An address is one quality, with the bitrate of its closest sound.
        let (_, address, variant) = entry;
        let same = entries.iter().filter(|(_, other, _)| other == address);
        let best = same.min_by_key(|(rank, ..)| *rank);
        if !best.is_some_and(|best| std::ptr::eq(best, entry)) {
            continue;
        }
        let twin = offered.iter_mut().find(|(v, _)| is_twin(v, variant));
        let known = twin.as_ref().map_or(&[][..], |(_, routes)| routes);
        let route = spare(known, &variant.pathway, address.clone());
        match twin {
            Some((_, routes)) => routes.extend(route),
            None => offered.push((variant, route.into_iter().collect())),
        }
    }
    // The sound that plays comes first. Another one only fills in for servers without it.
    entries.reverse();
    sort_by_key(&mut entries, |(rank, ..)| *rank as u64);
    let sounds = entries.iter().map(|(_, address, variant)| {
        // Two servers can share a video but not the sound.
        let own = |route: &&Route| {
            route.addresses[0] == *address
                && route.pathway.split('\n').next() == Some(&variant.pathway)
        };
        let route = offered.iter().flat_map(|(_, routes)| routes).find(own);
        let pathway = route.map_or(&variant.pathway, |route| &route.pathway);
        (pathway, &variant.audio)
    });
    let sounds: Vec<_> = sounds.collect();
    let rendition = |quality, routes: Vec<Route>| {
        let first = routes.first().and_then(|route| route.addresses.first());
        let address = first.cloned().unwrap_or_default();
        hls_rendition(open(address), quality, routes)
    };
    let video = offered.iter().map(|(variant, routes)| {
        let quality = Quality {
            bandwidth: variant.bandwidth,
            mime: mime(variant),
            label: variant.resolution.clone(),
            formats: variant.formats.clone(),
            shape: variant.shape,
            captions: groups.iter().position(|group| *group == variant.captions),
            ..Quality::default()
        };
        rendition(quality, routes.clone())
    });
    let mut lanes = vec![(Track::Video, video.collect())];
    if !is_inside {
        let beside = audio.iter().filter(|option| option.playlist.is_some());
        let sound = beside.map(|option| {
            let quality = Quality {
                label: option.label.clone(),
                language: option.language.clone(),
                description: option.description,
                making: option.making,
                shape: Shape {
                    channels: option.channels,
                    ..Shape::default()
                },
                ..Quality::default()
            };
            let mut routes: Vec<Route> = Vec::new();
            for (pathway, group) in &sounds {
                let mut twins = group.iter().filter(|a| {
                    (&a.label, &a.language, a.description)
                        == (&option.label, &option.language, option.description)
                });
                if let Some(twin) = twins.find_map(|twin| twin.playlist.as_ref())
                    && routes.iter().all(|route| route.pathway != **pathway)
                {
                    routes.push(Route {
                        pathway: (*pathway).clone(),
                        addresses: vec![absolute(base, &twin.path)?],
                    });
                }
            }
            // Picture and sound prefer the same servers.
            let heard = |(v, _): &&(&hls::Variant, _)| chosen.iter().any(|c| is_twin(c, v));
            let order = offered
                .iter()
                .find(heard)
                .map_or(&[][..], |(_, routes)| routes);
            let order = |route: &Route| order.iter().position(|r| r.pathway == route.pathway);
            sort_by_key(&mut routes, |route| {
                order(route).map_or(u64::MAX, |at| at as u64)
            });
            Ok::<_, Error>(rendition(quality, routes))
        });
        lanes.push((Track::Audio, sound.collect::<Result<_, _>>()?));
    }
    Ok(lanes)
}

fn dash_lanes(
    mut manifest: dash::Presentation,
    base: &str,
    origin: Time,
    plays: impl Fn(&String) -> bool,
    permits: impl Fn(u64) -> bool,
) -> Result<Lanes, Error> {
    let services = dash_groups(&manifest.periods);
    for period in &mut manifest.periods {
        let pictures = !period.video.is_empty();
        period.video.retain(|r| permits(r.bandwidth));
        if pictures && period.video.is_empty() {
            return Err(Error::Unsupported(Missing::Quality));
        }
        keep_playable(&mut period.video, &plays)?;
        keep_playable(&mut period.audio, &plays)?;
        lead_with_rich_sound(&mut period.audio);
    }
    let first = manifest.periods.first();
    let first = first.ok_or(Error::Media("The manifest has no period."))?;
    let has = (!first.video.is_empty(), !first.audio.is_empty());
    let same = |p: &dash::Period| (!p.video.is_empty(), !p.audio.is_empty()) == has;
    if !manifest.periods.iter().all(same) {
        return Err(missing(CHANGES));
    }
    let open = manifest.refresh.is_some();
    let mut lanes = Lanes::new();
    if has.0 {
        manifest.align_video_ladders().map_err(Error::Media)?;
        let video = &manifest.periods[0].video;
        let mut order: Vec<_> = (0..video.len()).collect();
        sort_by_key(&mut order, |&at| video[at].bandwidth);
        let renditions = order.into_iter().map(|index| {
            let captions = &manifest.periods[0].video[index].captions;
            let group = services.iter().position(|g| g == captions).filter(|_| {
                manifest
                    .periods
                    .iter()
                    .all(|p| p.video[index].captions == *captions)
            });
            let versions = manifest.periods.iter_mut().map(|period| {
                let version = period.video.get_mut(index)?;
                Some((period.start, version))
            });
            assemble(base, origin, open, versions).map(|mut video| {
                video.quality.captions = group;
                video
            })
        });
        lanes.push((Track::Video, renditions.collect::<Result<_, _>>()?));
    }
    if has.1 {
        let (first, later) = manifest.periods.split_at_mut(1);
        for period in later {
            align_audio(&first[0].audio, &mut period.audio)?;
        }
        let renditions = (0..first[0].audio.len()).map(|index| {
            let versions = manifest.periods.iter_mut();
            let versions =
                versions.map(|period| Some((period.start, period.audio.get_mut(index)?)));
            assemble(base, origin, open, versions)
        });
        lanes.push((Track::Audio, renditions.collect::<Result<_, _>>()?));
    }
    Ok(lanes)
}

/// What a good stereo sound costs with its container, in bits per second.
const RICH: u64 = 160_000;

/// The first sound of a language plays. Put the best quality of every set first that is no
/// burden for any connection, because the speed is not known yet and the sound keeps its
/// quality.
pub(crate) fn lead_with_rich_sound(audio: &mut [dash::Rendition]) {
    for set in audio.chunk_by_mut(|a, b| a.group == b.group) {
        let rates = set.iter().map(|r| r.bandwidth).enumerate();
        let best = rates.min_by_key(|(_, rate)| (*rate > RICH, rate.abs_diff(RICH)));
        let (at, _) = best.unwrap_or_default();
        set[..=at].rotate_right(1);
    }
}

/// Give every period the sound tracks of the first, in the same order. Each one
/// counts once, so that a choice keeps its language and quality.
pub(crate) fn align_audio(
    first: &[dash::Rendition],
    next: &mut [dash::Rendition],
) -> Result<(), Error> {
    if first.len() != next.len() {
        return Err(missing(CHANGES));
    }
    for (index, wanted) in first.iter().enumerate() {
        let rest = &mut next[index..];
        let twin = |r: &dash::Rendition| {
            r.description == wanted.description && r.language.eq_ignore_ascii_case(&wanted.language)
        };
        let twins = rest.iter().enumerate().filter(|(_, r)| twin(r));
        let twin = twins.min_by_key(|(_, r)| r.bandwidth.abs_diff(wanted.bandwidth));
        let (at, _) = twin.ok_or(missing(CHANGES))?;
        rest[..=at].rotate_right(1);
    }
    Ok(())
}

/// Leave out what the device cannot decode, but not a whole track.
pub(crate) fn keep_playable(
    renditions: &mut Vec<dash::Rendition>,
    plays: impl Fn(&String) -> bool,
) -> Result<(), Error> {
    if !renditions.is_empty() && !renditions.iter().any(|r| plays(&r.mime)) {
        let mut formats: Vec<_> = renditions.drain(..).map(|r| r.mime).collect();
        formats.dedup();
        return Err(Error::Unsupported(Missing::Decoder(formats)));
    }
    renditions.retain(|r| plays(&r.mime));
    Ok(())
}

fn dash_routes(base: &str, version: &dash::Rendition) -> Result<(String, Vec<Route>), Error> {
    let resolve = |bases: &[String]| {
        let mut bases = bases.iter();
        bases.try_fold(base.to_owned(), |base, next| absolute(&base, next))
    };
    let address = resolve(&version.bases)?;
    let mut routes = Vec::new();
    for mirror in &version.mirrors {
        let resolved = resolve(&mirror.bases);
        if resolved.is_err() && Format::of(&version.mime).is_some() {
            continue;
        }
        routes.push(Route {
            pathway: mirror.name.clone(),
            addresses: vec![resolved?],
        });
    }
    if routes.is_empty() {
        routes.push(Route {
            pathway: String::new(),
            addresses: vec![address.clone()],
        });
    }
    Ok((address, routes))
}

fn extend_routes(whole: &mut [Route], routes: &[Route]) {
    // A period that names no server like this one has only its own.
    for route in whole {
        let twin = routes.iter().find(|r| r.pathway == route.pathway);
        let twin = twin.unwrap_or(&routes[0]);
        route.addresses.extend(twin.addresses.iter().cloned());
    }
}

/// Join the versions of one quality from every period.
fn assemble<'a>(
    base: &str,
    origin: Time,
    open: bool,
    versions: impl Iterator<Item = Option<(Time, &'a mut dash::Rendition)>>,
) -> Result<Rendition, Error> {
    let mut whole: Option<Rendition> = None;
    for version in versions {
        let (start, version) = version.ok_or(missing(CHANGES))?;
        let (address, routes) = dash_routes(base, version)?;
        let part = Part {
            start: start - origin,
            mime: version.mime.clone(),
            list: List::Dash {
                base: address,
                index: Box::new(version.segments.clone()),
                unread: version.index_range.clone(),
                open,
                growing: version.chunked,
            },
        };
        if let Some(whole) = &mut whole {
            // A later period can cost more. Never promise less than it takes.
            whole.quality.bandwidth = whole.quality.bandwidth.max(version.bandwidth);
            if whole.quality.label != version.label {
                whole.quality.label.clear();
                // A sound still has its language.
                if version.mime.starts_with("audio/") {
                    whole.quality.label.clone_from(&version.language);
                }
            }
            whole.quality.shape = whole.quality.shape.common(version.shape);
            whole.parts.push(part);
            extend_routes(&mut whole.routes, &routes);
        } else {
            whole = Some(Rendition {
                quality: Quality {
                    bandwidth: version.bandwidth,
                    mime: version.mime.clone(),
                    label: version.label.clone(),
                    language: version.language.clone(),
                    description: version.description,
                    formats: hls::Formats {
                        video_range: version.range,
                        ..hls::Formats::default()
                    },
                    shape: version.shape,
                    making: Making::default(),
                    captions: None,
                },
                parts: vec![part],
                routes,
                route: 0,
                absent: Vec::new(),
            });
        }
    }
    whole.ok_or(Error::Media("The manifest has no period."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(offer: Offer) -> Vec<(Track, Vec<Shape>)> {
        let lanes = offer.lanes(Time::ZERO, |_| true, &Preferences::default());
        let shapes = |all: Vec<Rendition>| all.iter().map(|r| r.quality.shape).collect();
        let lanes = lanes.unwrap().into_iter();
        lanes.map(|(track, all)| (track, shapes(all))).collect()
    }

    fn picture(width: u32, height: u32, pace: u32) -> Shape {
        Shape {
            size: Some((width, height)),
            pace: Some(pace),
            channels: None,
        }
    }

    fn sound(channels: u32) -> Shape {
        Shape {
            channels: Some(channels),
            ..Shape::default()
        }
    }

    #[test]
    fn dash_lists_the_services_in_the_picture_once_per_group() {
        let xml = r#"<MPD mediaPresentationDuration="PT6S"><Period>
            <AdaptationSet contentType="video" codecs="avc1">
              <Accessibility schemeIdUri="urn:scte:dash:cc:cea-608:2015" value="CC1=eng;CC3=deu;CC5=bad"/>
              <Accessibility schemeIdUri="urn:scte:dash:cc:cea-708:2015" value="2=lang:spa,er:1;2=lang:fra"/>
              <SegmentTemplate duration="1" media="$Number$.m4s"/>
              <Representation bandwidth="50000"/><Representation bandwidth="100000"/>
            </AdaptationSet>
            <AdaptationSet contentType="video" codecs="avc1">
              <Representation bandwidth="200000"><SegmentTemplate duration="1" media="b$Number$.m4s"/></Representation>
            </AdaptationSet>
          </Period></MPD>"#;
        let mut offer = Offer::Dash {
            manifest: Box::new(dash::parse_at(xml, false, |_| None).unwrap()),
            base: "https://media.test/".to_owned(),
        };
        let tracks = offer.subtitles(Time::ZERO);
        let services: Vec<_> = tracks
            .iter()
            .map(|t| {
                assert!(t.source.is_none());
                let inside = t.info.inside.unwrap();
                (
                    inside.group,
                    inside.service.instream_id(),
                    t.info.language.as_str(),
                )
            })
            .collect();
        assert_eq!(
            services,
            [
                (0, "CC1".into(), "eng"),
                (0, "CC3".into(), "deu"),
                (0, "SERVICE2".into(), "spa")
            ]
        );
        let lanes = offer
            .lanes(Time::ZERO, |_| true, &Preferences::default())
            .unwrap();
        let groups: Vec<_> = lanes[0].1.iter().map(|r| r.quality.captions).collect();
        assert_eq!(groups, [Some(0), Some(0), None]);
    }

    #[test]
    fn the_host_hears_what_an_hls_master_declares() {
        let master = "#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",CHANNELS=\"6\",URI=\"sound\"
#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=640x360,FRAME-RATE=29.970,AUDIO=\"a\"
low
#EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=1920x1080,FRAME-RATE=59.940,AUDIO=\"a\"
high
";
        let picture = vec![picture(640, 360, 29_970), picture(1920, 1080, 59_940)];
        let expected = [(Track::Video, picture), (Track::Audio, vec![sound(6)])];
        assert_eq!(shapes(hls_offer(master)), expected);
    }

    fn hls_offer(master: &str) -> Offer {
        let mut variants = Vec::new();
        if let hls::Manifest::Master(all, _) = hls::parse_with_keys(master, false).unwrap() {
            variants = all;
        }
        Offer::Hls {
            variants,
            variables: Arc::default(),
            base: "https://media.test/".to_owned(),
            previews: Vec::new(),
        }
    }

    /// Each row is `path@pathway sound:kilobits ...`. The pathway is optional.
    fn master(rows: &str) -> String {
        let mut master = "#EXTM3U\n".to_owned();
        for row in rows.split(", ") {
            let (video, sounds) = row.split_once(' ').unwrap();
            let (video, pathway) = video.split_once('@').unwrap_or((video, "."));
            let server = video.rfind('/').map_or("", |end| &video[..=end]);
            for (sound, rate) in sounds.split(' ').filter_map(|sound| sound.split_once(':')) {
                let codec = match sound {
                    "ac3" => "ac-3",
                    "ec3" => "ec-3",
                    _ => "mp4a.40.2",
                };
                let id = format!("{server}{sound}");
                let media = format!(
                    "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"{id}\",NAME=\"English\",URI=\"{id}\"\n"
                );
                if !master.contains(&media) {
                    master += &media;
                }
                master += &format!(
                    "#EXT-X-STREAM-INF:PATHWAY-ID=\"{pathway}\",BANDWIDTH={rate}000,\
                     RESOLUTION=640x360,CODECS=\"avc1.4d401e,{codec}\",AUDIO=\"{id}\"\n{video}\n"
                );
            }
        }
        master
    }

    fn lanes(master: &str) -> Lanes {
        let lanes = hls_offer(master).lanes(Time::ZERO, |_| true, &Preferences::default());
        lanes.unwrap()
    }

    /// The kilobits and the paths of each quality.
    fn places(master: &str) -> Vec<String> {
        let place = |r: &Rendition| {
            let addresses = r.routes.iter().flat_map(|route| &route.addresses);
            let paths = addresses.map(|a| a.replace("https://media.test/", " "));
            format!(
                "{}{}",
                r.quality.bandwidth / 1000,
                paths.collect::<String>()
            )
        };
        let lane = |all: &Vec<_>| all.iter().map(place).collect::<Vec<_>>().join(", ");
        lanes(master).iter().map(|(_, all)| lane(all)).collect()
    }

    fn listed(rows: &str) -> Vec<String> {
        places(&master(rows))
    }

    #[test]
    fn a_video_that_is_listed_with_every_sound_is_one_quality() {
        assert_eq!(listed("v1 aac:900 ac3:1200"), ["1200 v1", "0 ac3"]);
        assert_eq!(listed("v1 lo:900 hi:900"), ["900 v1", "0 hi"]);
        let more = listed("v1 aac:900 ac3:1200, v2 aac:2000");
        assert_eq!(more, ["900 v1, 2000 v2", "0 aac"]);
    }

    #[test]
    fn different_videos_of_one_size_stay_different_qualities() {
        let videos = listed("v1 aac:900 ac3:1200, v2 aac:900 ac3:1500");
        assert_eq!(videos, ["1200 v1, 1500 v2", "0 ac3"]);
        let one = "one/v1 lo:900 hi:1200, one/v2 lo:1200 hi:1500";
        assert_eq!(listed(one)[0], "1200 one/v1, 1500 one/v2");
        let both = listed(&format!("{one}, {}", one.replace("one", "two")));
        assert_eq!(both[0], "1200 one/v1 two/v1, 1500 one/v2 two/v2");
        let other = listed(&format!("{one}, two/v1 hi:1200, two/v3 hi:2500"));
        assert_eq!(other[0], "1200 one/v1 two/v1, 1500 one/v2, 2500 two/v3");
    }

    #[test]
    fn a_backup_stays_when_the_servers_have_different_other_sounds() {
        let one = "one/v1 aac:900 ac3:1200, one/v2 aac:2000";
        let lanes = listed(&format!("{one}, two/v1 aac:900 ec3:1300, two/v2 aac:2000"));
        assert_eq!(lanes[0], "900 one/v1 two/v1, 2000 one/v2 two/v2");
        assert_eq!(lanes[1], "0 one/aac two/aac");
    }

    #[test]
    fn a_server_without_the_sound_that_plays_has_its_own_quality_and_sound() {
        let lanes = listed("one/v1@one aac:900 ac3:1200, two/v1@two aac:900");
        assert_eq!(lanes, ["900 two/v1, 1200 one/v1", "0 one/ac3 two/aac"]);
    }

    #[test]
    fn a_sound_keeps_its_other_server_when_both_share_the_video() {
        let lanes = listed("v1@one lo:900, v1@two hi:1200");
        assert_eq!(lanes, ["1200 v1", "0 hi lo"]);
        let lanes = listed("v1@one one/aac:900, v1@two two/aac:900");
        assert_eq!(lanes, ["900 v1", "0 one/aac two/aac"]);
    }

    #[test]
    fn a_backup_has_the_same_sound_if_the_other_server_has_it() {
        for [one, two] in [["one/v1", "two/v1"], ["one/v1@one", "two/v1@two"]] {
            let both = listed(&format!("{one} aac:900 ac3:1200, {two} aac:900 ac3:1200"));
            assert_eq!(both, ["1200 one/v1 two/v1", "0 one/ac3 two/ac3"]);
        }
        let equal = listed("one/v1 lo:900 hi:900, two/v1 lo:900 hi:900");
        assert_eq!(equal[1], "0 one/hi two/hi");
        let one = "one/v1 aac:900, one/v2 aac:2000, one/v3 aac:3000, one/v4 aac:3500";
        let two = "two/v1 aac:900 ac3:1200, two/v2 aac:2000 ac3:2300, two/v5 aac:5000";
        let lanes = listed(&format!("{one}, {two}"));
        assert!(lanes[0].starts_with("900 one/v1 two/v1, 2000 one/v2 two/v2"));
        assert_eq!(lanes[1], "0 one/aac two/aac");
        let one = "one/v1 lo:900, one/v2 lo:2000, one/v3 lo:3000";
        let lanes = listed(&format!(
            "{one}, two/v1 lo:900 hi:1200, two/v4 lo:4000 hi:4300"
        ));
        assert_eq!(lanes[1], "0 one/lo two/lo");
        let one = "one/v1@one aac:900, one/v2@one aac:2000";
        let lanes = listed(&format!("{one}, two/v1@two aac:910 ac3:1210"));
        assert_eq!(lanes[1], "0 one/aac two/aac");
    }

    #[test]
    fn a_quality_promises_only_what_every_dash_period_has() {
        let period = |start: u32, rate: &str, channels: u32| {
            format!(
                r#"<Period start="PT{start}S" duration="PT4S">
                <AdaptationSet mimeType="video/mp4" codecs="avc1.4d401e" width="640" height="360"
                  frameRate="{rate}"><Representation id="v" bandwidth="1"><SegmentTemplate
                  duration="2" media="v$Number$"/></Representation></AdaptationSet>
                <AdaptationSet mimeType="audio/mp4" codecs="mp4a.40.2">
                <AudioChannelConfiguration value="{channels}"
                  schemeIdUri="urn:mpeg:dash:23003:3:audio_channel_configuration:2011"/>
                <Representation id="a" bandwidth="1"><SegmentTemplate duration="2"
                  media="a$Number$"/></Representation></AdaptationSet></Period>"#
            )
        };
        let read = |periods: &str| {
            let xml = format!(r#"<MPD type="static">{periods}</MPD>"#);
            shapes(Offer::Dash {
                manifest: Box::new(dash::parse_at(&xml, false, |_| None).unwrap()),
                base: "https://media.test/".to_owned(),
            })
        };
        let first = period(0, "24000/1001", 2);
        assert_eq!(
            read(&first),
            [
                (Track::Video, vec![picture(640, 360, 23_976)]),
                (Track::Audio, vec![sound(2)]),
            ]
        );
        let changed = Shape {
            pace: None,
            ..picture(640, 360, 0)
        };
        assert_eq!(
            read(&(first + &period(4, "25", 6))),
            [
                (Track::Video, vec![changed]),
                (Track::Audio, vec![Shape::default()]),
            ]
        );
    }

    #[test]
    fn a_sound_keeps_its_language_when_a_dash_period_does_not_repeat_its_name() {
        let period = |start: u32, label: &str| {
            format!(
                r#"<Period start="PT{start}S" duration="PT4S"><AdaptationSet lang="en"
                mimeType="audio/mp4" codecs="mp4a.40.2">{label}<Representation id="a">
                <SegmentTemplate duration="2" media="$Number$"/></Representation>
                </AdaptationSet></Period>"#
            )
        };
        let name = |labels: [&str; 3]| {
            let periods = [0, 4, 8].iter().zip(labels);
            let periods: String = periods.map(|(at, label)| period(*at, label)).collect();
            let xml = format!(r#"<MPD type="static">{periods}</MPD>"#);
            let offer = Offer::Dash {
                manifest: Box::new(dash::parse_at(&xml, false, |_| None).unwrap()),
                base: "https://media.test/".to_owned(),
            };
            let lanes = offer.lanes(Time::ZERO, |_| true, &Preferences::default());
            lanes.unwrap()[0].1[0].quality.label.clone()
        };
        let label = "<Label>English</Label>";
        assert_eq!(name([label; 3]), "English");
        assert_eq!(name([label, "", label]), "en");
    }
}
