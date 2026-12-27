//! Decode one source on its worker thread. A finite input reuses its decoder
//! across seeks. DASH opens independent decoders for each period and delivers
//! their pending samples in presentation order.
use super::{
    Event, Latest, READ_CANCELLED, Seek, SeekNotice, Source,
    codec::{Decoder, EXTERNAL_TRACK, Role, ShortAudio},
    input::{self, Input, Media, Options, Result},
    json,
};
use std::{
    ffi::CString,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
};
use xvp_core::time::Time;

pub(super) fn decode(
    source: Source,
    target: f64,
    cancelled: Arc<AtomicBool>,
    tx: &SyncSender<Event>,
    options: Arc<Options>,
    requests: &Latest<Seek>,
) -> Result<Event> {
    if options.broadcast_captions
        && (options.subtitle_track.is_some() || options.silent_lead.is_some())
    {
        return Err(-1);
    }
    if options.pitch_semitones != 0.
        && (options.surround
            || options.silent_lead.is_some()
            || !(-12.0..=12.0).contains(&options.pitch_semitones))
    {
        return Err(-1);
    }
    if options.silent_lead.is_some()
        && (!matches!(&source, Source::Url(_))
            || options.subtitle_track.is_some()
            || options.document.is_some()
            || options.audio_mix.is_some()
            || options.surround
            || options.audio_delay != 0.
            || options.video_track.is_some()
            || options.audio_track.is_some()
            || options.inspect)
    {
        return Err(-1);
    }
    if let Some(address) = &options.external_audio {
        let Source::Url(url) = source else {
            return Err(-1);
        };
        if !matches!(options.mode, input::Mode::Automatic | input::Mode::Finite)
            || options.silent_lead.is_some()
            || options.playlist_only
            || options.icy_metadata
            || options.alternate_sources
            || options.adaptive_mirror_origin.is_some()
            || options.dash_join_delay.is_some()
            || options.dash_events
            || options.dash_seek
            || options.video_bitrate != 0
            || !options.audio_language.is_empty()
            || options
                .audio_track
                .is_some_and(|id| !(EXTERNAL_TRACK..EXTERNAL_TRACK + 64).contains(&id))
            || options.video_track.is_some_and(|id| !(0..64).contains(&id))
            || (options.tone_map_to_sdr && options.field_processing.is_some())
        {
            return Err(-1);
        }
        // Open exactly the two host-supplied files. No playlists, remote
        // resolution, inferred sibling names or second transport worker.
        let sound = url::Url::parse(address).map_err(|_| -1)?;
        let picture = Input::local_media(&url)?;
        let sound = Input::local_media(&sound)?;
        let tracks = vec![
            Decoder::open_role(picture, cancelled.clone(), target, &options, Role::Picture)?,
            Decoder::open_role(sound, cancelled.clone(), target, &options, Role::Sound)?,
        ];
        let length = tracks[0].duration;
        if !length.is_finite()
            || length <= 0.
            || !tracks[1].duration.is_finite()
            || tracks[1].duration <= 0.
            || (length - tracks[1].duration).abs() > 0.05
        {
            return Err(-1);
        }
        if options.inspect {
            return Ok(Event::Metadata(inventory(&tracks, length, false, true)?));
        }
        return play_seekable(tracks, target, &cancelled, tx, requests, &options);
    }
    let media = match source {
        Source::Url(url) => input::open(url, options.clone(), cancelled.clone())?,
        Source::Custom(_)
            if options.icy_metadata
                || options.adaptive_mirror_origin.is_some()
                || options.dash_join_delay.is_some() =>
        {
            return Err(-1);
        }
        Source::Custom(custom) => {
            READ_CANCELLED
                .with(|slot| slot.set(cancelled.clone()))
                .map_err(|_| -8)?;
            Media::Single(Box::new(Input::custom(custom)))
        }
    };
    match media {
        Media::Playlist(entries) => return Ok(Event::Metadata(entries)),
        Media::Native(link) => {
            if options.requires_reader() {
                return Err(-1);
            }
            return Ok(Event::Native(CString::new(link.as_str()).map_err(|_| -1)?));
        }
        Media::Single(input) => {
            let live = input.is_live(&options.mode);
            if options
                .video_track
                .is_some_and(|id| !(0..64).contains(&id) || live || input.length.is_none())
            {
                return Err(-1);
            }
            if options.field_processing.is_some()
                && (live
                    || input.length.is_none()
                    || options.tone_map_to_sdr
                    || options.silent_lead.is_some())
            {
                return Err(-1);
            }
            if options.pitch_semitones != 0. && input.length.is_none() {
                return Err(-1);
            }
            if !options.inspect && input.length.is_some() {
                let decoder = Decoder::open(*input, cancelled.clone(), target, &options)?;
                if let Some(config) = options.silent_lead {
                    return decoder.silent_lead(target, config).map(Event::Silence);
                }
                return play_seekable(vec![decoder], target, &cancelled, tx, requests, &options);
            }
            play([*input], 0., live, target, &cancelled, tx, &options)?;
        }
        Media::Dash(mut schedule) => {
            if options.video_track.is_some()
                || options.pitch_semitones != 0.
                || options.field_processing.is_some()
            {
                return Err(-1);
            }
            play_dash(&mut schedule, target, &cancelled, tx, &options)?;
            return Ok(Event::End(schedule.duration));
        }
    }
    Ok(Event::End(0.))
}

/// If one live track runs out, keep the other decoder and its first
/// unplayed sample across the refresh. Reading to the longer track's end
/// can otherwise submit seconds of silent video before asking for audio.
fn play_dash(
    schedule: &mut input::Dash,
    target: f64,
    cancelled: &Arc<AtomicBool>,
    tx: &SyncSender<Event>,
    options: &Options,
) -> Result<()> {
    let mut held: Option<(Time, usize, Decoder)> = None;
    loop {
        let resume = held.as_ref().map(|(period, kind, _)| (*period, *kind));
        let Some(batch) = schedule.next(target, resume)? else {
            let Some(delay) = schedule.refresh_delay() else {
                return Ok(());
            };
            if cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            std::thread::park_timeout(delay);
            if cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            schedule.reload()?;
            continue;
        };
        let mut tracks = Vec::with_capacity(2);
        let mut kinds = Vec::with_capacity(2);
        let mut deferred = None;
        let position = schedule.target.as_seconds();
        let open = |input| Decoder::open(input, cancelled.clone(), position, options);
        for (kind, source) in batch.inputs.into_iter().enumerate() {
            if cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            if held
                .as_ref()
                .is_some_and(|(period, slot, _)| *period == batch.period && *slot == kind)
            {
                let (_, _, decoder) = held.take().ok_or(-4)?;
                // Open the new fragments only once the old decoder drains.
                deferred = source.map(|input| (tracks.len(), input));
                tracks.push(decoder);
            } else if let Some(input) = source {
                tracks.push(open(input)?);
                schedule.opened(kind, batch.ends[kind]);
            } else {
                continue;
            }
            kinds.push(kind);
        }
        // A window that slid beyond the old period retires its tail.
        held = None;
        let length = schedule.duration;
        let live = schedule.refresh.is_some();
        // A final refresh may drain only the retained audio (or video).
        // This is still the same period. Publishing just its tail would
        // remove the other track and, for audio, the entire DASH inventory.
        let complete = tracks.len() == batch.track_count;
        if complete {
            tx.send(Event::Metadata(inventory(
                &tracks,
                length,
                live,
                options.inspect,
            )?))
            .map_err(|_| -5)?;
        }
        if options.inspect {
            return Ok(());
        }
        let started = deliver(
            &mut tracks,
            length,
            live,
            position,
            cancelled,
            Delivery::new(tx),
            |decoders| {
                if deferred
                    .as_ref()
                    .is_some_and(|(i, _)| decoders[*i].pending.is_none())
                {
                    let (i, input) = deferred.take().ok_or(-4)?;
                    decoders[i] = open(input)?;
                    schedule.opened(kinds[i], batch.ends[kinds[i]]);
                    decoders[i].changed = true;
                    decoders[i].fill(position, tx)?;
                }
                if let Some(messages) = schedule.take_events() {
                    tx.send(Event::Timed(json(messages)?)).map_err(|_| -5)?;
                }
                if !complete {
                    for decoder in decoders.iter_mut() {
                        decoder.changed = false;
                    }
                }
                // One fragment can span several refreshes. Do not lose its
                // unconsumed tail or submit it again from a repeated manifest.
                let mut pending = decoders.iter().filter_map(|t| t.pending.as_ref());
                let first = pending.next().map(|s| s.pts);
                Ok(wait_for_peer(
                    batch.shared_end.map(Time::as_seconds),
                    first,
                    pending.next().is_some(),
                ))
            },
        )?;
        if cancelled.load(Ordering::Acquire) {
            return Err(-5);
        }
        if let Some((i, decoder)) = tracks
            .into_iter()
            .enumerate()
            .find(|(_, d)| d.pending.is_some())
        {
            let kind = kinds[i];
            held = Some((batch.period, kind, decoder));
        } else if !started {
            return Err(-4);
        }
    }
}

fn wait_for_peer(edge: Option<f64>, pts: Option<f64>, both_pending: bool) -> bool {
    !both_pending && matches!((edge, pts), (Some(limit), Some(time)) if time >= limit - 0.001)
}

/// A successful earlier pass cannot turn a failed mid-file seek into EOF.
/// Allow rounding near the known end, or rely on earlier playback only
/// when the file has no duration. An empty start is never a successful open.
fn finished(played: bool, position: f64, length: f64) -> bool {
    if position <= 0. {
        return false;
    }
    if length <= 0. {
        return played;
    }
    // Keep at most the last tenth on short clips, allowing for the
    // millisecond by which the player backs off a seek to the exact end.
    let tail = (length * 0.1).clamp(0.001, 1.);
    position >= length - tail
}

// Keep the decoder alive at EOF so a paused player can replay or seek.
// Each seek replaces both ends of the event channel, isolating old samples.
fn play_seekable(
    mut tracks: Vec<Decoder>,
    mut position: f64,
    cancelled: &AtomicBool,
    tx: &SyncSender<Event>,
    requests: &Latest<Seek>,
    options: &Options,
) -> Result<Event> {
    let length = tracks.first().ok_or(-1)?.duration;
    let first = inventory(&tracks, length, false, false)?;
    if let Some(sound) = tracks[0].separate_sound(options, position)? {
        tracks.push(sound);
    }
    tx.send(Event::SeekableMetadata(first)).map_err(|_| -5)?;
    let mut output = tx.clone();
    let mut notice = None;
    let mut played = false;
    loop {
        let result = deliver(
            &mut tracks,
            length,
            false,
            position,
            cancelled,
            Delivery {
                tx: &output,
                notice,
                group_audio: !options.direct_file,
            },
            |_| Ok(false),
        );
        if cancelled.load(Ordering::Acquire) {
            return Err(-5);
        }
        played |= result == Ok(true);
        // A dropped receiver and an internal read failure can both return
        // -5. A replaced queue ignores this send. A current one needs it.
        let event = match result {
            Err(code) => Event::Error(code),
            Ok(false) if !finished(played, position, length) => Event::Error(-4),
            Ok(_) => Event::End(0.),
        };
        let _ = output.send(event);
        let mut cache = std::collections::VecDeque::new();
        let request = reposition(requests, |request| {
            if request.reverse
                && let Some(frame) =
                    tracks[0].reverse_picture(request.target, &mut cache, &request.output)
            {
                let _ = request.output.send(Event::Frame(frame, length, false));
                if cache.len() == 4 {
                    tracks[0].prime_reverse(&mut cache, requests, request, length);
                }
                if !cache.is_empty()
                    && !requests.pending_within(std::time::Duration::from_millis(250))
                {
                    cache.clear();
                }
                return Ok(false);
            }
            cache.clear();
            if let Some(sound) = tracks[0].separate_sound(options, 0.)? {
                tracks.push(sound);
            }
            for track in tracks.iter_mut() {
                track.seek(request.target)?;
            }
            Ok(true)
        })?;
        position = request.target;
        output = request.output;
        notice = request.notice;
    }
}

// True resumes normal delivery. For a single reverse picture, keep
// the sender alive until the host replaces its receiver or closes.
fn reposition(
    requests: &Latest<Seek>,
    mut seek: impl FnMut(&mut Seek) -> Result<bool>,
) -> Result<Seek> {
    let mut request = requests.take().ok_or(-5)?;
    loop {
        let result = seek(&mut request);
        // Even a failed seek may have been superseded during a blocking
        // range read. Its result belongs exclusively to the old receiver.
        if let Some(newer) = requests.newer() {
            request = newer;
        } else if result == Ok(false) {
            request = requests.take().ok_or(-5)?;
        } else if let Err(code) = result {
            let _ = request.output.send(Event::Error(code));
            // A replacement may race the send. Keep accepting requests
            // until the host closes the mailbox, as after a decode error.
            request = requests.take().ok_or(-5)?;
        } else {
            return Ok(request);
        }
    }
}

fn play(
    inputs: impl IntoIterator<Item = Input>,
    duration: f64,
    live: bool,
    target: f64,
    cancelled: &Arc<AtomicBool>,
    tx: &SyncSender<Event>,
    options: &Options,
) -> Result<()> {
    let mut tracks = Vec::new();
    for input in inputs {
        if cancelled.load(Ordering::Acquire) {
            return Err(-5);
        }
        tracks.push(Decoder::open(input, cancelled.clone(), target, options)?);
    }
    let length = if duration > 0.0 {
        duration
    } else {
        tracks.iter().map(|t| t.duration).fold(0.0, f64::max)
    };
    tx.send(Event::Metadata(inventory(
        &tracks,
        length,
        live,
        options.inspect,
    )?))
    .map_err(|_| -5)?;
    if options.inspect {
        return Ok(());
    }
    if deliver(
        &mut tracks,
        length,
        live,
        target,
        cancelled,
        Delivery::new(tx),
        |_| Ok(false),
    )? {
        Ok(())
    } else {
        Err(-4)
    }
}

fn inventory(tracks: &[Decoder], length: f64, live: bool, inspect: bool) -> Result<CString> {
    let mut media = Vec::new();
    let mut chapters = Vec::new();
    for decoder in tracks {
        decoder.inventory(&mut media, &mut chapters);
    }
    json(serde_json::json!({
        "tracks":media,"chapters":chapters,"duration":length,"live":live,
        "tags":tracks.iter().find_map(Decoder::tags),
        "artwork":if inspect {tracks.iter().find_map(Decoder::artwork)} else {None},
        "dash": tracks.iter().find_map(Decoder::dash_info)
    }))
}

struct Delivery<'a> {
    tx: &'a SyncSender<Event>,
    notice: Option<SeekNotice>,
    group_audio: bool,
}

impl<'a> Delivery<'a> {
    fn new(tx: &'a SyncSender<Event>) -> Self {
        Self {
            tx,
            notice: None,
            group_audio: false,
        }
    }

    fn send_sample(&mut self, event: Event) -> Result<()> {
        self.tx.send(event).map_err(|_| -5)?;
        if let Some(notice) = self.notice.take() {
            (notice.notify)(notice.generation);
        }
        Ok(())
    }
}

/// Send every sample from `target` on in presentation order. Returns whether
/// any sample was sent.
fn deliver(
    tracks: &mut [Decoder],
    length: f64,
    live: bool,
    target: f64,
    cancelled: &AtomicBool,
    mut output: Delivery<'_>,
    mut suspend: impl FnMut(&mut [Decoder]) -> Result<bool>,
) -> Result<bool> {
    let tx = output.tx;
    let group_audio = output.group_audio;
    let mut send = |sample| output.send_sample(Event::Frame(sample, length, live));
    let mut audio = ShortAudio::default();
    let mut started = false;
    while !cancelled.load(Ordering::Acquire) {
        let mut changed = false;
        for track in tracks.iter_mut() {
            track.fill(target, tx)?;
        }
        if suspend(tracks)? {
            break;
        }
        for track in tracks.iter_mut() {
            changed |= std::mem::take(&mut track.changed);
        }
        if changed {
            audio.flush(&mut send)?;
            tx.send(Event::Metadata(inventory(tracks, length, live, false)?))
                .map_err(|_| -5)?;
        }
        let Some((_, pending)) = tracks
            .iter_mut()
            .filter_map(|track| Some((track.pending.as_ref()?.pts, &mut track.pending)))
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
        else {
            break;
        };
        let sample = pending.take().ok_or(-4)?;
        if group_audio {
            audio.push(sample, &mut send)?;
        } else {
            send(sample)?;
        }
        started = true;
    }
    if !cancelled.load(Ordering::Acquire) {
        audio.flush(send)?;
    }
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::{Delivery, Event, Latest, Seek, SeekNotice, finished, reposition, wait_for_peer};
    use std::sync::mpsc::sync_channel;

    #[test]
    fn only_a_successful_first_enqueue_wakes_a_seek() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SUM: AtomicU64 = AtomicU64::new(0);
        extern "C" fn add(generation: u64) {
            SUM.fetch_add(generation, Ordering::SeqCst);
        }
        let (tx, rx) = sync_channel(2);
        let mut output = Delivery {
            tx: &tx,
            group_audio: false,
            notice: Some(SeekNotice {
                generation: 17,
                notify: add,
            }),
        };
        assert_eq!(SUM.load(Ordering::SeqCst), 0);
        output.send_sample(Event::Silence(None)).unwrap();
        assert_eq!(SUM.load(Ordering::SeqCst), 17);
        output.send_sample(Event::Silence(None)).unwrap();
        assert_eq!(SUM.load(Ordering::SeqCst), 17);
        drop(rx);
        output.notice = Some(SeekNotice {
            generation: 23,
            notify: add,
        });
        assert_eq!(output.send_sample(Event::Silence(None)), Err(-5));
        assert_eq!(SUM.load(Ordering::SeqCst), 17);
    }

    #[test]
    fn only_a_lone_sample_beyond_an_open_period_waits_for_a_refresh() {
        let edge = Some(92168. / 48000.);
        assert!(!wait_for_peer(edge, Some(1.875), false));
        assert!(wait_for_peer(edge, Some(1.958), false));
        assert!(!wait_for_peer(edge, Some(1.958), true));
        assert!(!wait_for_peer(None, Some(1.958), false));
        assert!(!wait_for_peer(edge, None, false));
    }

    #[test]
    fn a_seek_requested_after_receiving_an_error_still_uses_the_worker() {
        let requests = Latest::default();
        let (old, first) = sync_channel(0);
        assert!(requests.put(Seek {
            notice: None,
            reverse: false,
            target: 12.,
            output: old
        }));
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                reposition(&requests, |request| {
                    if request.target == 12. {
                        Err(-8)
                    } else {
                        Ok(true)
                    }
                })
            });
            let result = first.recv_timeout(std::time::Duration::from_secs(5));
            drop(first);
            let (new, _second) = sync_channel(1);
            assert!(requests.put(Seek {
                notice: None,
                reverse: false,
                target: 2.,
                output: new
            }));
            assert!(matches!(result, Ok(Event::Error(-8))));
            assert_eq!(worker.join().unwrap().unwrap().target, 2.);
        });
    }

    #[test]
    fn superseded_seek_failure_cannot_end_the_new_queue() {
        let requests = Latest::default();
        let (old, first) = sync_channel(1);
        let (new, second) = sync_channel(1);
        assert!(requests.put(Seek {
            notice: None,
            reverse: false,
            target: 12.,
            output: old
        }));
        let request = reposition(&requests, |request| {
            if request.target == 12. {
                assert!(requests.put(Seek {
                    notice: None,
                    reverse: false,
                    target: 2.,
                    output: new.clone()
                }));
                Err(-8)
            } else {
                Ok(true)
            }
        })
        .unwrap();
        assert_eq!(request.target, 2.);
        assert!(first.try_recv().is_err());
        assert!(request.output.send(Event::End(0.)).is_ok());
        assert!(matches!(second.try_recv(), Ok(Event::End(_))));
    }

    #[test]
    fn an_empty_pass_is_the_end_only_where_a_file_can_run_out() {
        // A seek to the last moment of a file finds no sample after it.
        assert!(finished(false, 59.999, 60.));
        assert!(finished(false, 59.2, 60.));
        // A stale index can point beyond the available media on replay.
        assert!(!finished(true, 10., 60.));
        assert!(finished(true, 59.9, 60.));
        assert!(!finished(false, 0., 0.6));
        assert!(!finished(true, 0., 0.6));
        assert!(!finished(true, 0.001, 0.6));
        assert!(!finished(true, 0.3, 0.6));
        assert!(finished(true, 0.599, 0.6));
        assert!(finished(false, 0.004, 0.005));
        // Nothing playable from the start or the middle is a media error.
        assert!(!finished(false, 0., 60.));
        assert!(!finished(false, 30., 60.));
        // Without a known length only earlier playback proves an end.
        assert!(!finished(false, 30., 0.));
        assert!(finished(true, 30., 0.));
        assert!(!finished(true, 0., 0.));
    }
}
