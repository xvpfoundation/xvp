//! Sole owner of each native demuxer, callback allocation and retained sample.
//! FFmpeg invokes read and seek synchronously on the worker that opened it.
#![allow(unsafe_code)]
mod fields;
mod pitch;
use super::{
    compositor::Compositor,
    input::{Input, Result},
};
use crate::sample::Frames;
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use xvp_core::{
    captions::broadcast::FrameCaptions,
    decode::Damage,
    display::Orientation,
    hdr::{Mapper, Transfer},
    mp4_timing::{CompositionHistory, MovieProbe, PresentationTimeline},
    rpza::RpzaHistory,
};
use xvp_native::contain;

/// The adapter skipped one damaged packet or frame. Mirrors `DAMAGE` in `decoder.c`.
const DAMAGE: i32 = 4;
const PREROLL: i32 = 5;
const SECOND_SUBTITLE: i32 = 6;
/// External VideoToolbox failure after the system decoder's own recovery.
const HARDWARE_LOST: i32 = -21;

// Match the normal AVIO buffer. FFmpeg can also request larger direct reads
// and accepts a positive short read, so initialization stays bounded.
const READ_CHUNK: usize = 32 * 1024;

/// Embedded cues use the unshifted media clock. Recover some history before
/// the cue lookup point, without replaying a minute of video for a large
/// delay. Long cues that begin before the preroll can still be missed.
fn seek_start(target: f64, audio_delay: f64, captions: Option<f64>) -> f64 {
    let history = match captions {
        Some(delay) => 5. + delay.clamp(0., 5.),
        None => audio_delay.max(0.),
    };
    (target - history).max(0.)
}

/// Share the history window with caption recovery. A demuxer that searches
/// by DTS can skip the initial keyframe even at presentation time zero, so
/// keep signed timestamps here. The decoder still discards up to `target`.
fn video_preroll(target: f64, start: f64) -> f64 {
    start.min(target - 5.)
}

/// Read advanced captions before the picture they belong to. A small
/// interleave margin covers packets muxed after a frame with the same PTS.
/// Larger advances, high bitrates and sequential sources are best effort:
/// never stall live/progressive playback waiting for future subtitles.
fn caption_lookahead(seekable: bool, delay: f64) -> f64 {
    if seekable && delay < 0. {
        (0.1 - delay).min(2.)
    } else {
        0.
    }
}

fn cue_needed(end: f64, target: f64, delay: f64) -> bool {
    end.is_finite() && end > target - delay
}

// A read ahead can encounter a transport outage while the adapter still
// has complete packets. Drain valid output only. The reader latches the
// error, so the first empty or failed decode still reports it instead of EOF.
fn drain_before_failure(advance: f64, status: i32, code: i32) -> bool {
    advance > 0.
        && matches!(status, 1..=3 | SECOND_SUBTITLE)
        && (code == crate::NETWORK
            || u16::try_from(code)
                .is_ok_and(|http| xvp_core::recovery::request_delay(Some(http), 0).is_some()))
}

struct Reader {
    input: Input,
    movie: Option<MovieProbe>,
    scratch: Box<[u8]>,
    equalizer: crate::equalizer::Equalizer,
    mix: Option<xvp_core::mix::StereoProcessor>,
    silence: Option<xvp_core::silence::SilentLead>,
    rpza: Option<RpzaHistory>,
    mapping: Option<(Transfer, Mapper)>,
    fields: Option<fields::Fields>,
    captions: Option<Box<FrameCaptions>>,
    splice: xvp_core::splice::Splice,
    offset: u64,
    cancelled: Arc<AtomicBool>,
    failure: Option<i32>,
}

unsafe extern "C" fn caption_data(ctx: *mut c_void, data: *const u8, size: usize) {
    // SAFETY: As in read(), the decoder exclusively borrows its Reader
    // during the synchronous callback. The AVFrame owns the side data.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    if contain(|| {
        if let Some(cc) = &mut reader.captions {
            if data.is_null() || size > 768 {
                **cc = FrameCaptions::default();
            } else {
                // SAFETY: Checked triplet buffer stays live for this call.
                cc.push(unsafe { std::slice::from_raw_parts(data, size) });
            }
        }
    })
    .is_none()
    {
        reader.failure = Some(-4);
    }
}

type SpliceClock = unsafe extern "C" fn(*mut c_void, i32, f64, f64) -> f64;

unsafe extern "C" fn splice_clock(ctx: *mut c_void, track: i32, at: f64, duration: f64) -> f64 {
    // SAFETY: As with read(), the callback runs on the boxed reader's thread.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    let track = usize::try_from(track).unwrap_or(usize::MAX);
    contain(|| reader.splice.offset(track, at, duration)).unwrap_or(0.)
}

type MapRow =
    unsafe extern "C" fn(*mut c_void, i32, usize, *const u8, *const u8, *const u8, *mut u8) -> i32;

unsafe extern "C" fn map_row(
    ctx: *mut c_void,
    hlg: i32,
    width: usize,
    y: *const u8,
    u: *const u8,
    v: *const u8,
    out: *mut u8,
) -> i32 {
    if ctx.is_null()
        || y.is_null()
        || u.is_null()
        || v.is_null()
        || out.is_null()
        || !(2..=8192).contains(&width)
        || !width.is_multiple_of(2)
    {
        return -1;
    }
    contain(|| {
        // SAFETY: As in process_audio, only the decoder thread can access
        // this boxed reader. The callback never retains a row pointer.
        let reader = unsafe { &mut *ctx.cast::<Reader>() };
        let transfer = if hlg == 0 {
            Transfer::Pq
        } else {
            Transfer::Hlg
        };
        if reader
            .mapping
            .as_ref()
            .is_some_and(|(previous, _)| *previous != transfer)
        {
            reader.mapping = None;
        }
        let (_, mapper) = reader
            .mapping
            .get_or_insert_with(|| (transfer, Mapper::new(transfer)));
        // SAFETY: sdr_picture validates the active plane sizes, strides and
        // row indexes. The locked, initialized destination row is separate
        // from the live decoder frame. Both are valid for this call only.
        unsafe {
            if mapper.bgra_row(
                std::slice::from_raw_parts(y, width * 2),
                std::slice::from_raw_parts(u, width),
                std::slice::from_raw_parts(v, width),
                std::slice::from_raw_parts_mut(out, width * 4),
            ) {
                0
            } else {
                -1
            }
        }
    })
    .unwrap_or(-1)
}

unsafe extern "C" fn verify_rpza(
    ctx: *mut c_void,
    data: *const u8,
    size: usize,
    width: u32,
    height: u32,
) -> i32 {
    if data.is_null() || size > 16 * 1024 * 1024 {
        return -1;
    }
    // SAFETY: As with read(), the callback runs on the boxed reader's thread.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    // SAFETY: The compressed AVPacket owns these bytes for the entire call.
    let packet = unsafe { std::slice::from_raw_parts(data, size) };
    contain(|| {
        if reader.rpza.is_none() {
            reader.rpza = RpzaHistory::create(width, height);
        }
        let status = reader.rpza.as_mut().map_or(-1, |h| h.observe(packet));
        if status != 0 {
            reader.rpza = None;
        }
        status
    })
    .unwrap_or(-1)
}

unsafe extern "C" fn process_audio(
    ctx: *mut c_void,
    pcm: *mut i16,
    frames: u32,
    channels: u32,
    rate: u32,
    measured: f64,
) -> i32 {
    if pcm.is_null() || frames > 262144 || !matches!(channels, 2 | 6) {
        return 0;
    }
    // SAFETY: The context is the boxed reader that `Decoder` keeps alive, and
    // all callbacks run serially on the reader's thread.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    // SAFETY: sound() provides its private, aligned S16 block of `frames`
    // times `channels` samples before it is handed to Core Media. The product
    // was bounded above.
    let samples = unsafe { std::slice::from_raw_parts_mut(pcm, (frames * channels) as usize) };
    // A mix may compact six channels to stereo in place. Never submit
    // partially transformed data after a processing failure.
    contain(|| {
        if let Some(scan) = &mut reader.silence {
            if channels != 2 {
                return 0;
            }
            scan.push_stereo(measured * 1e6, rate, samples);
            return 1;
        }
        reader.equalizer.process(samples, rate, channels as usize);
        i32::from(
            reader
                .mix
                .as_mut()
                .is_none_or(|mix| mix.process(samples, channels as usize, rate)),
        )
    })
    .unwrap_or(0)
}

unsafe extern "C" fn read(ctx: *mut c_void, out: *mut u8, size: i32) -> i32 {
    if size <= 0 || out.is_null() {
        return -5;
    }
    // SAFETY: Decoder owns the reader, and AVIO calls it synchronously.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    // A demuxer resynchronises after a failed read by reading again. The
    // source already spent its retries, so report the first failure at once.
    if reader.cancelled.load(Ordering::Acquire) || reader.failure.is_some() {
        return -5;
    }
    // Rust Read needs initialized bytes. AVIO may pass uninitialized memory
    // or reuse its previous buffer for a backward seek if we report EOF.
    // Stage compressed data once per reader and publish only successful bytes.
    let dest = &mut reader.scratch[..(size as usize).min(READ_CHUNK)];
    // The demuxer is partway through a packet. A panic in the reader becomes
    // a failed read, which ends this source through the normal error path.
    let offset = reader.offset;
    match contain(|| reader.input.read(offset, dest)).unwrap_or(Err(-5)) {
        Ok(0) => -541478725, // AVERROR_EOF
        Ok(n) if n <= dest.len() => {
            // Only observe the compressed bytes the demuxer requested during
            // open. Never alter its reads or seek just to discover a duration.
            if let Some(probe) = &mut reader.movie
                && contain(|| probe.observe(offset, &dest[..n])).is_none()
            {
                reader.movie = None;
            }
            // SAFETY: AVIO lends at least size writable bytes for this call.
            // The private staging allocation is disjoint and n fits both.
            unsafe { ptr::copy_nonoverlapping(dest.as_ptr(), out, n) };
            reader.offset += n as u64;
            n as i32
        }
        Ok(_) => {
            reader.failure = Some(-5);
            -5
        }
        Err(code) => {
            reader.failure = Some(code);
            -5
        }
    }
}

unsafe extern "C" fn seek(ctx: *mut c_void, delta: i64, whence: i32) -> i64 {
    // SAFETY: same synchronous AVIO contract as read.
    let reader = unsafe { &mut *ctx.cast::<Reader>() };
    contain(|| {
        let Some(length) = reader.input.length else {
            return -1;
        };
        let origin = match whence & !0x20000 {
            0 => 0,
            1 => reader.offset,
            2 => length,
            0x10000 => return length as i64,
            _ => return -1,
        };
        let Some(offset) = origin.checked_add_signed(delta).filter(|n| *n <= length) else {
            return -1;
        };
        reader.offset = offset;
        offset as i64
    })
    .unwrap_or(-1)
}

unsafe extern "C" {
    fn xvp_decoder_open(
        source: *mut c_void,
        read: unsafe extern "C" fn(*mut c_void, *mut u8, i32) -> i32,
        seek: Option<unsafe extern "C" fn(*mut c_void, i64, i32) -> i64>,
        start: f64,
        audio_origin: f64,
        audio_end: f64,
        duration: *mut f64,
        video: i32,
        audio: i32,
        subtitle: i32,
        second_subtitle: i32,
        hardware: i32,
        surround: i32,
        audio_lead: f64,
        track_mode: i32,
        process: unsafe extern "C" fn(*mut c_void, *mut i16, u32, u32, u32, f64) -> i32,
        map: Option<MapRow>,
        filter: Option<fields::Filter>,
        caption: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
        splice: SpliceClock,
        fps: *mut f64,
    ) -> *mut c_void;
    fn xvp_decoder_tag(
        decoder: *mut c_void,
        name: *const std::ffi::c_char,
    ) -> *const std::ffi::c_char;
    fn xvp_decoder_cover(decoder: *mut c_void, length: *mut i32) -> *const u8;
    fn xvp_decoder_info(
        decoder: *mut c_void,
        chapter: i32,
        index: u32,
        info: *mut MediaInfo,
    ) -> i32;
    fn xvp_decoder_needs_separate_sound(decoder: *const c_void, shifted: i32) -> i32;
    fn xvp_decoder_keep_picture(decoder: *mut c_void);
    fn xvp_decoder_seek(
        decoder: *mut c_void,
        start: f64,
        preroll: f64,
        picture_start: f64,
        picture_end: f64,
        verify_rpza: unsafe extern "C" fn(*mut c_void, *const u8, usize, u32, u32) -> i32,
    ) -> i32;
    fn xvp_decoder_free(decoder: *mut c_void);
    fn xvp_decoder_next(
        decoder: *mut c_void,
        sample: *mut Sample,
        target: f64,
        delay: f64,
        caption_advance: f64,
        cooperative: i32,
    ) -> i32;
    fn xvp_join_pcm(parts: *const Sample, count: usize, frames: u32) -> *mut c_void;
    fn xvp_private_picture(decoder: *mut c_void, sample: *mut Sample) -> i32;
    fn xvp_decoder_matrix(decoder: *const c_void, index: i32, numbers: *mut [i32; 4]) -> i32;
    fn xvp_sample_picture(sample: *const Sample) -> *const c_void;
    fn xvp_replace_picture(sample: *mut Sample, picture: *const c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Sample {
    buffer: *mut c_void,
    pub pts: f64,
    pub duration: f64,
    pub timestamp: f64,
    /// Zero for sound. One for a software picture and two for a VideoToolbox
    /// picture. Three and four mark the same two after subtitles were drawn.
    pub video: i32,
    ass: i32,
    size: i32,
    matrix: i32,
    text: *const u8,
    /// False for the decoder's extrapolation from previous sample durations.
    pub measured_pts: i32,
    pub previous_video_pts: f64,
    pcm_rate: u32,
    pcm_frames: u32,
    pcm_channels: u32,
}

/// A VideoToolbox picture as the decoder produced it.
const HARDWARE: i32 = 2;

// SAFETY: Immutable, completed CMSampleBuffer with one owned retain. A send
// transfers that retain and never shares the decoder or its mutable frame.
unsafe impl Send for Sample {}

impl Sample {
    pub fn take(mut self) -> *mut c_void {
        std::mem::replace(&mut self.buffer, ptr::null_mut())
    }

    /// Put its picture upright. False if that failed.
    fn turn(&mut self, frames: &mut Frames) -> bool {
        // SAFETY: The picture is alive as long as the sample has it, and the sample takes
        // another reference to the new one.
        unsafe {
            let turned = frames.turn(xvp_sample_picture(self));
            turned.is_some_and(|turned| xvp_replace_picture(self, turned.raw()) == 0)
        }
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        if !self.buffer.is_null() {
            // SAFETY: unconsumed +1 buffer, including when the channel is closed.
            unsafe { CFRelease(self.buffer) }
        }
    }
}

/// Tiny FLAC and TrueHD blocks can exhaust the renderer's input queue in
/// under a millisecond. Group short runs on the decode worker, after DSP.
#[derive(Default)]
pub(super) struct ShortAudio {
    parts: Vec<Sample>,
    frames: u32,
}

impl ShortAudio {
    pub fn push(
        &mut self,
        sample: Sample,
        mut send: impl FnMut(Sample) -> Result<()>,
    ) -> Result<()> {
        if sample.video != 0 || sample.duration >= 0.005 {
            self.flush(&mut send)?;
            return send(sample);
        }
        if let Some(first) = self.parts.first() {
            let elapsed = (sample.pts - first.pts) * f64::from(first.pcm_rate);
            if first.pcm_rate != sample.pcm_rate
                || first.pcm_channels != sample.pcm_channels
                || (elapsed - f64::from(self.frames)).abs() >= 0.5
            {
                self.flush(&mut send)?;
            }
        }
        let rate = sample.pcm_rate;
        self.frames += sample.pcm_frames;
        self.parts.push(sample);
        // At 60 fps one 20 ms batch lasts until the next picture, leaving
        // room for two pictures and their sound in the four-event handoff.
        if self.frames * 50 >= rate || self.parts.len() == 128 {
            self.flush(send)?;
        }
        Ok(())
    }

    pub fn flush(&mut self, mut send: impl FnMut(Sample) -> Result<()>) -> Result<()> {
        if self.parts.is_empty() {
            return Ok(());
        }
        let frames = std::mem::take(&mut self.frames);
        if self.parts.len() == 1 {
            return send(self.parts.pop().unwrap());
        }
        // SAFETY: Each part owns a completed PCM buffer with the same format.
        // The adapter copies the bytes and returns a new retained buffer.
        let buffer = unsafe { xvp_join_pcm(self.parts.as_ptr(), self.parts.len(), frames) };
        if buffer.is_null() {
            return Err(-4);
        }
        let first = &self.parts[0];
        let joined = Sample {
            buffer,
            pts: first.pts,
            timestamp: first.timestamp,
            measured_pts: first.measured_pts,
            duration: f64::from(frames) / f64::from(first.pcm_rate),
            pcm_rate: first.pcm_rate,
            pcm_frames: frames,
            pcm_channels: first.pcm_channels,
            ..Sample::default()
        };
        self.parts.clear();
        send(joined)
    }
}

// FFmpeg is limited to 64 streams per input. Reserve a disjoint range so
// SwiftUI can use the combined inventory's Identifiable IDs directly.
pub(super) const EXTERNAL_TRACK: i32 = 64;

// Keep values aligned with TrackMode in decoder.c.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(super) enum Role {
    Normal = 0,
    UniqueAudio = 1,
    Picture = 2,
    Sound = 3,
}

pub(super) struct Decoder {
    role: Role,
    external_sound: bool,
    sync: Arc<crate::timing::AudioDelay>,
    audio: crate::timing::AudioBoundary,
    pitch: Option<Box<pitch::Transposition>>,
    embedded_subtitles: bool,
    second_delay: Option<f64>,
    compositor: Option<Compositor>,
    /// For a film that a camera took on its side.
    frames: Option<Frames>,
    /// A turn of the whole movie, which FFmpeg adds to the ones of its tracks.
    whole: Orientation,
    native: NonNull<c_void>,
    reader: Box<Reader>,
    timing: Option<PresentationTimeline>,
    composition_history: CompositionHistory,
    reverse_lookback: f64,
    pub duration: f64,
    pub pending: Option<Sample>,
    pub changed: bool,
    damage: Damage,
    /// Pictures in a row that could not be turned. Sound does not end such a run.
    turns: Damage,
    ended: bool,
}

impl Decoder {
    pub fn open(
        input: Input,
        cancelled: Arc<AtomicBool>,
        target: f64,
        options: &super::Options,
    ) -> Result<Self> {
        let role = if options.silent_lead.is_some() {
            Role::UniqueAudio
        } else {
            Role::Normal
        };
        Self::open_role(input, cancelled, target, options, role)
    }

    pub fn open_role(
        input: Input,
        cancelled: Arc<AtomicBool>,
        target: f64,
        options: &super::Options,
        role: Role,
    ) -> Result<Self> {
        let video = matches!(role, Role::Normal | Role::Picture);
        let audio = role != Role::Picture;
        let external_sound = role == Role::Sound && options.external_audio.is_some();
        let composite = video
            && !options.inspect
            && (options.picture.is_some()
                || options.subtitle_track.is_some()
                || options.document.is_some());
        // Keep PCM ahead of the much smaller video renderer queue on live
        // multiplexed inputs. DASH already interleaves separate decoders.
        let audio_lead = if input.is_live(&options.mode) && !options.inspect {
            0.12
        } else {
            0.0
        };
        let seekable = input.length.is_some();
        let start = input.start();
        let (origin, end) = input.dash_audio().unwrap_or((f64::NAN, None));
        let mix = options
            .audio_mix
            .as_ref()
            .filter(|_| audio)
            .and_then(|m| m.processor());
        let layout = if mix.as_ref().is_some_and(|m| m.channels() == 6) {
            2
        } else {
            i32::from(options.surround)
        };
        let mut reader = Box::new(Reader {
            mix,
            movie: input
                .length
                .filter(|_| video && start == 0.)
                .map(MovieProbe::new),
            input,
            scratch: vec![0; READ_CHUNK].into_boxed_slice(),
            equalizer: crate::equalizer::Equalizer::new(options.bands.clone()),
            silence: None,
            rpza: None,
            mapping: None,
            fields: None,
            captions: None,
            splice: Default::default(),
            offset: 0,
            cancelled,
            failure: None,
        });
        let broadcast = video && options.broadcast_captions && !options.inspect;
        if broadcast {
            reader.captions = Some(Box::default());
        }
        let mut duration = 0.0;
        let mut fps = 0.0;
        let mode = options
            .field_processing
            .filter(|_| video && !options.inspect);
        // SAFETY: reader stays allocated until after xvp_decoder_free, even if
        // Decoder moves. duration is an out parameter only during open.
        let raw = unsafe {
            xvp_decoder_open(
                ptr::from_mut(reader.as_mut()).cast(),
                read,
                seekable.then_some(seek),
                start,
                origin,
                end.unwrap_or(f64::INFINITY),
                &mut duration,
                options.video_track.unwrap_or(-1),
                options.audio_track.map_or(-1, |id| {
                    if external_sound {
                        id - EXTERNAL_TRACK
                    } else {
                        id
                    }
                }),
                options
                    .subtitle_track
                    .filter(|_| video && options.document.is_none())
                    .unwrap_or(-1),
                options.second_subtitle.filter(|_| video).unwrap_or(-1),
                (options.hardware && !broadcast && !options.tone_map_to_sdr && mode.is_none())
                    .into(),
                layout,
                audio_lead,
                role as i32,
                process_audio,
                (video && options.tone_map_to_sdr).then_some(map_row),
                mode.map(|_| fields::filter as fields::Filter),
                broadcast.then_some(caption_data),
                splice_clock,
                &mut fps,
            )
        };
        let native = NonNull::new(raw).ok_or(reader.failure.unwrap_or(-3))?;
        // A composition offset can put the final frame beyond FFmpeg's
        // decode duration. Only corrected movies retain the bounded timing box.
        let composition_history = reader
            .movie
            .as_ref()
            .map(MovieProbe::composition_history)
            .unwrap_or_default();
        let whole = reader.movie.as_ref().and_then(MovieProbe::orientation);
        let whole = whole.unwrap_or_default();
        let timing = reader.movie.take().and_then(|probe| probe.finish(duration));
        if let Some(movie) = &timing {
            duration = movie.end();
        }
        let mut decoder = Self {
            role,
            external_sound,
            sync: options.sync.clone(),
            audio: Default::default(),
            pitch: (audio && options.pitch_semitones != 0. && !options.inspect)
                .then(|| Box::new(pitch::Transposition::new(options.pitch_semitones))),
            second_delay: options
                .second_subtitle
                .filter(|_| video)
                .map(|_| options.second_delay),
            embedded_subtitles: video
                && options.subtitle_track.is_some()
                && options.document.is_none(),
            compositor: None,
            frames: Frames::new(orientation(native, -1, whole)),
            whole,
            native,
            reader,
            timing,
            composition_history,
            reverse_lookback: 1.,
            duration,
            pending: None,
            changed: false,
            damage: Damage::default(),
            turns: Damage::default(),
            ended: false,
        };
        if let Some(mode) = mode {
            let fields = fields::Fields::new(mode, fps)?;
            // A film clock has four output pictures per five source entries.
            if mode.is_film() {
                decoder.timing = None;
            }
            decoder.reader.fields = Some(fields);
        }
        if composite {
            decoder.compositor = Some(Compositor::new(native.as_ptr(), options, duration)?);
        }
        if seekable && target > 0. {
            decoder.seek(target)?;
        }
        Ok(decoder)
    }

    /// Decode off the presentation path. Do not retain or publish PCM.
    pub fn silent_lead(mut self, start: f64, [db, minimum]: [f64; 2]) -> Result<Option<f64>> {
        let scan =
            xvp_core::silence::SilentLead::new(0., start, self.duration, db, minimum).ok_or(-1)?;
        self.reader.silence = Some(scan);
        // Bound work even if a damaged stream repeats preroll indefinitely.
        for _ in 0..32768 {
            if self.reader.cancelled.load(Ordering::Acquire) {
                return Err(-5);
            }
            let mut sample = Sample::default();
            // SAFETY: As in fill, the decoder and output belong to this
            // worker. The sample releases its buffer at the end of the block.
            let status =
                unsafe { xvp_decoder_next(self.native.as_ptr(), &mut sample, start, 0., 0., 0) };
            if let Some(code) = self.reader.failure {
                return Err(code);
            }
            if status == 0 {
                return Ok(None);
            }
            if status != 1 || sample.video != 0 || sample.buffer.is_null() {
                return Err(-4);
            }
            let scan = self.reader.silence.as_ref().ok_or(-4)?;
            if scan.finished() {
                return Ok(scan.target());
            }
        }
        Err(-4)
    }

    fn caption_delay(&self) -> Option<f64> {
        self.compositor
            .as_ref()
            .filter(|_| self.embedded_subtitles)
            .map(Compositor::delay_seconds)
    }

    /// Deliver by presentation time when a full renderer could block the other
    /// track, either from an offset or from the layout of the file.
    pub fn separate_sound(
        &mut self,
        options: &super::Options,
        target: f64,
    ) -> Result<Option<Self>> {
        if self.role != Role::Normal || !self.reader.input.is_file() {
            return Ok(None);
        }
        let shifted = i32::from(self.sync.seconds() != 0.);
        // SAFETY: this worker owns the decoder and both codec contexts.
        if unsafe { xvp_decoder_needs_separate_sound(self.native.as_ptr(), shifted) } == 0 {
            return Ok(None);
        }
        let sound = Self::open_role(
            self.reader.input.duplicate_file()?,
            self.reader.cancelled.clone(),
            target,
            options,
            Role::Sound,
        )?;
        // SAFETY: no call into the decoder is in progress. The next operation
        // is either its first read or a seek, which resets the active track.
        unsafe { xvp_decoder_keep_picture(self.native.as_ptr()) };
        self.role = Role::Picture;
        self.pitch = None;
        Ok(Some(sound))
    }

    pub fn seek(&mut self, target: f64) -> Result<()> {
        if let Some(compositor) = &mut self.compositor {
            compositor.reset();
        }
        self.audio = Default::default();
        if let Some(pitch) = &mut self.pitch {
            pitch.reset();
        }
        // A bad run in a superseded pass is not consecutive with this one.
        self.damage = Damage::default();
        self.turns = Damage::default();
        self.reader.equalizer.reset();
        if let Some(mix) = &mut self.reader.mix {
            mix.reset();
        }
        if let Some(cc) = &mut self.reader.captions {
            **cc = FrameCaptions::default();
        }
        self.reader.rpza = None;
        self.pending = None;
        self.ended = false;
        self.reader.failure = None;
        // A cue can begin before the preceding video keyframe. Rebuild recent
        // subtitle state while dropping preroll frames before Core Media allocation.
        // Keep the requested clock time even if the picture began earlier.
        let span = self
            .timing
            .as_ref()
            .and_then(|movie| movie.picture_at(target));
        let picture = span.as_ref().map_or(target, |span| span.start);
        let history = self
            .caption_delay()
            .into_iter()
            .chain(self.second_delay)
            .reduce(f64::max)
            .or(self.reader.captions.as_ref().map(|_| 0.));
        let delay = if self.role == Role::Picture {
            0.
        } else {
            self.sync.seconds()
        };
        let start =
            seek_start(picture, delay, history).min(self.composition_history.start(picture));
        let start = if let Some(fields) = &mut self.reader.fields {
            fields.seek(start)?
        } else {
            start
        };
        let preroll = video_preroll(picture, start);
        let (first, end) = span.map_or((0., 0.), |span| (span.start, span.end));
        // SAFETY: the demuxer and both codec contexts stay on their owning worker.
        if unsafe {
            xvp_decoder_seek(
                self.native.as_ptr(),
                start,
                preroll,
                first,
                end,
                verify_rpza,
            )
        } < 0
        {
            return Err(self.reader.failure.unwrap_or(-3));
        }
        Ok(())
    }
    /// Decode one bounded window before an exact local picture. Keep
    /// only measured pictures and never reuse a window after a mismatch.
    /// A miss falls back to the ordinary seek path.
    pub fn reverse_picture(
        &mut self,
        target: f64,
        cache: &mut std::collections::VecDeque<Sample>,
        tx: &std::sync::mpsc::SyncSender<super::Event>,
    ) -> Option<Sample> {
        use xvp_core::reverse::{Decision, Window};
        if self.compositor.is_some()
            || self.embedded_subtitles
            || self.second_delay.is_some()
            || self.reader.captions.is_some()
            || target <= 0.
        {
            return None;
        }
        let matches = |s: &Sample| (s.pts - target).abs() <= 0.0000011;
        if cache.back().is_some_and(matches) {
            return cache.pop_back();
        }
        cache.clear();
        // Window edges are exclusive. Include the requested PTS itself.
        let mut window = Window::new(0., target + 0.000002)?;
        let start = window.seek_time().max(target - self.reverse_lookback);
        self.reverse_lookback = 1.;
        self.seek(start).ok()?;
        for _ in 0..4096 {
            if self.reader.cancelled.load(Ordering::Acquire) {
                return None;
            }
            self.fill(start, tx).ok()?;
            let frame = self.pending.take()?;
            if frame.video == 0 {
                continue;
            }
            if frame.measured_pts == 0 {
                return None;
            }
            match window.push(frame.pts * 1e6, frame.size.try_into().ok()?)? {
                Decision::Keep(retire) => {
                    cache.drain(..retire);
                    if matches(&frame) {
                        self.reverse_lookback = window.lookback().unwrap_or(1.);
                        return Some(frame);
                    }
                    cache.push_back(frame);
                }
                Decision::Ignore => {}
                Decision::Stop => return None,
            }
        }
        None
    }

    /// Decode the preceding window on the same local worker while serving
    /// exact cache hits. Keep both windows under the original byte cap.
    /// A superseding seek stays in the mailbox for normal delivery.
    pub fn prime_reverse(
        &mut self,
        live: &mut std::collections::VecDeque<Sample>,
        requests: &xvp_native::Latest<super::Seek>,
        current: &mut super::Seek,
        length: f64,
    ) {
        use xvp_core::reverse::{Decision, Window};
        if !self.reader.input.is_file() || live.iter().any(|f| f.video != 1) {
            return;
        }
        let Some(edge) = live.front().map(|f| f.pts) else {
            return;
        };
        let Some(mut window) = Window::new(0., edge) else {
            return;
        };
        let start = (edge - self.reverse_lookback).max(0.);
        let mut next = std::collections::VecDeque::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
        if self.seek(start).is_err() {
            return;
        }
        // A speculative pass must never publish side events to the player.
        let (silent, receiver) = std::sync::mpsc::sync_channel(0);
        drop(receiver);
        for _ in 0..4096 {
            if self.reader.cancelled.load(Ordering::Acquire)
                || std::time::Instant::now() >= deadline
            {
                return;
            }
            if let Some(frame) = live.back() {
                if let Some(hit) =
                    requests.newer_if(|r| r.reverse && (r.target - frame.pts).abs() <= 0.0000011)
                {
                    *current = hit;
                    let Some(frame) = live.pop_back() else { return };
                    if current
                        .output
                        .send(super::Event::Frame(frame, length, false))
                        .is_err()
                    {
                        return;
                    }
                } else if requests.pending_within(std::time::Duration::ZERO) {
                    return;
                }
            }
            if self.fill_step(start, &silent, true).is_err() || self.ended {
                return;
            }
            let Some(frame) = self.pending.take() else {
                continue;
            };
            if frame.video == 0 {
                continue;
            }
            if frame.measured_pts == 0 || frame.video != 1 || frame.size <= 0 {
                return;
            }
            let bytes = live.iter().map(|f| f.size as usize).sum();
            match window.push_reserving(frame.pts * 1e6, frame.size as usize, live.len(), bytes) {
                Some(Decision::Keep(retire)) => {
                    next.drain(..retire);
                    next.push_back(frame);
                }
                Some(Decision::Ignore) => {}
                Some(Decision::Stop) if (frame.pts - edge).abs() <= 0.0000011 => {
                    next.append(live);
                    *live = next;
                    return;
                }
                _ => return,
            }
        }
    }

    pub fn fill(
        &mut self,
        target: f64,
        tx: &std::sync::mpsc::SyncSender<super::Event>,
    ) -> Result<()> {
        self.fill_step(target, tx, false)
    }

    fn fill_step(
        &mut self,
        target: f64,
        tx: &std::sync::mpsc::SyncSender<super::Event>,
        cooperative: bool,
    ) -> Result<()> {
        while self.pending.is_none() {
            if let Some(pitch) = &mut self.pitch
                && let Some(audio) = pitch.ready()?
            {
                self.pending = Some(audio);
                break;
            }
            if self.ended {
                break;
            }
            let mut sample = Sample::default();
            let delay = self.sync.seconds();
            let captions = self.caption_delay().unwrap_or_default();
            let advance = caption_lookahead(
                self.reader.input.length.is_some(),
                captions.min(self.second_delay.unwrap_or_default()),
            );
            // SAFETY: native is uniquely owned by self and sample is writable.
            let status = unsafe {
                xvp_decoder_next(
                    self.native.as_ptr(),
                    &mut sample,
                    target,
                    delay,
                    advance,
                    cooperative.into(),
                )
            };
            self.changed |= self.reader.input.recovered();
            if let Some(code) = self.reader.failure
                && !drain_before_failure(advance, status, code)
            {
                return Err(code);
            }
            match status {
                PREROLL if cooperative => return Ok(()),
                0 => {
                    if self
                        .reader
                        .fields
                        .as_ref()
                        .is_some_and(|fields| !fields.complete())
                    {
                        return Err(-4);
                    }
                    if let Some((next, options)) = self.reader.input.continuation() {
                        *self = Self::open(next, self.reader.cancelled.clone(), target, &options)?;
                        self.changed = true;
                    } else {
                        if let Some(pitch) = &mut self.pitch {
                            pitch.finish()?;
                        }
                        self.ended = true;
                    }
                }
                1 if sample.pts.is_finite() && !sample.buffer.is_null() => {
                    self.damage.decoded();
                    if sample.video == 0 && !self.audio.accept(sample.pts, sample.duration, delay) {
                        continue;
                    }
                    if sample.pts + sample.duration > target {
                        if sample.video != 0
                            && let Some(cc) = &mut self.reader.captions
                        {
                            let mut screens = std::collections::BTreeMap::new();
                            let reset = cc.take(|service, text| {
                                screens.insert(service.instream_id(), text);
                            });
                            if reset || !screens.is_empty() {
                                let data = super::json(
                                    serde_json::json!({"reset":reset,"screens":screens}),
                                )?;
                                tx.send(super::Event::Screen(sample.pts, data))
                                    .map_err(|_| -5)?;
                            }
                        }
                        if sample.video != 0
                            && let Some(frames) = &mut self.frames
                        {
                            if sample.turn(frames) {
                                self.turns.decoded();
                            } else if self.turns.skip() {
                                continue;
                            } else {
                                return Err(-4);
                            }
                        }
                        if sample.video != 0
                            && let Some(compositor) = &mut self.compositor
                        {
                            let native = self.native.as_ptr();
                            let (buffer, pts, matrix) = (sample.buffer, sample.pts, sample.matrix);
                            let hardware = sample.video == HARDWARE && self.frames.is_none();
                            // Never modify a surface that VideoToolbox may keep
                            // as a reference. Copy it first, and only once the
                            // compositor has something to draw on this picture.
                            let private = |buffer: &mut *mut c_void| {
                                // SAFETY: The decoder and the sample are owned
                                // by this worker. The adapter replaces the
                                // buffer with one it retains for the sample, or
                                // fails and leaves the sample as it was.
                                let copied =
                                    unsafe { xvp_private_picture(native, &mut sample) } == 0;
                                *buffer = sample.buffer;
                                copied
                            };
                            if compositor.render(buffer, pts, matrix, hardware, private) {
                                sample.video += 2;
                            }
                        }
                        if sample.video == 0 {
                            if let Some(pitch) = &mut self.pitch {
                                pitch.submit(sample)?;
                                continue;
                            }
                            while let Some((at, title)) =
                                self.reader.input.radio_title(sample.pts - delay + 0.000001)
                            {
                                tx.send(super::Event::RadioTitle(
                                    at + delay,
                                    super::json(title.into())?,
                                ))
                                .map_err(|_| -5)?;
                            }
                        }
                        self.pending = Some(sample);
                    }
                }
                2 | SECOND_SUBTITLE
                    if !sample.text.is_null() && (1..=16384).contains(&sample.size) =>
                {
                    // SAFETY: borrowed from the current packet until the next decoder call.
                    let bytes =
                        unsafe { std::slice::from_raw_parts(sample.text, sample.size as usize) };
                    let end = sample.pts + sample.duration;
                    // Send raw times to both displays. They each apply the
                    // correction exactly once, including after a later edit.
                    let second = status == SECOND_SUBTITLE;
                    let delay = if second {
                        self.second_delay.unwrap_or_default()
                    } else {
                        captions
                    };
                    if cue_needed(end, target, delay)
                        && sample.pts.is_finite()
                        && let Ok(raw) = std::str::from_utf8(bytes)
                    {
                        if !second && let Some(compositor) = &mut self.compositor {
                            compositor.packet(raw, sample.ass != 0, sample.pts, sample.duration);
                        }
                        let Some(text) = xvp_core::captions::packet(raw, sample.ass != 0) else {
                            continue;
                        };
                        tx.send(super::Event::Caption(
                            super::json(
                                serde_json::json!({"start":sample.pts,"end":end,"text":text}),
                            )?,
                            second,
                        ))
                        .map_err(|_| -5)?;
                    }
                }
                3 => {
                    if let Some(compositor) = &mut self.compositor {
                        compositor.bitmap(self.native.as_ptr(), sample.pts, sample.duration);
                    }
                }
                // The adapter skipped a damaged packet or frame, or produced
                // an unusable sample. Continue until the budget runs out.
                HARDWARE_LOST => return Err(HARDWARE_LOST),
                1 | DAMAGE if self.damage.skip() => {}
                _ => return Err(-4),
            }
        }
        Ok(())
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: unique successful open. Reader drops after the destructor.
        unsafe { xvp_decoder_free(self.native.as_ptr()) }
    }
}
#[repr(C)]
#[derive(Default)]
struct MediaInfo {
    codec: *const std::ffi::c_char,
    language: *const std::ffi::c_char,
    title: *const std::ffi::c_char,
    kind: i32,
    width: i32,
    height: i32,
    channels: i32,
    rate: i32,
    selected: i32,
    flags: i32,
    start: f64,
    end: f64,
}

/// How to hold the pictures of a stream. A negative index means the video that plays. A turn
/// of the `whole` movie does not count, as in the player of the system.
fn orientation(native: NonNull<c_void>, index: i32, whole: Orientation) -> Orientation {
    let mut numbers = [0; 4];
    // SAFETY: The decoder is alive, and there is room for the four numbers.
    let known = unsafe { xvp_decoder_matrix(native.as_ptr(), index, &mut numbers) } != 0;
    // FFmpeg says nothing if both turns together are none.
    let both = if known {
        Orientation::of_matrix(numbers)
    } else {
        Some(Orientation::default())
    };
    both.map_or_else(Orientation::default, |both| both.without(whole))
}

// Only called on FFmpeg dictionary values, which are NUL-terminated and
// owned by the decoder. Limit the copy before sending metadata to the UI.
fn label(ptr: *const std::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: Non-null, NUL-terminated and owned by the decoder, as above.
    let bytes = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_bytes();
    String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).into_owned()
}

impl Decoder {
    pub fn dash_info(&self) -> Option<serde_json::Value> {
        self.reader.input.dash_info()
    }

    // No application identifiers, freeform comments or locations. Never
    // expand a picture into JSON on the playback path.
    pub fn tags(&self) -> Option<serde_json::Value> {
        if self.role == Role::Sound {
            return None;
        }
        let mut tags = serde_json::Map::new();
        for key in [
            c"title",
            c"artist",
            c"album",
            c"album_artist",
            c"composer",
            c"genre",
            c"date",
            c"track",
            c"disc",
            c"copyright",
        ] {
            // SAFETY: Decoder and key are live throughout the synchronous
            // lookup and copy. No demuxer call can invalidate the value.
            let value = label(unsafe { xvp_decoder_tag(self.native.as_ptr(), key.as_ptr()) });
            if !value.is_empty() {
                tags.insert(key.to_string_lossy().into_owned(), value.into());
            }
        }
        (!tags.is_empty()).then_some(tags.into())
    }

    pub fn artwork(&self) -> Option<serde_json::Value> {
        use base64::Engine;
        if self.role == Role::Sound {
            return None;
        }
        let mut length = 0;
        // SAFETY: Unique live decoder and writable length for this call.
        let ptr = unsafe { xvp_decoder_cover(self.native.as_ptr(), &mut length) };
        if ptr.is_null() || !(1..=2 * 1024 * 1024).contains(&length) {
            return None;
        }
        // SAFETY: The attached AVPacket owns this many initialized bytes.
        // No decoder operation runs until after the synchronous copy.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, length as usize) };
        let mime = xvp_core::artwork::mime(bytes)?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        Some(serde_json::json!({"mimeType":mime,"data":data}))
    }

    pub fn inventory(
        &self,
        tracks: &mut Vec<serde_json::Value>,
        chapters: &mut Vec<serde_json::Value>,
    ) {
        for index in 0..64 {
            let mut item = MediaInfo::default();
            // SAFETY: caller owns decoder and the writable output for this call.
            if unsafe { xvp_decoder_info(self.native.as_ptr(), 0, index, &mut item) } == 0 {
                break;
            }
            if (self.role == Role::Sound && item.kind != 2)
                || (self.role == Role::Picture && item.kind == 2)
            {
                continue;
            }
            let kind = match item.kind {
                1 => "video",
                2 => "audio",
                3 => "subtitle",
                _ => continue,
            };
            if item.flags & 0x400 != 0 {
                continue;
            }
            let codec = label(item.codec);
            // AV_DISPOSITION_VISUAL_IMPAIRED. Never infer narration from a
            // translated title, the default flag or the order of the mixes.
            let describes_video = item.kind == 2 && item.flags & (1 << 8) != 0;
            let id = if self.external_sound {
                index + EXTERNAL_TRACK as u32
            } else {
                index
            };
            let upright = orientation(self.native, index as i32, self.whole);
            let (width, height) = upright.turned((item.width, item.height));
            tracks.push(serde_json::json!({
                "id":id, "kind":kind, "codec":codec,
                "title":label(item.title), "language":label(item.language),
                "width":width,"height":height,"channels":item.channels,"sampleRate":item.rate,
                "selected":item.selected!=0,"isDefault":item.flags & 1 !=0,"forced":item.flags & 64 !=0,
                "describesVideo":describes_video
            }));
        }
        if self.role == Role::Sound {
            return;
        }
        for index in 0..512 {
            let mut item = MediaInfo::default();
            // SAFETY: chapter lookup uses the same synchronous contract.
            if unsafe { xvp_decoder_info(self.native.as_ptr(), 1, index, &mut item) } == 0 {
                break;
            }
            if item.start.is_finite()
                && item.end.is_finite()
                && item.start >= 0.
                && item.end >= item.start
            {
                chapters.push(serde_json::json!({"title":label(item.title),"start":item.start,"end":item.end}));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::Custom;

    #[test]
    fn caption_lookahead_drains_only_valid_output_before_a_transient_error() {
        for error in [crate::NETWORK, 408, 503] {
            for output in 1..=3 {
                assert!(drain_before_failure(1.5, output, error));
                assert!(!drain_before_failure(0., output, error));
            }
            for terminal in [-1, 0, DAMAGE] {
                assert!(!drain_before_failure(1.5, terminal, error));
            }
        }
        for error in [-8, -5, -1, 401, 403, 404, 410, 416] {
            assert!(!drain_before_failure(1.5, 1, error));
        }
    }

    #[test]
    fn embedded_seek_compares_end_on_the_caption_clock() {
        assert!(cue_needed(1.8, 2.5, 1.5));
        assert!(!cue_needed(1.8, 2.5, 0.));
        assert!(!cue_needed(1.8, 1., -1.5));
        assert!(cue_needed(3.9, 1., -1.5));
        assert!(!cue_needed(2., 3., 1.));
        assert!(!cue_needed(f64::INFINITY, 3., 1.));
    }

    #[test]
    fn unindexed_video_seeks_before_initial_dts_and_shares_caption_history() {
        // The TS matrix clip starts at 1.462 s, but the IDR decodes at 1.4 s.
        assert!(1.462 + video_preroll(3.25, 3.25) < 1.4);
        assert_eq!(video_preroll(30., seek_start(30., 0.125, None)), 25.);
        assert_eq!(video_preroll(30., seek_start(30., 0., Some(1.5))), 23.5);
        assert_eq!(video_preroll(30., seek_start(30., 0., Some(60.))), 20.);
    }

    #[test]
    fn recovery_is_bounded_and_live_sources_never_wait_for_captions() {
        assert_eq!(seek_start(30., 0.125, None), 29.875);
        assert_eq!(seek_start(30., 0., Some(1.5)), 23.5);
        assert_eq!(seek_start(30., 0., Some(60.)), 20.);
        assert_eq!(seek_start(2., 0., Some(60.)), 0.);
        assert_eq!(seek_start(30., 0., Some(-1.5)), 25.);
        assert_eq!(caption_lookahead(false, -1.5), 0.);
        assert_eq!(caption_lookahead(true, 0.), 0.);
        assert_eq!(caption_lookahead(true, 1.5), 0.);
        assert_eq!(caption_lookahead(true, -1.5), 1.6);
        assert_eq!(caption_lookahead(true, -60.), 2.);
    }

    #[test]
    fn avio_stages_short_reads_and_preserves_the_seek_buffer_at_eof() {
        extern "C" fn short_read(_: *mut c_void, _: u64, out: *mut u8, size: i32) -> i32 {
            // SAFETY: Custom::read passes the exclusive, initialized slice for this call.
            let bytes = unsafe { std::slice::from_raw_parts_mut(out, size as usize) };
            if size as usize != READ_CHUNK || bytes.iter().any(|&byte| byte != 0) {
                return -1;
            }
            bytes[0] = 42;
            1
        }
        extern "C" fn release(_: *mut c_void) {}
        let mut reader = Reader {
            mix: None,
            movie: None,
            scratch: vec![0; READ_CHUNK].into_boxed_slice(),
            input: Input::custom(Custom {
                context: ptr::null_mut(),
                length: (READ_CHUNK + 1) as u64,
                read: short_read,
                release,
            }),
            equalizer: crate::equalizer::Equalizer::new(Arc::default()),
            silence: None,
            rpza: None,
            mapping: None,
            fields: None,
            captions: None,
            splice: Default::default(),
            offset: 0,
            cancelled: Arc::default(),
            failure: None,
        };
        let mut out = vec![0xff; READ_CHUNK + 1];
        // SAFETY: Both allocations remain exclusively borrowed until read returns.
        let count = unsafe {
            read(
                ptr::from_mut(&mut reader).cast(),
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        assert_eq!((count, reader.offset, out[0]), (1, 1, 42));
        assert!(out[1..].iter().all(|&byte| byte == 0xff));
        reader.offset = (READ_CHUNK + 1) as u64;
        let previous = out.clone();
        // SAFETY: Same buffers as above. FFmpeg retries a seek in the
        // previous window after this read, without calling read again.
        let eof = unsafe {
            read(
                ptr::from_mut(&mut reader).cast(),
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        assert_eq!(eof, -541478725);
        assert_eq!(out, previous);
    }
}
