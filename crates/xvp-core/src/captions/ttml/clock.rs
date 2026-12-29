//! TTML2 §I.2.2 media time. Use one scale for the document so that
//! adding two frame offsets gives the same boundary as one longer offset.
use super::{LIMIT, SECOND, parameter};
use roxmltree::Node;

#[derive(Clone, Copy)]
pub(super) struct Clock {
    units: u64,
    nominal: u64,
    subdivisions: u64,
    frame: u64,
    tick: u64,
    pub(super) smpte: bool,
    drop_ntsc: bool,
}

fn digits(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

// Exact media timestamps keep adjacent span boundaries equal even when
// reached by adding different offsets (e.g. 100ms + 200ms versus 0.3s).
fn decimal(value: &str, scale: u64) -> Option<u128> {
    let (whole, fraction) = match value.split_once('.') {
        Some((whole, part)) if part.len() <= 9 => {
            let divisor = 10_u64.pow(part.len() as u32);
            if divisor > scale {
                return None;
            }
            (whole, digits(part)?.checked_mul(scale / divisor)?)
        }
        Some(_) => return None,
        None => (value, 0),
    };
    Some(u128::from(digits(whole)?) * u128::from(scale) + u128::from(fraction))
}

fn positive(text: &str) -> Option<u64> {
    digits(text).filter(|n| (1..=u32::MAX as u64).contains(n))
}

impl Clock {
    pub(super) fn read(root: Node<'_, '_>) -> Option<Self> {
        // Preserve the restricted clock syntax of unnamespaced sidecars.
        if root.tag_name().namespace().is_none() {
            return Some(Self {
                units: 1,
                nominal: 0,
                subdivisions: 1,
                frame: 0,
                tick: 0,
                smpte: false,
                drop_ntsc: false,
            });
        }
        let attr = |name| parameter(root, name);
        let smpte = attr("timeBase") == Some("smpte");
        let nominal = positive(attr("frameRate").unwrap_or("30"))?;
        let subdivisions = positive(attr("subFrameRate").unwrap_or("1"))?;
        let mut ratio = attr("frameRateMultiplier")
            .unwrap_or("1 1")
            .split_ascii_whitespace();
        let numerator = positive(ratio.next()?)?;
        let denominator = positive(ratio.next()?)?;
        if ratio.next().is_some() || attr("markerMode").is_some_and(|s| s != "continuous") {
            return None;
        }
        let drop_ntsc = match attr("dropMode") {
            Some("dropNTSC") if smpte && nominal == 30 => true,
            Some("nonDrop") | None => false,
            _ => return None,
        };
        let ticks = positive(attr("tickRate").unwrap_or("1"))?;
        let units = nominal
            .checked_mul(numerator)?
            .checked_mul(subdivisions)?
            .checked_mul(ticks)?;
        let frame = denominator.checked_mul(subdivisions)?.checked_mul(ticks)?;
        let tick = if attr("tickRate").is_none() && attr("frameRate").is_some() {
            frame / subdivisions
        } else {
            units / ticks
        };
        Some(Self {
            units,
            nominal,
            subdivisions,
            frame,
            tick,
            smpte,
            drop_ntsc,
        })
    }

    pub(super) fn scale(self, nanos: u64) -> u128 {
        u128::from(nanos) * u128::from(self.units)
    }

    pub(super) fn seconds(self, value: u128) -> f64 {
        value as f64 / self.scale(SECOND) as f64
    }

    fn clock_time(self, hours: &str, rest: &str) -> Option<u128> {
        let (minutes, rest) = rest.split_once(':')?;
        if hours.len() < 2 || minutes.len() != 2 {
            return None;
        }
        let hours = digits(hours)?;
        let minutes = digits(minutes)?;
        if hours >= 1000 || minutes >= 60 {
            return None;
        }
        let (seconds, fraction) = if let Some((seconds, frames)) = rest.split_once(':') {
            let (frames, sub) = frames.split_once('.').unwrap_or((frames, "0"));
            if frames.len() < 2 || seconds.len() != 2 {
                return None;
            }
            let frames = digits(frames)?;
            let sub = digits(sub)?;
            if frames >= self.nominal || sub >= self.subdivisions {
                return None;
            }
            if self.drop_ntsc && minutes % 10 != 0 && seconds == "00" && frames < 2 {
                return None;
            }
            let fraction = u128::from(frames) * u128::from(self.frame)
                + u128::from(sub) * u128::from(self.frame / self.subdivisions);
            (
                digits(seconds)? * SECOND,
                fraction.checked_mul(SECOND.into())?,
            )
        } else {
            if rest.split('.').next()?.len() != 2 {
                return None;
            }
            (u64::try_from(decimal(rest, SECOND)?).ok()?, 0)
        };
        if seconds >= 60 * SECOND {
            return None;
        }
        let minutes = hours * 60 + minutes;
        let elapsed = u128::from(minutes * 60 * SECOND + seconds);
        if self.smpte {
            // SMPTE numbers pictures, even when the effective frame rate is fractional.
            let skipped = if self.drop_ntsc {
                2 * (minutes - minutes / 10)
            } else {
                0
            };
            return (elapsed * u128::from(self.nominal))
                .checked_sub(u128::from(skipped * SECOND))?
                .checked_mul(u128::from(self.frame))?
                .checked_add(fraction);
        }
        self.scale(minutes * 60 * SECOND + seconds)
            .checked_add(fraction)
    }

    pub(super) fn time(self, value: &str) -> Option<u128> {
        let result = if let Some((hours, rest)) = value.split_once(':') {
            self.clock_time(hours, rest)?
        } else if let Some(ms) = value.strip_suffix("ms") {
            self.scale(u64::try_from(decimal(ms, SECOND / 1000)?).ok()?)
        } else {
            let (number, suffix) = value.split_at_checked(value.len().checked_sub(1)?)?;
            let (scale, units) = match suffix {
                "s" => (SECOND, self.units),
                "m" => (60 * SECOND, self.units),
                "h" => (3600 * SECOND, self.units),
                "f" if self.frame > 0 => (SECOND, self.frame),
                "t" if self.tick > 0 => (SECOND, self.tick),
                _ => return None,
            };
            decimal(number, scale)?.checked_mul(u128::from(units))?
        };
        (result <= self.scale(LIMIT)).then_some(result)
    }
}
