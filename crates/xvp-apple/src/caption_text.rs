//! Encode bounded plain cues for the default libass track. Only fixed
//! decoration toggles can create commands. Never interpolate markup.
use std::fmt::Write;
use xvp_core::captions::StyleRun;

pub(crate) fn escaped(text: &str, styles: &[StyleRun]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut spans = styles.iter();
    let mut run = spans.next();
    let mut flags = 0;
    let mut color = None;
    let mut offset = 0;
    for ch in text.chars() {
        while run.is_some_and(|s| usize::from(s.end) <= offset) {
            run = spans.next();
        }
        let current = run.filter(|s| usize::from(s.start) <= offset);
        let next = current.map_or(0, |s| s.flags & 15);
        let ink = current.and_then(|s| s.color);
        if flags != next || color != ink {
            result.push('{');
            if color != ink {
                result.push_str(r"\1c");
                if let Some(rgb) = ink {
                    let bgr = rgb.swap_bytes() >> 8;
                    let _ = write!(result, "&H{bgr:06X}&");
                }
                color = ink;
            }
            for (mask, letter) in [(1, 'b'), (2, 'i'), (4, 'u'), (8, 's')] {
                if (flags ^ next) & mask != 0 {
                    result.push('\\');
                    result.push(letter);
                    result.push(if next & mask != 0 { '1' } else { '0' });
                }
            }
            result.push('}');
            flags = next;
        }
        match ch {
            '\\' => result.push_str("\\\u{2060}"),
            '{' => result.push_str(r"\{"),
            '}' => result.push_str(r"\}"),
            '\n' => result.push_str(r"\N"),
            _ => result.push(ch),
        }
        offset += ch.len_utf16();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_colors_are_numbers_and_reset_when_the_run_ends() {
        let cues = xvp_core::captions::parse("WEBVTT\n\n00:01.000 --> 00:02.000\n<c.red>山</c>B\n")
            .unwrap();
        let cue = &cues[0];
        assert_eq!(crate::player::cue(cue)["colors"][0], 0xff0000);
        assert_eq!(escaped(&cue.text, &cue.styles), r"{\1c&H0000FF&}山{\1c}B");
    }

    #[test]
    fn ttml_spans_count_utf16_without_forwarding_literal_commands() {
        let doc = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling"><body><p dur="1s">🌅<span s:fontWeight="bold">海<span s:fontStyle="italic">ن</span></span><br/>{\pos(1,1)}\N</p></body></tt>"#;
        let cues = xvp_core::captions::parse(doc).unwrap();
        let cue = &cues[0];
        let output = escaped(&cue.text, &cue.styles);
        assert!(output.starts_with(r"🌅{\b1}海{\i1}ن{\b0\i0}\N"));
        assert!(!output.contains(r"\pos"));
        assert_eq!(output.matches(r"\N").count(), 1);
        assert_eq!(
            escaped(
                "123",
                &[StyleRun {
                    start: 1,
                    end: 2,
                    flags: 255,
                    color: None
                }]
            ),
            r"1{\b1\i1\u1\s1}2{\b0\i0\u0\s0}3"
        );
    }
}
