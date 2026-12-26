//! The six or fewer blocks of a frame: clauses 4.3.3 and E.1.2.4.
//!
//! Both formats have the same parts in the same order. Enhanced AC-3 decides some of
//! them for the whole frame and leaves out others that have a usual value.

use super::{
    allocation::{Model, Tuning, allocate},
    bands::Joins,
    copy::{self, Copied, Copying},
    header::Header,
    plan::{Fineness, Plan, REUSE},
    share::{self, Sharing},
    tables::{FINE_LEVELS, LEVELS},
    values::{Fine, Mantissas, Noise, exponents, fine, halved},
};
use crate::{Error, bits::Source};
use std::{f32::consts::FRAC_1_SQRT_2, ops::Range};

/// Where the bands start in which left and right can be stored as sum and
/// difference: Table 6.25.
const MIXED: [usize; 4] = [13, 25, 37, 61];

/// The values of one channel, or of the one that several share.
#[derive(Clone)]
struct Track {
    /// The frequencies that the block stores.
    range: Range<usize>,
    exponents: [u8; 256],
    /// For which frequencies they are known.
    known: Range<usize>,
    tuning: Tuning,
    /// Whether the stream has said how fine the values are, and that they are not
    /// at the lowest setting.
    tuned: Option<bool>,
    levels: [u8; 256],
    /// Whether the values went through a second transform, and those that did.
    is_fine: bool,
    fine: Option<Box<Fine>>,
    values: [f32; 256],
}

impl Track {
    const fn new(range: Range<usize>) -> Self {
        Self {
            range,
            exponents: [0; 256],
            known: 0..0,
            tuning: Tuning::new(),
            tuned: None,
            levels: [0; 256],
            is_fine: false,
            fine: None,
            values: [0.; 256],
        }
    }

    /// Whether the exponents of a block before can stay. The standard asks for new ones
    /// when the range changes, but knowing more of them than needed does no harm.
    fn can_reuse(&self, strict: bool) -> bool {
        !self.range.is_empty()
            && self.known.start == self.range.start
            && self.known.end >= self.range.end
            && (!strict || self.known == self.range)
    }

    /// Read exponents, the first one on its own.
    fn read_exponents(&mut self, bits: &mut impl Source, strategy: u8) -> Result<(), Error> {
        if strategy == REUSE {
            return if self.can_reuse(bits.is_strict()) {
                Ok(())
            } else {
                Err(Error::Damaged)
            };
        }
        let first = bits.take(4)? as u8;
        self.exponents[0] = first;
        let range = 1..self.range.end;
        exponents(bits, strategy, first, range, &mut self.exponents)?;
        self.known = self.range.clone();
        Ok(())
    }

    fn tune(&mut self, coarse: i32, fine: i32) {
        self.tuning.set_offset(coarse, fine);
        self.tuned = Some((coarse, fine) != (0, 0));
    }

    /// Read the values. Those too quiet to be stored are noise, or nothing.
    fn read_values(
        &mut self,
        bits: &mut impl Source,
        block: usize,
        mantissas: &mut Mantissas,
        mut noise: Option<&mut Noise>,
    ) -> Result<(), Error> {
        if block == 0 && self.is_fine {
            self.fine = Some(fine(bits, self.range.clone(), &self.levels)?);
        }
        self.values = [0.; 256];
        for at in self.range.clone() {
            let value = match (self.levels[at], &self.fine) {
                (0, _) => noise
                    .as_mut()
                    .map_or(0., |noise| noise.next() * FRAC_1_SQRT_2),
                (_, Some(fine)) => fine[at][block],
                (level, None) => mantissas.read(bits, level)?,
            };
            self.values[at] = value * halved(self.exponents[at]);
        }
        Ok(())
    }
}

/// A channel with the full range of frequencies.
#[derive(Clone)]
pub struct Channel {
    track: Track,
    /// Whether the block is really two short ones.
    pub split: bool,
    /// Whether quiet values become noise.
    noisy: bool,
    /// Where the frequencies end if nothing takes over above them.
    width: usize,
    /// How loud the shared channel is in each band, if this one takes part. The list
    /// is empty until the stream says it.
    scales: Option<Vec<f32>>,
    /// Whether the high frequencies are copies, and how.
    copies: bool,
    copied: Option<Copied>,
}

impl Channel {
    const fn new() -> Self {
        Self {
            track: Track::new(0..0),
            split: false,
            noisy: true,
            width: 0,
            scales: None,
            copies: false,
            copied: None,
        }
    }

    pub fn values(&self) -> &[f32; 256] {
        &self.track.values
    }
}

#[derive(Clone)]
pub struct Frame {
    /// None for AC-3.
    plan: Option<Plan>,
    /// Whether the frame can be turned back into AC-3, and has values for that.
    convertible: bool,
    rate: usize,
    mode: usize,
    pub channels: Vec<Channel>,
    low: Option<Track>,
    shared: Track,
    sharing: Option<Sharing>,
    sharing_joins: [Joins; 2],
    /// The shared bands that are upside down in the right channel.
    negative: u32,
    copying: Option<Copying>,
    copying_joins: Joins,
    /// The bands in which left and right are stored as sum and difference.
    mixed: Vec<bool>,
    model: Option<Model>,
    /// How much the volume changes, for both programs if there are two.
    gains: [f32; 2],
}

impl Frame {
    pub fn new(header: &Header, bits: &mut impl Source) -> Result<Self, Error> {
        let plan = header
            .enhanced
            .map(|_| Plan::read(bits, header))
            .transpose()?;
        let mut frame = Self {
            plan: None,
            convertible: header.enhanced == Some(true),
            rate: header.rate,
            mode: header.mode,
            channels: (0..header.full()).map(|_| Channel::new()).collect(),
            low: header.low.then(|| Track::new(0..7)),
            shared: Track::new(0..0),
            sharing: None,
            sharing_joins: share::USUAL,
            negative: 0,
            copying: None,
            copying_joins: copy::USUAL,
            mixed: Vec::new(),
            model: None,
            gains: [1.; 2],
        };
        if let Some(plan) = plan {
            frame.shared.is_fine = plan.shared_fine;
            for (channel, is_fine) in frame.channels.iter_mut().zip(plan.full_fine) {
                channel.track.is_fine = is_fine;
            }
            if let Some(low) = &mut frame.low {
                low.is_fine = plan.low_fine;
            }
            frame.plan = Some(plan);
        }
        Ok(frame)
    }

    /// Whether another decoder must get exactly the same samples.
    #[cfg(any(test, feature = "lab"))]
    pub fn is_exact(&self) -> bool {
        let known = self
            .sharing
            .as_ref()
            .is_none_or(|sharing| !sharing.is_enhanced());
        let quiet = |channel: &Channel| {
            !channel.noisy && channel.copied.as_ref().is_none_or(Copied::is_exact)
        };
        // The lowest setting silences a block if all tracks have it. FFmpeg silences
        // each track that has it.
        let tuned = |track: &Track| track.tuned == Some(true);
        let shared = self.sharing.is_some().then_some(&self.shared);
        let mut tracks = self
            .channels
            .iter()
            .map(|channel| &channel.track)
            .chain(&self.low)
            .chain(shared);
        // In a second transform, FFmpeg fills what is not stored with noise, and takes a
        // wrong vector at level 4. Apple's decoder does neither.
        let clear = tracks.clone().all(|track| {
            let mut levels = track.range.clone().map(|at| track.levels[at]);
            !track.is_fine || levels.all(|level| level != 0 && level != 4)
        });
        let first = tracks.next().is_some_and(tuned);
        let even = tracks.all(|track| tuned(track) == first);
        // Nothing says which of two programs the low channel belongs to.
        let owned = self.mode != 0 || self.low.is_none() || self.gains[0] == self.gains[1];
        known && even && clear && owned && self.channels.iter().all(quiet)
    }

    /// Whether the plan allows a frame that all decoders read alike: one without noise,
    /// and without two things that FFmpeg understands in its own way, while Apple's
    /// decoder agrees with the standard.
    #[cfg(any(test, feature = "lab"))]
    pub fn can_be_exact(&self) -> bool {
        self.plan.as_ref().is_none_or(|plan| {
            // A fineness that changes from block to block.
            let steady = matches!(plan.fineness, Fineness::Frame(..));
            // Channels that begin to share behind the first block.
            let shares = plan.coupled.contains(&Some(true));
            let late = shares && plan.coupled[0] != Some(true);
            plan.dithers && steady && !late
        })
    }

    /// The values of the channel for low effects.
    pub fn low_values(&self) -> Option<&[f32; 256]> {
        self.low.as_ref().map(|low| &low.values)
    }

    /// Read the next block, and leave the values of all channels ready for the
    /// transform.
    pub fn read_block(
        &mut self,
        bits: &mut impl Source,
        block: usize,
        noise: &mut Noise,
    ) -> Result<(), Error> {
        self.read_switches(bits)?;
        self.read_gains(bits)?;
        if self.plan.is_some() {
            self.read_copying(bits, block)?;
        }
        self.read_sharing(bits, block)?;
        self.read_mixed(bits, block)?;
        self.read_exponents(bits, block)?;
        self.read_model(bits, block)?;
        self.read_fineness(bits, block)?;
        if self.convertible {
            bits.optional(10)?;
        }
        self.read_leak(bits)?;
        self.read_deltas(bits)?;
        if self.plan.as_ref().is_none_or(|plan| plan.filler)
            && let Some(bytes) = bits.optional(9)?
        {
            bits.skip(8 * bytes as usize)?;
        }
        self.allocate(block);
        self.read_values(bits, block, noise)?;
        self.unshare(noise);
        self.unmix();
        self.copy(noise);
        self.amplify();
        Ok(())
    }

    fn read_switches(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        let plan = self.plan.as_ref();
        if plan.is_none_or(|plan| plan.splits) {
            for channel in &mut self.channels {
                channel.split = bits.flag()?;
            }
        }
        if plan.is_none_or(|plan| plan.dithers) {
            for channel in &mut self.channels {
                channel.noisy = bits.noise(1)? == 1;
            }
        }
        Ok(())
    }

    /// Clause 6.7.2.2.
    fn read_gains(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        for gain in self
            .gains
            .iter_mut()
            .take(if self.mode == 0 { 2 } else { 1 })
        {
            if let Some(code) = bits.optional(8)? {
                let steps = i32::from(code as u8 as i8) >> 5;
                *gain = (32 + (code & 31)) as f32 / 64. * ((steps + 1) as f32).exp2();
            }
        }
        Ok(())
    }

    fn read_copying(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        // The shared part ends where the copied one starts, so a stream that moves one of
        // them has to say both.
        let goes_on = self.sharing.is_some()
            && self
                .plan
                .as_ref()
                .is_some_and(|plan| plan.coupled[block].is_none());
        let fair = !bits.is_strict() || !goes_on;
        if block == 0 || bits.valid(1, |code| fair || code == 0)? == 1 {
            let on = bits.flag()?;
            for channel in &mut self.channels {
                channel.copies = on && (self.mode == 1 || bits.flag()?);
            }
            self.copying = on
                .then(|| Copying::read(bits, block, &mut self.copying_joins))
                .transpose()?;
        }
        for channel in &mut self.channels {
            let Some(copying) = self.copying.as_ref().filter(|_| channel.copies) else {
                channel.copied = None;
                continue;
            };
            let fits = channel.copied.as_ref().map(|copied| copying.fits(copied));
            if fits.is_none() || bits.valid(1, |code| fits == Some(true) || code == 1)? == 1 {
                channel.copied = Some(copying.read_channel(bits)?);
            }
        }
        Ok(())
    }

    fn read_sharing(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        let plain = self.plan.is_none();
        let changed = match &self.plan {
            Some(plan) => plan.coupled[block],
            // One channel, or two programs, have nothing to share.
            None => (bits.valid(1, |code| block > 0 || code == 1)? == 1)
                .then(|| Ok(bits.valid(1, |code| self.mode > 1 || code == 0)? == 1))
                .transpose()?,
        };
        if changed == Some(false) {
            self.sharing = None;
            for channel in &mut self.channels {
                channel.scales = None;
            }
            if !plain || bits.is_strict() {
                self.shared.tuning.leak = None;
            }
            if bits.is_strict() {
                // Clause 4.5: a stream may not use anything of it again.
                self.shared.known = 0..0;
                self.shared.tuned = None;
                // FFmpeg even remembers this one from the last frame, so it has to be said.
                self.shared.tuning.delta = None;
                self.shared.tuning.uses_delta = true;
            }
        } else if changed == Some(true) {
            let stereo = self.mode == 2;
            let enhanced = !plain && bits.flag()?;
            for channel in &mut self.channels {
                if (stereo && !plain) || bits.flag()? {
                    channel.scales.get_or_insert_default();
                } else {
                    channel.scales = None;
                }
            }
            let members = self
                .channels
                .iter()
                .filter(|channel| channel.scales.is_some());
            if bits.is_strict() && members.count() < 2 {
                return Err(Error::Damaged);
            }
            let ends = self.copying.as_ref().map(Copying::first);
            let joins = &mut self.sharing_joins[usize::from(enhanced)];
            let sharing = if enhanced {
                Sharing::read_enhanced(bits, block, ends, joins)?
            } else {
                Sharing::read(bits, block, plain, stereo, ends, joins, &self.negative)?
            };
            if bits.is_strict() && self.shared.range != sharing.range {
                self.shared.tuning.delta = None;
            }
            self.shared.range = sharing.range.clone();
            self.sharing = Some(sharing);
        }
        if let Some(sharing) = &mut self.sharing {
            let scales = self
                .channels
                .iter_mut()
                .map(|channel| channel.scales.as_mut());
            sharing.read_scales(bits, plain, scales.collect(), &mut self.negative)?;
        }
        Ok(())
    }

    /// Clause 6.5. Only stereo has it.
    fn read_mixed(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        if self.mode != 2 {
            return Ok(());
        }
        let end = self.sharing.as_ref().map(|sharing| sharing.range.start);
        let end = end
            .or(self.copying.as_ref().map(Copying::start))
            .unwrap_or(256);
        let count = MIXED.iter().filter(|&&start| start < end).count();
        let must = bits.is_strict() && self.mixed.len() != count;
        if (self.plan.is_some() && block == 0) || bits.valid(1, |code| !must || code == 1)? == 1 {
            self.mixed.resize(count, false);
            for mixed in &mut self.mixed {
                *mixed = bits.flag()?;
            }
        }
        Ok(())
    }

    fn read_exponents(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        let mut shared = REUSE;
        let mut full = [REUSE; 5];
        let mut low = REUSE;
        let ends = self.sharing.as_ref().map(|sharing| sharing.range.start);
        let copies = self.copying.as_ref().map(Copying::start);
        for channel in &mut self.channels {
            let end = ends.filter(|_| channel.scales.is_some());
            let end = end.or(copies.filter(|_| channel.copies));
            channel.track.range = 0..end.unwrap_or(channel.width);
        }
        if let Some(plan) = &self.plan {
            shared = plan.shared[block];
            full = plan.full.map(|channel| channel[block]);
            low = plan.low[block];
        } else {
            let strict = bits.is_strict();
            let known = |track: &Track| {
                let known = track.can_reuse(strict);
                move |code: u32| known || code != u32::from(REUSE)
            };
            if self.sharing.is_some() {
                shared = bits.valid(2, known(&self.shared))? as u8;
            }
            for (strategy, channel) in full.iter_mut().zip(&self.channels) {
                *strategy = bits.valid(2, known(&channel.track))? as u8;
            }
            if let Some(track) = &self.low {
                low = bits.valid(1, known(track))? as u8;
            }
        }
        for (channel, strategy) in self.channels.iter_mut().zip(full) {
            if strategy != REUSE && channel.scales.is_none() && !channel.copies {
                channel.width = 73 + 3 * bits.valid(6, |code| code <= 60)? as usize;
                channel.track.range = 0..channel.width;
            }
        }
        if self.sharing.is_some() {
            let shared_track = &mut self.shared;
            if shared != REUSE {
                let first = 2 * bits.valid(4, |code| code <= 12)? as u8;
                let range = shared_track.range.clone();
                exponents(
                    bits,
                    shared,
                    first,
                    range.clone(),
                    &mut shared_track.exponents,
                )?;
                shared_track.known = range;
            } else if !shared_track.can_reuse(bits.is_strict()) {
                return Err(Error::Damaged);
            }
        }
        for (channel, strategy) in self.channels.iter_mut().zip(full) {
            channel.track.read_exponents(bits, strategy)?;
            if strategy != REUSE {
                // How loud the block gets, for decoders with short numbers.
                bits.skip(2)?;
            }
        }
        if let Some(track) = &mut self.low {
            track.read_exponents(bits, low)?;
        }
        Ok(())
    }

    fn read_model(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        if self.plan.as_ref().is_some_and(|plan| !plan.models) {
            self.model = Some(Model::USUAL);
        } else if bits.valid(1, |code| block > 0 || code == 1)? == 1 {
            self.model = Some(Model::read(bits)?);
        }
        Ok(())
    }

    /// The tracks in use, in the order of the stream.
    fn tracks(&mut self) -> impl Iterator<Item = &mut Track> {
        let shared = self.sharing.is_some().then_some(&mut self.shared);
        let full = self.channels.iter_mut().map(|channel| &mut channel.track);
        shared.into_iter().chain(full).chain(&mut self.low)
    }

    fn read_fineness(&mut self, bits: &mut impl Source, block: usize) -> Result<(), Error> {
        let fineness = self.plan.as_ref().map(|plan| plan.fineness);
        let gains = self.plan.as_ref().is_some_and(|plan| plan.gains);
        let must = self.tracks().any(|track| track.tuned.is_none());
        if let Some(Fineness::Frame(coarse, fine)) = fineness {
            self.tracks().for_each(|track| track.tune(coarse, fine));
        } else if (fineness.is_some() && block == 0)
            || bits.valid(1, |code| !must || code == 1)? == 1
        {
            let coarse = bits.take(6)? as i32;
            let all = (fineness == Some(Fineness::Block))
                .then(|| bits.take(4))
                .transpose()?;
            for track in self.tracks() {
                track.tune(coarse, all.map_or_else(|| bits.take(4), Ok)? as i32);
                if fineness.is_none() {
                    track.tuning.set_gain(bits.take(3)?);
                }
            }
        }
        if fineness.is_some() {
            // A block that says nothing goes back to the usual gain. FFmpeg goes on with
            // the last one, so a stream for all decoders says it again.
            let mut all = self.channels.iter().map(|channel| &channel.track);
            let usual = |track: &Track| track.tuning.fast_gain == Tuning::USUAL_GAIN;
            let fair = !bits.is_strict()
                || all.all(usual) && self.low.iter().all(usual) && usual(&self.shared);
            let gains = gains && bits.valid(1, |code| fair || code == 1)? == 1;
            for track in self.tracks() {
                track.tuning.set_gain(if gains { bits.take(3)? } else { 4 });
            }
        }
        Ok(())
    }

    fn read_leak(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        if self.sharing.is_none() {
            return Ok(());
        }
        let must = self.shared.tuning.leak.is_none();
        if (must && self.plan.is_some()) || bits.valid(1, |code| !must || code == 1)? == 1 {
            let mut leak = || Ok(((bits.take(3)? << 8) + 768) as i32);
            self.shared.tuning.leak = Some((leak()?, leak()?));
        }
        Ok(())
    }

    fn read_deltas(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        if self.plan.as_ref().is_some_and(|plan| !plan.deltas) {
            return Ok(());
        }
        // Only a stream that is being made up can lose what it needs.
        let lost = |track: &mut Track| track.tuning.uses_delta && track.tuning.delta.is_none();
        let must = self.tracks().any(lost);
        if bits.valid(1, |code| !must || code == 1)? == 0 {
            return Ok(());
        }
        // The low channel has none.
        let count = self.channels.len() + usize::from(self.sharing.is_some());
        let strict = bits.is_strict();
        let mut codes = [0; 6];
        for (track, code) in self.tracks().zip(&mut codes).take(count) {
            // It is wrong to go back to what the frame never said.
            let must = strict && track.tuning.delta.is_none();
            *code = bits.valid(2, |code| code < 3 && (!must || code > 0))?;
        }
        for (track, code) in self.tracks().zip(codes).take(count) {
            track.tuning.uses_delta = code != 2;
            if code == 1 {
                track.tuning.read_delta(bits, track.range.start)?;
            }
        }
        Ok(())
    }

    fn allocate(&mut self, block: usize) {
        let Some(model) = self.model else { return };
        let rate = self.rate;
        let silent = !self.tracks().any(|track| track.tuned == Some(true));
        for track in self.tracks() {
            // Values of a second transform are all in the first block.
            if track.is_fine && block > 0 {
                continue;
            }
            if silent {
                track.levels = [0; 256];
                continue;
            }
            allocate(
                &track.exponents,
                track.range.clone(),
                (&model, &track.tuning, rate),
                if track.is_fine { &FINE_LEVELS } else { &LEVELS },
                &mut track.levels,
            );
        }
    }

    fn read_values(
        &mut self,
        bits: &mut impl Source,
        block: usize,
        noise: &mut Noise,
    ) -> Result<(), Error> {
        let mut mantissas = Mantissas::default();
        let mut shared = self.sharing.is_some().then_some(&mut self.shared);
        for channel in &mut self.channels {
            let noise = channel.noisy.then_some(&mut *noise);
            channel
                .track
                .read_values(bits, block, &mut mantissas, noise)?;
            // The shared values follow the first channel that uses them.
            if channel.scales.is_some()
                && let Some(shared) = shared.take()
            {
                shared.read_values(bits, block, &mut mantissas, None)?;
            }
        }
        if let Some(low) = &mut self.low {
            low.read_values(bits, block, &mut mantissas, None)?;
        }
        Ok(())
    }

    /// Give each channel its part of the shared one: clause 6.4.3.
    fn unshare(&mut self, noise: &mut Noise) {
        let Some(sharing) = &self.sharing else { return };
        let shared = &self.shared;
        for (at, channel) in self.channels.iter_mut().enumerate() {
            let Some(scales) = &channel.scales else {
                continue;
            };
            for (band, scale) in sharing.scaled(at, scales, self.negative) {
                for at in band {
                    // Noise is different in each channel.
                    let value = if shared.levels[at] == 0 && channel.noisy {
                        noise.next() * FRAC_1_SQRT_2 * halved(shared.exponents[at])
                    } else {
                        shared.values[at]
                    };
                    channel.track.values[at] = value * scale;
                }
            }
        }
    }

    /// Get left and right from their sum and difference: clause 6.5.4.
    fn unmix(&mut self) {
        let [left, right] = &mut self.channels[..] else {
            return;
        };
        let end = left.track.range.end.min(right.track.range.end);
        let ends = MIXED.into_iter().skip(1).chain([end]);
        for ((start, stop), _) in MIXED
            .into_iter()
            .zip(ends)
            .zip(&self.mixed)
            .filter(|(_, mixed)| **mixed)
        {
            for at in start..stop.min(end) {
                let (sum, difference) = (left.track.values[at], right.track.values[at]);
                left.track.values[at] = sum + difference;
                right.track.values[at] = sum - difference;
            }
        }
    }

    fn copy(&mut self, noise: &mut Noise) {
        let (Some(copying), Some(plan)) = (&self.copying, &self.plan) else {
            return;
        };
        for (channel, soften) in self.channels.iter_mut().zip(plan.soften) {
            if let Some(copied) = &channel.copied {
                copying.fill(copied, soften, noise, &mut channel.track.values);
            }
        }
    }

    fn amplify(&mut self) {
        let [first, second] = self.gains;
        let second = if self.mode == 0 { second } else { first };
        let full = self.channels.iter_mut().map(|channel| &mut channel.track);
        for (at, track) in full.chain(&mut self.low).enumerate() {
            let gain = if at == 1 { second } else { first };
            if gain != 1. {
                track.values.iter_mut().for_each(|value| *value *= gain);
            }
        }
    }
}
