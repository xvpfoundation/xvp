//! Decimal numbers in text.

/// Read what `str::parse` reads, except for infinity. That one brings a table which hardly
/// compresses, 15 KB of what a web page loads before its first picture.
///
/// The result is the nearest number for up to 19 digits and as many places. No file has more,
/// and beyond that the last bits can differ.
pub(crate) fn number(text: &str) -> Option<f64> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1., rest),
        None => (1., text.strip_prefix('+').unwrap_or(text)),
    };
    let (digits, mut power) = match text.split_once(['e', 'E']) {
        Some((digits, power)) => (digits, power.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let (mut whole, mut behind, mut any) = (0_u64, false, false);
    for byte in digits.bytes() {
        match byte {
            b'0'..=b'9' => {
                any = true;
                let kept = whole < 10_u64.pow(18);
                if kept {
                    whole = whole * 10 + u64::from(byte - b'0');
                }
                power = power.saturating_add(i32::from(!kept) - i32::from(behind));
            }
            b'.' if !behind => behind = true,
            _ => return None,
        }
    }
    let size = match power {
        _ if whole == 0 => 0.,
        0..=19 => (u128::from(whole) * 10_u128.pow(power.unsigned_abs())) as f64,
        -19..0 => {
            // As many bits as there is room for. The last one says whether there would be more.
            let below = 10_u128.pow(power.unsigned_abs());
            let room = u128::from(whole).leading_zeros();
            let above = u128::from(whole) << room;
            let exact = above.is_multiple_of(below);
            ((above / below) | u128::from(!exact)) as f64 / (1_u128 << room) as f64
        }
        _ => whole as f64 * 10_f64.powi(power),
    };
    any.then_some(sign * size)
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_number_is_the_one_that_the_standard_library_reads() {
        let mut state = 1_u64;
        let mut random = |below: u64| {
            // The generator of Knuth's MMIX, whose upper bits are the good ones.
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        for _ in 0..200_000 {
            let (before, after) = (random(12), random(8));
            let mut text = String::from(["", "-", "+"][random(3) as usize]);
            text.extend((0..=before).map(|_| char::from(b'0' + random(10) as u8)));
            text.push('.');
            text.extend((0..after).map(|_| char::from(b'0' + random(10) as u8)));
            if random(4) == 0 {
                text += &format!("e{}", random(12) as i64 - 6);
            }
            assert_eq!(number(&text), text.parse().ok(), "{text}");
        }
    }

    #[test]
    fn what_is_no_number_is_refused_like_the_standard_library_does() {
        for text in [
            "", ".", "-", "+", "e5", ".e5", "1e", "1e+", "--1", "+-1", "1.2.3", "1,5", " 1", "1 ",
            "0x10", "1_000", "٣", "5.", ".5", "-.5", "+.5", "0", "-0", "00012", "1E3", "1e+3",
            "1e-3",
        ] {
            assert_eq!(number(text), text.parse().ok(), "{text}");
        }
        assert_eq!(
            [number("inf"), number("NaN"), number("infinity")],
            [None; 3]
        );
        // The smallest and the largest that need a power, and one without an end.
        assert_eq!(number("0e999"), Some(0.));
        assert_eq!(number("1e999"), Some(f64::INFINITY));
        assert_eq!(number("1e-999"), Some(0.));
        let third = format!("0.{}", "3".repeat(5000));
        assert!((number(&third).unwrap() - 1. / 3.).abs() < 1e-15);
        assert_eq!(number(&"9".repeat(400)), Some(f64::INFINITY));
    }
}
