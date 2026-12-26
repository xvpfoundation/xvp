//! Encode bounded plain cues for the default libass track. Only fixed
//! decoration toggles can create commands. Never interpolate markup.
use xvp_core::captions::StyleRun;

pub(crate) fn escaped(text: &str, styles: &[StyleRun]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut spans = styles.iter();
    let mut run = spans.next();
    let mut flags = 0;
    let mut offset = 0;
    for ch in text.chars() {
        while run.is_some_and(|s| usize::from(s.end) <= offset) {
            run = spans.next();
        }
        let next = run
            .filter(|s| usize::from(s.start) <= offset)
            .map_or(0, |s| s.flags & 15);
        if flags != next {
            result.push('{');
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
                    flags: 255
                }]
            ),
            r"1{\b1\i1\u1\s1}2{\b0\i0\u0\s0}3"
        );
    }
}
