//! ASS effects are measured from the event start, independent of playback speed.
use super::{Appearance, Paint, color, depth, keypad, number, opacity};
use crate::captions::{Cue, Placement};
use crate::decimal;
use std::sync::Arc;

/// One karaoke range on the plain cue text, in UTF-16 code units.
#[derive(Clone, Debug, PartialEq)]
pub struct Syllable {
    /// First code unit of the syllable.
    pub start: u16,
    /// First code unit after the syllable.
    pub end: u16,
    /// Fraction filled from the left with the primary color.
    pub progress: f64,
    /// Remaining fill in RGBA, alpha last.
    pub secondary: u32,
    /// Whether to draw the outline at the sampled time.
    pub outline: bool,
}

/// Presentation at a single media instant.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Text appearance after applying the event's transforms.
    pub style: Appearance,
    /// Position of the cue at the sampled time, if specified.
    pub placement: Option<Placement>,
    /// Multiplies the alpha of the entire line, including outlines.
    pub opacity: f64,
    /// Fill and outline of each karaoke syllable at this instant.
    pub karaoke: Vec<Syllable>,
    /// Horizontal and vertical factors, where one is the authored font size.
    pub scale: [f64; 2],
    /// Counterclockwise degrees about the line's anchor.
    pub rotation: f64,
}

/// Extra data for a sampled cue. The cue already carries its resolved style
/// and placement, so neither the original program nor a second copy is needed.
#[derive(Debug, PartialEq)]
pub struct Drawing {
    /// Multiplier for the opacity of the whole cue.
    pub opacity: f64,
    /// Karaoke ranges in the cue's plain text.
    pub karaoke: Vec<Syllable>,
    /// Horizontal and vertical factors relative to the authored font size.
    pub scale: [f64; 2],
    /// Counterclockwise degrees about the cue's anchor.
    pub rotation: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Effects {
    Source(Arc<Program>),
    Sampled(Arc<Drawing>),
}

impl Cue {
    /// Whether this cue needs to be sampled while it is visible.
    pub fn animated(&self) -> bool {
        self.appearance.as_deref().is_some_and(Appearance::animated)
    }

    /// Take a snapshot at a media time in seconds. Keep the original for seeks.
    pub fn sample(&self, time: f64) -> Self {
        let mut cue = self.clone();
        if let Some(style) = self.appearance.as_deref()
            && let Some(frame) = style.frame(time - self.start, self.end - self.start)
        {
            cue.placement = frame.placement;
            // A leading primary override can also have produced a text run.
            for run in &mut cue.styles {
                if run.color == Some(style.rgba >> 8) {
                    run.color = Some(frame.style.rgba >> 8);
                }
            }
            let mut style = frame.style;
            style.effects = Some(Effects::Sampled(Arc::new(Drawing {
                opacity: frame.opacity,
                karaoke: frame.karaoke,
                scale: frame.scale,
                rotation: frame.rotation,
            })));
            cue.appearance = Some(Arc::new(style));
        }
        cue
    }
}

impl Appearance {
    /// True for the original event, false for a static line or snapshot.
    pub fn animated(&self) -> bool {
        matches!(self.effects.as_ref(), Some(Effects::Source(_)))
    }

    /// Additional drawing properties retained by a sampled cue.
    pub fn sampled(&self) -> Option<&Drawing> {
        match self.effects.as_ref()? {
            Effects::Sampled(frame) => Some(frame),
            Effects::Source(_) => None,
        }
    }

    /// Evaluate an event with cue-relative elapsed time and duration in seconds.
    pub fn frame(&self, elapsed: f64, duration: f64) -> Option<Frame> {
        let Effects::Source(program) = self.effects.as_ref()? else {
            return None;
        };
        let duration = duration * 1000.;
        if !duration.is_finite() || duration <= 0. || !elapsed.is_finite() {
            return None;
        }
        let time = (elapsed * 1000.).clamp(0., duration);
        let style = Self {
            family: self.family.clone(),
            effects: None,
            ..*self
        };
        let mut frame = Frame {
            style,
            placement: None,
            opacity: 1.,
            karaoke: Vec::new(),
            scale: program.initial.scale,
            rotation: program.initial.rotation,
        };
        program.draw(&mut frame, time, duration);
        frame.placement = keypad(frame.style.align, frame.style.position);
        Some(frame)
    }
}

fn fraction(t: f64, start: f64, end: f64) -> f64 {
    if t < start {
        0.
    } else if t >= end {
        1.
    } else {
        (t - start) / (end - start)
    }
}

fn mix(from: f64, to: f64, amount: f64) -> f64 {
    from + (to - from) * amount
}

#[derive(Debug, PartialEq)]
struct Beat {
    start: u16,
    end: u16,
    from: u32,
    to: u32,
    sweep: bool,
    hide: bool,
}

#[derive(Debug, PartialEq)]
struct Change {
    begin: f64,
    end: f64,
    power: f64,
    tag: Tag,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tag {
    Size(f64),
    Scale(usize, f64),
    Rotation(f64),
    Stroke(usize, f64),
    Color(usize, u32),
    Alpha(Option<usize>, u32),
}

impl Paint {
    pub(super) fn override_tag(&mut self, command: &str) -> bool {
        let Some(tag) = target(command) else {
            return false;
        };
        self.apply(tag, 1.);
        true
    }

    fn apply(&mut self, tag: Tag, amount: f64) {
        let blend = |from: f64, to: f64| mix(from, to, amount);
        match tag {
            Tag::Size(n) => self.size = blend(self.size, n),
            Tag::Scale(i, n) => self.scale[i] = blend(self.scale[i], n),
            Tag::Rotation(n) => self.rotation = blend(self.rotation, n),
            Tag::Stroke(i, n) => self.strokes[i] = Some(blend(self.strokes[i].unwrap_or(0.), n)),
            Tag::Color(i, n) => {
                let mut rgba = self.colors[i].to_be_bytes();
                for (from, to) in rgba[..3].iter_mut().zip(n.to_be_bytes()) {
                    *from = blend((*from).into(), to.into()).round() as u8;
                }
                self.colors[i] = u32::from_be_bytes(rgba);
            }
            Tag::Alpha(which, n) => {
                for (i, color) in self.colors.iter_mut().enumerate() {
                    if which.is_none_or(|k| k == i) {
                        *color =
                            (*color & !255) | blend((*color & 255).into(), n.into()).round() as u32;
                    }
                }
            }
        }
    }
}

#[derive(Default, Debug, PartialEq)]
pub(in crate::captions) struct Program {
    motion: Option<[f64; 6]>,
    fade: Option<[f64; 7]>,
    changes: Vec<Change>,
    beats: Vec<Beat>,
    next: Option<u32>,
    initial: Paint,
    height: f64,
}

impl Program {
    fn draw(&self, frame: &mut Frame, time: f64, duration: f64) {
        if let Some([x1, y1, x2, y2, start, end]) = self.motion {
            let at = fraction(time, start, if end == 0. { duration } else { end });
            frame.style.position = Some([mix(x1, x2, at), mix(y1, y2, at)]);
        }
        if let Some([a, b, c, t1, t2, t3, t4]) = self.fade {
            let (t3, t4) = if t4 < 0. {
                (duration - t3, duration)
            } else {
                (t3, t4)
            };
            let alpha = mix(mix(a, b, fraction(time, t1, t2)), c, fraction(time, t3, t4));
            frame.opacity = 1. - alpha / 255.;
        }
        let mut paint = self.initial;
        for change in &self.changes {
            let end = if change.end == 0. {
                duration
            } else {
                change.end
            };
            let t = fraction(time, change.begin, end);
            if t > 0. {
                paint.apply(
                    change.tag,
                    if change.power == 1. {
                        t
                    } else {
                        t.powf(change.power)
                    },
                );
            }
        }
        frame.scale = paint.scale;
        frame.rotation = paint.rotation;
        frame.style.rgba = paint.colors[0];
        frame.style.size = (paint.size / self.height).clamp(0.005, 0.5);
        frame.style.outline =
            paint.strokes[0].map(|n| ((n / self.height).min(0.1), paint.colors[2]));
        frame.style.shadow =
            paint.strokes[1].map(|n| ((n / self.height).min(0.1), paint.colors[3]));
        frame.karaoke = self
            .beats
            .iter()
            .map(|b| {
                let from = f64::from(b.from);
                Syllable {
                    start: b.start,
                    end: b.end,
                    progress: fraction(time, from, if b.sweep { b.to.into() } else { from }),
                    secondary: paint.colors[1],
                    outline: !b.hide || time >= from,
                }
            })
            .collect();
    }
}

impl Program {
    // Called at the same UTF-16 offsets as decorated text, after drawing
    // commands and escapes have been removed.
    pub(in crate::captions) fn inline(&mut self, command: &str, units: u16) {
        if command.starts_with("move(") || command.starts_with("fad") {
            self.command(command);
            return;
        }
        if let Some(at) = command.strip_prefix("kt") {
            self.next = at.trim().parse::<u16>().ok().map(|n| 10 * u32::from(n));
            return;
        }
        let (sweep, hide, value) = if let Some(value) = command
            .strip_prefix("kf")
            .or_else(|| command.strip_prefix('K'))
        {
            (true, false, value)
        } else if let Some(value) = command.strip_prefix("ko") {
            (false, true, value)
        } else if let Some(value) = command.strip_prefix('k') {
            (false, false, value)
        } else {
            return;
        };
        let Ok(length) = value.trim().parse::<u16>() else {
            return;
        };
        let from = self
            .next
            .take()
            .unwrap_or_else(|| self.beats.last().map_or(0, |b| b.to));
        self.close(units);
        if self.beats.len() < 64 {
            self.beats.push(Beat {
                start: units,
                end: units,
                from,
                to: from + 10 * u32::from(length),
                sweep,
                hide,
            });
        }
    }

    pub(in crate::captions) fn close(&mut self, units: u16) {
        if let Some(beat) = self.beats.last_mut()
            && beat.end == beat.start
        {
            if beat.start == units {
                self.beats.pop();
            } else {
                beat.end = units;
            }
        }
    }

    pub(super) fn reset(&mut self) {
        self.changes.clear();
    }

    pub(super) fn finish(
        mut self,
        initial: Paint,
        width: f64,
        height: f64,
        positioned: bool,
    ) -> Option<Effects> {
        if let Some([a, b, c, d, e, f]) = self.motion {
            self.motion = (!positioned && a.max(c) <= width && b.max(d) <= height).then_some([
                a / width,
                b / height,
                c / width,
                d / height,
                e,
                f,
            ]);
        }
        if self.beats.is_empty()
            && self.motion.is_none()
            && self.fade.is_none()
            && self.changes.is_empty()
        {
            return None;
        }
        self.initial = initial;
        self.height = height;
        Some(Effects::Source(Arc::new(self)))
    }

    pub(super) fn command(&mut self, command: &str) {
        let Some((tag, body)) = command.strip_suffix(')').and_then(|s| s.split_once('(')) else {
            return;
        };
        let (params, tags) = body.split_at(body.find('\\').unwrap_or(body.len()));
        let mut values = [0.; 7];
        let mut n = 0;
        if !params.is_empty() {
            let Some(params) = (if tags.is_empty() {
                Some(params)
            } else {
                params.strip_suffix(',')
            }) else {
                return;
            };
            for s in params.split(',') {
                let Some(v) =
                    decimal::number(s.trim()).filter(|v| (0.0..=u32::MAX as f64).contains(v))
                else {
                    return;
                };
                if n == values.len() {
                    return;
                }
                values[n] = v;
                n += 1;
            }
        }
        let [a, b, c, d, e, f, g] = values;
        match tag {
            "move" if self.motion.is_none() && matches!(n, 4 | 6) && e <= f => {
                self.motion = Some([a, b, c, d, e, f])
            }
            "fad" if self.fade.is_none() && n == 2 => {
                self.fade = Some([255., 0., 255., 0., a, b, -1.])
            }
            "fade"
                if self.fade.is_none()
                    && n == 7
                    && a.max(b).max(c) <= 255.
                    && d <= e
                    && e <= f
                    && f <= g =>
            {
                self.fade = Some(values)
            }
            "t" => {
                let (begin, end, power) = match n {
                    0 => (0., 0., 1.),
                    1 => (0., 0., a),
                    2 => (a, b, 1.),
                    3 => (a, b, c),
                    _ => return,
                };
                if begin > end || power <= 0. {
                    return;
                }
                for command in super::static_commands(tags) {
                    if self.changes.len() >= 32 {
                        break;
                    }
                    if let Some(tag) = target(command) {
                        self.changes.push(Change {
                            begin,
                            end,
                            power,
                            tag,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn scale(s: &str) -> Option<f64> {
    decimal::number(s.trim())
        .filter(|v| (0.0..=400.).contains(v))
        .map(|v| v / 100.)
}

pub(super) fn angle(s: &str) -> Option<f64> {
    decimal::number(s.trim()).filter(|v| (-3600.0..=3600.).contains(v))
}

fn target(c: &str) -> Option<Tag> {
    if let Some(s) = c.strip_prefix("fscx") {
        return Some(Tag::Scale(0, scale(s)?));
    }
    if let Some(s) = c.strip_prefix("fscy") {
        return Some(Tag::Scale(1, scale(s)?));
    }
    if let Some(s) = c.strip_prefix("frz").or_else(|| c.strip_prefix("fr")) {
        return Some(Tag::Rotation(angle(s)?));
    }
    if let Some(s) = c.strip_prefix("fs") {
        return Some(Tag::Size(number(s)?));
    }
    if let Some(s) = c.strip_prefix("bord") {
        return Some(Tag::Stroke(0, depth(s)?));
    }
    if let Some(s) = c.strip_prefix("shad") {
        return Some(Tag::Stroke(1, depth(s)?));
    }
    if let Some(s) = c.strip_prefix("alpha") {
        return Some(Tag::Alpha(None, opacity(s)?));
    }
    if let Some(s) = c.strip_prefix('c') {
        return Some(Tag::Color(0, color(s)?));
    }
    let [component @ b'1'..=b'4', kind, ..] = c.as_bytes() else {
        return None;
    };
    let i = usize::from(component - b'1');
    match kind {
        b'c' => Some(Tag::Color(i, color(&c[2..])?)),
        b'a' => Some(Tag::Alpha(Some(i), opacity(&c[2..])?)),
        _ => None,
    }
}
