//! Corroborate a longer movie timeline when a demuxer reports only decode time.
//! This is a timing check on already available metadata, not a media reader.

use crate::display::Orientation;

/// Maximum complete movie box accepted, including its header.
pub const MAX_MOOV_BYTES: usize = 1024 * 1024;

/// Return a corrected presentation end in seconds for one nonfragmented video
/// track with a single, untrimmed, unit-rate edit. Supply exactly one complete
/// `moov` box. Missing evidence, unsupported layouts and disagreement leave the
/// caller's estimate untouched. No sample expansion, allocation or I/O.
pub fn presentation_end(moov: &[u8], estimated_seconds: f64) -> Option<f64> {
    inspect(moov, estimated_seconds, |_, _, _| {})
}

fn inspect(
    mut moov: &[u8],
    estimated_seconds: f64,
    mut visit: impl FnMut(i64, i64, i64),
) -> Option<f64> {
    if moov.len() > MAX_MOOV_BYTES || !estimated_seconds.is_finite() || estimated_seconds <= 0. {
        return None;
    }
    let (b"moov", movie) = atom(&mut moov)? else {
        return None;
    };
    if !moov.is_empty() {
        return None;
    }
    let (movie_scale, duration) = header(child(movie, b"mvhd")?, 100, false)?;
    let track = child(movie, b"trak")?;
    let (_, track_duration) = header(child(track, b"tkhd")?, 84, true)?;
    let (edit_duration, origin) = edit(child(child(track, b"edts")?, b"elst")?)?;
    if duration != track_duration || duration != edit_duration {
        return None;
    }
    let media = child(track, b"mdia")?;
    let handler = child(media, b"hdlr")?;
    if handler.len() < 24 || word(handler, 0)? != 0 || handler.get(8..12)? != b"vide" {
        return None;
    }
    let (scale, decoded) = header(child(media, b"mdhd")?, 24, false)?;
    // FFmpeg reports AVFormatContext.duration in whole microseconds.
    let estimate = decoded as f64 / scale as f64;
    let seconds = duration as f64 / movie_scale as f64;
    if (estimate - estimated_seconds).abs() > 0.000_001 || seconds <= estimated_seconds {
        return None;
    }
    let tables = child(child(media, b"minf")?, b"stbl")?;
    let (first, end, decode_end) = timeline(tables, |pts, step, count| {
        // A validated timeline cannot precede the edit origin.
        if pts >= origin {
            visit(pts - origin, step, count);
        }
    })?;
    let presented = end.checked_sub(origin)?;
    (first == origin
        && decoded == decode_end
        && presented > decoded
        && presented.checked_mul(movie_scale)? == duration.checked_mul(scale)?)
    .then_some(seconds)
}

/// A movie for which decode duration and presentation duration provably differ.
/// Keep only the bounded box, never an expanded entry per picture.
pub struct PresentationTimeline {
    movie: Vec<u8>,
    estimate: f64,
    scale: i64,
    end: f64,
}

impl PresentationTimeline {
    /// Validated end of the last picture, in seconds.
    pub fn end(&self) -> f64 {
        self.end
    }

    /// Presentation interval covering a seek. Decode order can differ from
    /// display order, so inspect the two neighbours in *every* timing run.
    pub fn picture_at(&self, seconds: f64) -> Option<std::ops::Range<f64>> {
        if !(0.0..self.end).contains(&seconds) {
            return None;
        }
        let scale = self.scale as f64;
        let ticks = seconds * scale;
        // A decimal boundary such as 0.68 may be just below an integral tick.
        let target = (ticks + ticks * f64::EPSILON) as i64;
        let mut start = None;
        let mut end = self.end;
        inspect(&self.movie, self.estimate, |first, step, count| {
            if target < first {
                end = end.min(first as f64 / scale);
                return;
            }
            let index = ((target - first) / step).min(count - 1);
            let at = first + index * step;
            start = Some(start.map_or(at, |prior: i64| prior.max(at)));
            if index + 1 < count {
                end = end.min((at + step) as f64 / scale);
            }
        })?;
        let from = start? as f64 / scale;
        (from < end).then_some(from..end)
    }
}

/// A forward cursor over the sparse ranges visited by one file probe.
pub struct MovieProbe {
    size: u64,
    next: u64,
    header: Vec<u8>,
    movie: Vec<u8>,
    remaining: usize,
    media: bool,
    boxes: usize,
    failed: bool,
}

/// Seek history for a complete, single-track movie. Keep at most 32 KiB of
/// sync times, never the expanded presentation or decode timeline.
#[derive(Default)]
pub struct CompositionHistory {
    lead: f64,
    sync: Vec<f64>,
}

impl CompositionHistory {
    /// Keep a conservative decode margin before the requested picture, but
    /// don't cross a proven independent picture that already covers it.
    pub fn start(&self, picture: f64) -> f64 {
        let early = (picture - self.lead).max(0.);
        let count = self.sync.partition_point(|&time| time <= picture);
        match count.checked_sub(1) {
            Some(i) => early.max(self.sync[i]),
            None => early,
        }
    }
}

// Only a single untrimmed AVC edit with unsigned offsets. A sync entry
// must start its presentation group, with no reordered samples crossing
// either boundary. An incomplete or inconsistent index disables the shortcut.
fn sync_times(
    track: &[u8],
    tables: &[u8],
    scale: i64,
    decoded: i64,
    lead: f64,
) -> Option<Vec<f64>> {
    let (_, origin) = edit(child(child(track, b"edts")?, b"elst")?)?;
    let description = child(tables, b"stsd")?;
    let mut entry = description.get(8..)?;
    if word(description, 0)? != 0
        || word(description, 4)? != 1
        || atom(&mut entry)?.0 != b"avc1"
        || !entry.is_empty()
        || word(child(tables, b"ctts")?, 0)? != 0
    {
        return None;
    }
    let index = child(tables, b"stss")?;
    let count = word(index, 4)? as usize;
    if !(2..=4096).contains(&count)
        || index.len() != 8 + count * 4
        || word(index, 0)? != 0
        || word(index, 8)? != 1
    {
        return None;
    }
    let mut keys = index[8..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&key| i64::from(u32::from_be_bytes(key)))
        .peekable();
    let mut times = Vec::with_capacity(count);
    let mut sample = 1;
    let mut latest = -1;
    let mut group = origin;
    let mut valid = true;
    let (first, end, total) = timeline(tables, |pts, step, n| {
        if !valid {
            return;
        }
        let mut cursor = sample;
        while let Some(&next) = keys.peek().filter(|&&key| key < sample + n) {
            if next < cursor {
                valid = false;
                return;
            }
            // Inside one timing run, all intermediate pictures increase
            // by the same step. The two endpoints bound the whole range.
            let at = pts + (next - sample) * step;
            if latest >= at || at < origin || (next > cursor && pts < group) {
                valid = false;
                return;
            }
            let seconds = (at - origin) as f64 / scale as f64;
            if times
                .last()
                .is_some_and(|&prev| seconds - prev <= lead + 0.000_001)
            {
                valid = false;
                return;
            }
            times.push(seconds);
            group = at;
            latest = at;
            cursor = next + 1;
            keys.next();
        }
        if pts + (cursor - sample) * step < group {
            valid = false;
        }
        latest = latest.max(pts + (n - 1) * step);
        sample += n;
    })?;
    (valid
        && first == origin
        && total == decoded
        && end.checked_sub(first)? == decoded
        && times.len() == count
        && times[0] == 0.)
        .then_some(times)
}

impl MovieProbe {
    /// Use the length of one seekable source, in bytes.
    pub fn new(size: u64) -> Self {
        Self {
            size,
            next: 0,
            header: Vec::new(),
            movie: Vec::new(),
            remaining: 0,
            media: false,
            boxes: 0,
            failed: false,
        }
    }

    /// Offer a bounded read already made for demuxing, at its absolute offset.
    pub fn observe(&mut self, offset: u64, data: &[u8]) {
        if !self.failed && self.consume(offset, data).is_none() {
            self.failed = true;
        }
    }

    /// Largest positive PTS minus DTS for a single indexed video track.
    /// A decoder can reorder pictures even when a remux has no composition
    /// offsets. Never seek into an earlier GOP on decoder delay alone.
    pub fn composition_preroll(&self) -> Option<f64> {
        if self.failed || self.remaining != 0 || !self.media {
            return None;
        }
        let (_, movie) = atom(&mut self.movie.as_slice())?;
        let media = child(child(movie, b"trak")?, b"mdia")?;
        if child(media, b"hdlr")?.get(8..12)? != b"vide" {
            return None;
        }
        let (scale, _) = header(child(media, b"mdhd")?, 24, false)?;
        let tables = child(child(media, b"minf")?, b"stbl")?;
        let mut dts = 0;
        let mut lead = 0;
        timeline(tables, |pts, step, count| {
            // timeline checks each product and sum before calling visit.
            lead = lead.max(pts - dts);
            dts += step * count;
        })?;
        let seconds = lead as f64 / scale as f64;
        (seconds > 0. && seconds <= 1.).then_some(seconds)
    }

    /// How the header of the movie turns all pictures. Players only follow the headers of
    /// the tracks, but a demuxer can mix up both.
    pub fn orientation(&self) -> Option<Orientation> {
        let (_, mut movie) = atom(&mut self.movie.as_slice())?;
        let header = loop {
            if let (b"mvhd", body) = atom(&mut movie)? {
                break body;
            }
        };
        let matrix = if *header.first()? == 1 { 48 } else { 36 };
        let mut numbers = [0; 4];
        for (number, place) in numbers.iter_mut().zip([0, 1, 3, 4]) {
            *number = word(header, matrix + 4 * place)?.cast_signed();
        }
        Orientation::of_matrix(numbers)
    }

    /// Missing sync evidence keeps the original maximum composition offset.
    pub fn composition_history(&self) -> CompositionHistory {
        let Some(lead) = self.composition_preroll() else {
            return CompositionHistory::default();
        };
        let sync = self.sync_index(lead).unwrap_or_default();
        CompositionHistory { lead, sync }
    }

    fn sync_index(&self, lead: f64) -> Option<Vec<f64>> {
        let (_, movie) = atom(&mut self.movie.as_slice())?;
        let track = child(movie, b"trak")?;
        let media = child(track, b"mdia")?;
        let (scale, decoded) = header(child(media, b"mdhd")?, 24, false)?;
        let (movie_scale, duration) = header(child(movie, b"mvhd")?, 100, false)?;
        let (edit_duration, _) = edit(child(child(track, b"edts")?, b"elst")?)?;
        if edit_duration != duration
            || decoded.checked_mul(movie_scale)? != duration.checked_mul(scale)?
        {
            return None;
        }
        let tables = child(child(media, b"minf")?, b"stbl")?;
        sync_times(track, tables, scale, decoded, lead)
    }

    /// Correct only a complete, verified, unfragmented movie.
    pub fn end(&self, estimate: f64) -> Option<f64> {
        if self.failed
            || self.next != self.size
            || !self.header.is_empty()
            || self.remaining != 0
            || !self.media
        {
            return None;
        }
        presentation_end(&self.movie, estimate)
    }

    /// Retain the timing information only for a corroborated correction.
    pub fn finish(self, estimate: f64) -> Option<PresentationTimeline> {
        let end = self.end(estimate)?;
        let (_, movie) = atom(&mut self.movie.as_slice())?;
        let media = child(child(movie, b"trak")?, b"mdia")?;
        let (scale, _) = header(child(media, b"mdhd")?, 24, false)?;
        Some(PresentationTimeline {
            movie: self.movie,
            estimate,
            scale,
            end,
        })
    }
}

impl MovieProbe {
    fn consume(&mut self, offset: u64, data: &[u8]) -> Option<()> {
        let start = offset;
        let end = start.checked_add(data.len() as u64)?;
        if end > self.size {
            return None;
        }
        // Overlapping reads can cover the same bytes more than once.
        while start <= self.next && self.next < end {
            let bytes = data.get((self.next - start) as usize..)?;
            if self.remaining > 0 {
                let take = bytes.len().min(self.remaining);
                self.movie.extend_from_slice(&bytes[..take]);
                self.next += take as u64;
                self.remaining -= take;
                continue;
            }
            let need = if self.header.len() < 8 { 8 } else { 16 };
            let take = bytes.len().min(need - self.header.len());
            self.header.extend_from_slice(&bytes[..take]);
            self.next += take as u64;
            if self.header.len() < need {
                break;
            }
            let count = u32::from_be_bytes(self.header[..4].try_into().ok()?);
            if count == 1 && need == 8 {
                continue;
            }
            self.boxes += 1;
            if self.boxes > 256 {
                return None;
            }
            let len = match count {
                0 => self.size - self.next + need as u64,
                1 => u64::from_be_bytes(self.header[8..16].try_into().ok()?),
                n => u64::from(n),
            };
            let payload = len.checked_sub(need as u64)?;
            if payload > self.size - self.next {
                return None;
            }
            match &self.header[4..8] {
                b"moov" => {
                    if !self.movie.is_empty() || len > MAX_MOOV_BYTES as u64 {
                        return None;
                    }
                    self.movie.try_reserve_exact(len as usize).ok()?;
                    self.movie.extend_from_slice(&self.header);
                    self.remaining = payload as usize;
                }
                b"moof" | b"mfra" | b"styp" | b"sidx" => return None,
                kind => {
                    self.media |= kind == b"mdat" && payload > 0;
                    self.next += payload;
                }
            }
            self.header.clear();
        }
        Some(())
    }
}

fn word(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(offset..)?.first_chunk()?))
}

fn atom<'a>(input: &mut &'a [u8]) -> Option<(&'a [u8; 4], &'a [u8])> {
    let tag = input.get(4..)?.first_chunk()?;
    let (header, size) = match word(input, 0)? {
        0 => return None, // An open-ended size needs the enclosing file.
        1 => (
            16,
            usize::try_from(u64::from_be_bytes(*input.get(8..)?.first_chunk()?)).ok()?,
        ),
        n => (8, n as usize),
    };
    let (body, rest) = input.split_at_checked(size)?;
    *input = rest;
    Some((tag, body.get(header..)?))
}

// Inspect the whole sibling list, including any malformed tail or duplicate
// after the wanted box. The caller follows a fixed number of container levels.
fn child<'a>(mut data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = None;
    while !data.is_empty() {
        let (tag, body) = atom(&mut data)?;
        if matches!(tag, b"mvex" | b"moof" | b"cslg" | b"stz2")
            || (tag == name && found.replace(body).is_some())
        {
            return None;
        }
    }
    found
}

fn duration(data: &[u8], offset: usize, wide: bool) -> Option<i64> {
    let ticks = if wide {
        i64::from_be_bytes(*data.get(offset..)?.first_chunk()?)
    } else {
        let value = word(data, offset)?;
        if value == u32::MAX {
            return None;
        }
        i64::from(value)
    };
    (ticks > 0).then_some(ticks)
}

// mvhd and mdhd have a timescale where tkhd has a track ID and a reserved
// word. Version 1 widens the two dates and the duration to 64 bits.
fn header(data: &[u8], size: usize, track: bool) -> Option<(i64, i64)> {
    let wide = match *data.first()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let flags = word(data, 0)? & 0x00ff_ffff;
    if data.len() != size + if wide { 12 } else { 0 }
        || (if track { flags & 3 != 3 } else { flags != 0 })
    {
        return None;
    }
    let field = if wide { 20 } else { 12 };
    let id_or_scale = word(data, field)?;
    let ticks = duration(data, field + if track { 8 } else { 4 }, wide)?;
    (id_or_scale > 0).then_some((i64::from(id_or_scale), ticks))
}

fn edit(data: &[u8]) -> Option<(i64, i64)> {
    if word(data, 4)? != 1 {
        return None;
    }
    let (wide, origin) = match (word(data, 0)?, data.len()) {
        (0, 20) => (false, i64::from(word(data, 12)? as i32)),
        (0x0100_0000, 28) => (true, i64::from_be_bytes(*data.get(16..)?.first_chunk()?)),
        _ => return None,
    };
    if origin < 0 || word(data, data.len() - 4)? != 0x0001_0000 {
        return None;
    }
    Some((duration(data, 8, wide)?, origin))
}

fn sample_count(data: &[u8]) -> Option<u32> {
    let count = word(data, 8)?;
    let variable = word(data, 4)? == 0;
    let sizes = data.get(12..)?;
    let expected = if variable {
        (count as usize).checked_mul(4)?
    } else {
        0
    };
    (word(data, 0)? == 0 && count > 0 && sizes.len() == expected).then_some(count)
}

fn runs(data: &[u8]) -> Option<&[u8]> {
    let entries = data.get(8..)?;
    (entries.len() == (word(data, 4)? as usize).checked_mul(8)?).then_some(entries)
}

fn next_run(entries: &mut &[u8]) -> Option<(u32, u32)> {
    let (entry, rest) = entries.split_at_checked(8)?;
    *entries = rest;
    let count = word(entry, 0)?;
    (count > 0).then_some((count, word(entry, 4)?))
}

// Intersect the two run-length tables. Within each intersection PTS increases
// by a constant delta, so its endpoints suffice regardless of sample count.
// Only the last *displayed* picture uses its own decode duration for the end.
fn timeline(tables: &[u8], mut visit: impl FnMut(i64, i64, i64)) -> Option<(i64, i64, i64)> {
    let mut remaining = sample_count(child(tables, b"stsz")?)?;
    let stts = child(tables, b"stts")?;
    let ctts = child(tables, b"ctts")?;
    let signed = match word(ctts, 0)? {
        0 => false,
        0x0100_0000 => true,
        _ => return None,
    };
    if word(stts, 0)? != 0 {
        return None;
    }
    let mut times = runs(stts)?;
    let mut offsets = runs(ctts)?;
    let (mut steps, mut delta) = (0, 0);
    let (mut shifts, mut offset) = (0, 0);
    let (mut first, mut last, mut end, mut dts) = (i64::MAX, -1, 0, 0_i64);
    while remaining > 0 {
        if steps == 0 {
            (steps, delta) = next_run(&mut times)?;
            if delta == 0 {
                return None;
            }
        }
        if shifts == 0 {
            let (count, value) = next_run(&mut offsets)?;
            // The pinned MOV reader uses signed 32-bit run lengths and
            // offsets even for version zero. Decline an extension when it
            // would skip the run or interpret our offset as negative.
            i32::try_from(count).ok()?;
            shifts = count;
            offset = if signed {
                i64::from(value as i32)
            } else {
                i64::from(i32::try_from(value).ok()?)
            };
        }
        let n = steps.min(shifts);
        remaining = remaining.checked_sub(n)?;
        steps -= n;
        shifts -= n;
        let run_start = dts.checked_add(offset)?;
        first = first.min(run_start);
        dts = dts.checked_add(i64::from(n).checked_mul(i64::from(delta))?)?;
        let run_end = dts.checked_add(offset)?;
        visit(run_start, i64::from(delta), i64::from(n));
        let pts = run_end.checked_sub(i64::from(delta))?;
        if pts == last {
            return None;
        }
        if pts > last {
            last = pts;
            end = run_end;
        }
    }
    (steps == 0 && shifts == 0 && times.is_empty() && offsets.is_empty())
        .then_some((first, end, dts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_overlap_and_missing_ranges() {
        let file = include_bytes!("../../../testdata/Variable.mp4");
        for stride in [1, 7, 32, 4096] {
            let mut probe = MovieProbe::new(file.len() as u64);
            for start in (0..file.len()).step_by(stride) {
                probe.observe(
                    start as u64,
                    &file[start..(start + stride + 1).min(file.len())],
                );
            }
            assert_eq!(probe.end(0.64), Some(0.96));
            probe.observe(u64::MAX, &[0]);
            assert_eq!(probe.end(0.64), None);
        }
        let mut sparse = MovieProbe::new(file.len() as u64);
        sparse.observe(0, &file[..7]);
        sparse.observe(8, &file[8..]);
        assert_eq!(sparse.end(0.64), None);
    }

    #[test]
    fn only_a_complete_composition_table_can_move_a_seek_earlier() {
        let mut file = include_bytes!("../../../testdata/Variable.mp4").to_vec();
        let mut probe = MovieProbe::new(file.len() as u64);
        probe.observe(0, &file);
        assert!(
            probe
                .composition_preroll()
                .is_some_and(|v| v > 0. && v <= 1.)
        );
        let offset = file.windows(4).position(|name| name == b"ctts").unwrap();
        file[offset..offset + 4].copy_from_slice(b"free");
        let mut probe = MovieProbe::new(file.len() as u64);
        probe.observe(0, &file);
        assert_eq!(probe.composition_preroll(), None);
    }

    #[test]
    fn seek_uses_the_previous_composition_time_until_the_next_picture() {
        let file = include_bytes!("../../../testdata/Variable.mp4");
        let mut probe = MovieProbe::new(file.len() as u64);
        probe.observe(0, file);
        let movie = probe.finish(0.64).unwrap();
        assert_eq!(movie.end(), 0.96);
        for pair in [0., 0.04, 0.16, 0.24, 0.40, 0.44, 0.68, 0.92, 0.96].windows(2) {
            for position in [pair[0], (pair[0] + pair[1]) / 2., pair[1] - 0.00001] {
                assert_eq!(movie.picture_at(position), Some(pair[0]..pair[1]));
            }
        }
        for invalid in [f64::NAN, f64::INFINITY, -1., 0.96] {
            assert_eq!(movie.picture_at(invalid), None);
        }
    }

    #[test]
    fn skip_media_across_a_64_bit_seek_without_inspecting_its_contents() {
        let moov = variable();
        let offset = (1_u64 << 32) + 77;
        let mut probe = MovieProbe::new(offset + moov.len() as u64);
        probe.observe(0, b"\0\0\0\x01mdat");
        probe.observe(8, &offset.to_be_bytes());
        probe.observe(16, &moov); // False positive inside the media payload.
        assert_eq!(probe.end(0.64), None);
        probe.observe(offset, &moov);
        assert_eq!(probe.end(0.64), Some(0.96));
    }

    fn variable() -> Vec<u8> {
        let mut file: &[u8] = include_bytes!("../../../testdata/Variable.mp4");
        loop {
            let start = file;
            if atom(&mut file).unwrap().0 == b"moov" {
                return start[..start.len() - file.len()].to_vec();
            }
        }
    }

    // Field offsets here start at the box payload, including version/flags.
    fn change(data: &mut [u8], tag: &[u8; 4], field: usize, value: u32) {
        let start = data.windows(4).position(|name| name == tag).unwrap() + 4 + field;
        data[start..start + 4].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn a_whole_movie_can_be_turned() {
        let probe = |moov: &[u8]| {
            let mut probe = MovieProbe::new(moov.len() as u64);
            probe.observe(0, moov);
            probe.orientation()
        };
        let mut moov = variable();
        assert_eq!(probe(&moov), Some(Orientation::default()));
        let one = 1_u32 << 16;
        for (place, number) in [(36, 0), (40, one), (48, one.wrapping_neg()), (52, 0)] {
            change(&mut moov, b"mvhd", place, number);
        }
        assert_eq!(probe(&moov).map(|found| found.turns), Some(1));
        change(&mut moov, b"mvhd", 36, one);
        assert_eq!(probe(&moov), None);
        assert_eq!(probe(&moov[..100]), None);
    }

    #[test]
    fn same_decode_table_different_presentation_ends() {
        let mut moov = variable();
        assert_eq!(presentation_end(&moov, 0.640), Some(0.960));
        for estimate in [0., f64::NAN, f64::INFINITY, 0.620, 0.960, 1.1] {
            assert_eq!(presentation_end(&moov, estimate), None);
        }
        // Move only the last composition timestamp from 920 to 800 ms.
        // Without matching movie, track and edit durations, decline the fix.
        change(&mut moov, b"ctts", 68, 4608);
        assert_eq!(presentation_end(&moov, 0.640), None);
        for (tag, field) in [(b"mvhd", 16), (b"tkhd", 20), (b"elst", 8)] {
            change(&mut moov, tag, field, 840);
        }
        assert_eq!(presentation_end(&moov, 0.640), Some(0.840));
    }

    #[test]
    fn last_displayed_sample_need_not_be_last_decoded() {
        let mut moov = variable();
        // The fifth sample now starts at 880 ms and lasts 80 ms. The eighth
        // starts at 800 ms. Use a signed offset for the sixth sample.
        change(&mut moov, b"ctts", 0, 0x0100_0000);
        change(&mut moov, b"ctts", 44, 9216);
        change(&mut moov, b"ctts", 52, (-512_i32) as u32);
        change(&mut moov, b"ctts", 68, 4608);
        assert_eq!(presentation_end(&moov, 0.640), Some(0.960));
    }

    #[test]
    fn incomplete_ambiguous_or_fragmented_movies_are_ignored() {
        let moov = variable();
        for end in 0..moov.len() {
            assert_eq!(presentation_end(&moov[..end], 0.640), None);
        }
        for extra in [b"mvex", b"trak", b"mvhd", b"moof"] {
            let mut data = moov.clone();
            data.extend(8_u32.to_be_bytes());
            data.extend(extra);
            let size = data.len() as u32;
            data[..4].copy_from_slice(&size.to_be_bytes());
            assert_eq!(presentation_end(&data, 0.640), None);
        }
        for size in [0, 1, 7, u32::MAX] {
            let mut data = moov.clone();
            let start = data.windows(4).position(|name| name == b"ctts").unwrap();
            data[start - 4..start].copy_from_slice(&size.to_be_bytes());
            assert_eq!(presentation_end(&data, 0.640), None);
        }
    }

    #[test]
    fn extended_box_size_includes_the_header_and_obeys_the_input_cap() {
        let moov = variable();
        let mut data = 1_u32.to_be_bytes().to_vec();
        data.extend(b"moov");
        data.extend(0_u64.to_be_bytes());
        data.extend(&moov[8..]);
        let free = data.len();
        data.extend(0_u32.to_be_bytes());
        data.extend(b"free");
        for (size, expected) in [(MAX_MOOV_BYTES, Some(0.960)), (MAX_MOOV_BYTES + 1, None)] {
            data.resize(size, 0);
            data[8..16].copy_from_slice(&(size as u64).to_be_bytes());
            data[free..free + 4].copy_from_slice(&((size - free) as u32).to_be_bytes());
            assert_eq!(presentation_end(&data, 0.640), expected);
        }
    }

    #[test]
    fn version_one_dates_durations_and_edit_origins_do_not_truncate() {
        let ticks = 1_i64 << 33;
        let mut movie = [0; 112];
        movie[0] = 1;
        movie[20..24].copy_from_slice(&90000_u32.to_be_bytes());
        movie[24..32].copy_from_slice(&ticks.to_be_bytes());
        assert_eq!(header(&movie, 100, false), Some((90000, ticks)));
        let mut track = [0; 96];
        track[0] = 1;
        track[3] = 3;
        track[23] = 1;
        track[28..36].copy_from_slice(&ticks.to_be_bytes());
        assert_eq!(header(&track, 84, true), Some((1, ticks)));
        let mut edits = [0; 28];
        edits[0] = 1;
        edits[7] = 1;
        edits[8..16].copy_from_slice(&ticks.to_be_bytes());
        edits[16..24].copy_from_slice(&(ticks + 1).to_be_bytes());
        edits[25] = 1;
        assert_eq!(edit(&edits), Some((ticks, ticks + 1)));
        edits[16..24].copy_from_slice(&(-1_i64).to_be_bytes());
        assert_eq!(edit(&edits), None);
    }

    #[test]
    fn reject_invalid_clocks_edits_and_table_counts() {
        for (tag, field, value) in [
            (b"mvhd", 12, 0),
            (b"mdhd", 12, 0),
            (b"mdhd", 16, 8191),
            (b"tkhd", 0, 0),
            (b"tkhd", 20, 961),
            (b"elst", 4, 2),
            (b"elst", 8, 959),
            (b"elst", 12, u32::MAX),
            (b"elst", 12, 2047),
            (b"elst", 16, 0x0000_8000),
            (b"hdlr", 8, u32::from_be_bytes(*b"soun")),
            (b"stsz", 8, 7),
            (b"stts", 4, u32::MAX),
            (b"stts", 8, 0),
            (b"stts", 12, 0),
            (b"stts", 56, 1),
            (b"ctts", 0, 0x0200_0000),
            (b"ctts", 4, 7),
            (b"ctts", 64, 2),
        ] {
            let mut moov = variable();
            change(&mut moov, tag, field, value);
            assert_eq!(presentation_end(&moov, 0.640), None, "{tag:?} + {field}");
        }
    }

    #[test]
    fn signed_decoder_offsets_cannot_create_a_multi_day_tail() {
        let mut moov = variable();
        change(&mut moov, b"ctts", 68, 0xffff_e000);
        for (tag, field) in [(b"mvhd", 16), (b"tkhd", 20), (b"elst", 8)] {
            change(&mut moov, tag, field, 335_544_160);
        }
        assert_eq!(presentation_end(&moov, 0.640), None);
    }

    fn table(tag: &[u8; 4], words: &[u32]) -> Vec<u8> {
        let mut bytes = (8 + 4 * words.len() as u32).to_be_bytes().to_vec();
        bytes.extend(tag);
        bytes.extend(words.iter().flat_map(|x| x.to_be_bytes()));
        bytes
    }

    #[test]
    fn bounded_sync_history_does_not_skip_the_picture_before_a_keyframe() {
        // DTS in tenths, PTS order within each group is 0, 3, 1, 2.
        let mut track = table(
            b"edts",
            &[28, u32::from_be_bytes(*b"elst"), 0, 1, 8, 1, 0x10000],
        );
        let tables = [
            table(b"stsd", &[0, 1, 8, u32::from_be_bytes(*b"avc1")]),
            table(b"stsz", &[0, 1, 8]),
            table(b"stts", &[0, 1, 8, 1]),
            table(b"ctts", &[0, 6, 1, 1, 1, 3, 2, 0, 1, 1, 1, 3, 2, 0]),
            table(b"stss", &[0, 2, 1, 5]),
        ]
        .concat();
        let times = sync_times(&track, &tables, 10, 8, 0.3).unwrap();
        assert_eq!(times, [0., 0.4]);
        let history = CompositionHistory {
            lead: 0.3,
            sync: times,
        };
        for request in [0.399999, 0.4, 0.400001, 0.7, 0.75] {
            let at = history.start(request);
            assert!(at <= request);
            if request < 0.4 {
                assert_eq!(at, request - 0.3);
            } else {
                assert_eq!(at, 0.4_f64.max(request - 0.3));
            }
        }
        // Reject untrusted counts, duplicate and unsorted keys, a signed
        // offset table, changed sample type and pictures crossing a sync.
        for (tag, field, value) in [
            (b"stss", 4, 4097),
            (b"stss", 8, 0),
            (b"stss", 8, 3),
            (b"stss", 12, 1),
            (b"stss", 12, 0),
            (b"stss", 12, 9),
            (b"stss", 12, 3),
            (b"ctts", 0, 1 << 24),
            (b"ctts", 20, 5),
            (b"ctts", 36, 3),
            (b"stsd", 12, u32::from_be_bytes(*b"avc3")),
        ] {
            let mut bad = tables.clone();
            change(&mut bad, tag, field, value);
            assert_eq!(
                sync_times(&track, &bad, 10, 8, 0.3),
                None,
                "{tag:?} + {field} = {value}"
            );
        }
        change(&mut track, b"elst", 12, 2);
        assert!(sync_times(&track, &tables, 10, 8, 0.3).is_none());
    }

    #[test]
    fn billions_of_samples_use_bounded_runs_and_overflow_is_rejected() {
        let n = u32::MAX;
        let mut tables = [
            table(b"stsz", &[0, 1, n]),
            table(b"stts", &[0, 1, n, 1]),
            table(b"ctts", &[0, 3, n / 2, 7, n / 2, 7, 1, 7]),
        ]
        .concat();
        assert_eq!(
            timeline(&tables, |_, _, _| {}),
            Some((7, i64::from(n) + 7, i64::from(n)))
        );
        change(&mut tables, b"stts", 12, u32::MAX);
        assert_eq!(timeline(&tables, |_, _, _| {}), None);
        change(&mut tables, b"stts", 12, 1);
        let start = tables.windows(4).position(|name| name == b"ctts").unwrap() - 4;
        tables.truncate(start);
        tables.extend(table(b"ctts", &[0, 1, n, 7]));
        assert_eq!(timeline(&tables, |_, _, _| {}), None);
    }
}
