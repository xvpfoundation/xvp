//! Translate a small set of text decorations to bounded spans. Never forward
//! tag names, attributes or ASS commands to a platform renderer.
const MAX_RUNS: usize = 64;

/// Half-open UTF-16 offsets for a decorated portion of the plain cue text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleRun {
    /// Start, inclusive.
    pub start: u16,
    /// End, exclusive.
    pub end: u16,
    /// Bold, italic, underline and strike-through occupy bits 0 through 3.
    pub flags: u8,
}

#[derive(Default)]
struct Decorations {
    depth: [u16; 4],
    drawing: bool,
}

impl Decorations {
    fn flags(&self) -> u8 {
        self.depth
            .iter()
            .enumerate()
            .fold(0, |mask, (i, &depth)| mask | (u8::from(depth > 0) << i))
    }

    fn tag(&mut self, tag: &str) {
        let name = tag
            .strip_prefix('/')
            .unwrap_or(tag)
            .split([' ', '.'])
            .next()
            .unwrap_or("");
        let Some(index) = ["b", "i", "u", "s"]
            .iter()
            .position(|v| name.eq_ignore_ascii_case(v))
        else {
            return;
        };
        let depth = &mut self.depth[index];
        if tag.starts_with('/') {
            *depth = depth.saturating_sub(1);
        } else {
            *depth += 1;
        }
    }

    fn override_block(&mut self, commands: &str) {
        for command in commands.split('\\').skip(1) {
            if command.starts_with('r') {
                *self = Self::default();
                continue;
            }
            let Some((name, value)) = command.split_at_checked(1) else {
                continue;
            };
            let Ok(value) = value.trim().parse::<i32>() else {
                continue;
            };
            if name == "p" {
                self.drawing = value > 0;
            } else if let Some(i) = ["b", "i", "u", "s"].iter().position(|v| *v == name) {
                self.depth[i] = u16::from(value != 0);
            }
        }
    }
}

fn entity(source: &str) -> Option<(&'static str, char)> {
    [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&nbsp;", '\u{a0}'),
        ("&lrm;", '\u{200e}'),
        ("&rlm;", '\u{200f}'),
        ("&quot;", '"'),
        ("&apos;", '\''),
    ]
    .into_iter()
    .find(|(name, _)| source.starts_with(name))
}

/// Add an already decoded range. The 16 KiB cue limit keeps its UTF-16
/// offsets representable. Hitting the decoration limit never drops text.
pub(super) fn decorate(runs: &mut Vec<StyleRun>, start: u16, end: u16, flags: u8) {
    if flags == 0 || start == end {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.end == start
        && last.flags == flags
    {
        last.end = end;
    } else if runs.len() < MAX_RUNS {
        runs.push(StyleRun { start, end, flags });
    }
}

// A name, the end of an element, or a WebVTT time such as <00:00:01.500>.
fn opens_tag(rest: &str) -> bool {
    match rest.as_bytes().first() {
        Some(b'/' | b'a'..=b'z' | b'A'..=b'Z') => true,
        Some(b'0'..=b'9') => rest.split_once('>').is_some_and(|(time, _)| {
            time.contains(':') && time.bytes().all(|b| matches!(b, b'0'..=b'9' | b':' | b'.'))
        }),
        _ => false,
    }
}

pub(super) fn parse(text: &str, ass: bool) -> Option<(String, Vec<StyleRun>)> {
    if text.len() > super::MAX_CUE_BYTES {
        return None;
    }
    let mut result = String::new();
    let mut runs: Vec<StyleRun> = Vec::new();
    let mut style = Decorations::default();
    let mut units = 0;
    let mut rest = text.trim();
    let mut flags = 0;
    while let Some(mut c) = rest.chars().next() {
        let input = rest;
        rest = &rest[c.len_utf8()..];
        // Many SubRip and WebVTT files carry ASS overrides such as {\an8}.
        if c == '{' && rest.starts_with('\\') {
            let Some((block, tail)) = rest.split_once('}') else {
                break;
            };
            style.override_block(block);
            flags = style.flags();
            rest = tail;
            continue;
        }
        if !ass && c == '<' && opens_tag(rest) {
            let Some((tag, tail)) = rest.split_once('>') else {
                break;
            };
            style.tag(tag);
            flags = style.flags();
            rest = tail;
            continue;
        }
        if style.drawing {
            continue;
        }
        if ass && c == '\\' {
            match rest.as_bytes().first() {
                Some(b'h') => {
                    c = '\u{a0}';
                    rest = &rest[1..];
                }
                Some(b'n' | b'N') => {
                    c = '\n';
                    rest = &rest[1..];
                }
                _ => {}
            }
        } else if !ass
            && c == '&'
            && let Some((name, decoded)) = entity(input)
        {
            c = decoded;
            rest = &input[name.len()..];
        }
        if c.is_control() && c != '\n' {
            continue;
        }
        result.push(c);
        let start = units;
        units += c.len_utf16() as u16;
        decorate(&mut runs, start, units, flags);
    }
    (!result.is_empty()).then_some((result, runs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_tags_have_unicode_offsets_and_never_reparse_entities() {
        let (text, runs) =
            parse("🌅<b>海<i>ن</i></b> &lt;b&gt; &amp; <img src=x>ok", false).unwrap();
        assert_eq!(text, "🌅海ن <b> & ok");
        assert_eq!(
            runs,
            [
                StyleRun {
                    start: 2,
                    end: 3,
                    flags: 1
                },
                StyleRun {
                    start: 3,
                    end: 4,
                    flags: 3
                }
            ]
        );
    }

    #[test]
    fn ass_overrides_are_local_and_vector_paths_are_skipped() {
        let (text, runs) = parse(r"{\b1\u1}A{\b0}B{\p1}m 1 1{\p0\r}C", true).unwrap();
        assert_eq!(text, "ABC");
        assert_eq!(runs.iter().map(|r| r.flags).collect::<Vec<_>>(), [5, 4]);
    }

    #[test]
    fn times_and_overrides_inside_a_cue_are_not_text() {
        let plain = |text| parse(text, false).unwrap().0;
        assert_eq!(
            plain("I<00:00:00.320><c> am</c><00:01.5> here"),
            "I am here"
        );
        assert_eq!(plain("1 <2 and 3> 2, <3:4 x>"), "1 <2 and 3> 2, <3:4 x>");
        let (text, runs) = parse(r"{\an8}Up {\i1}there", false).unwrap();
        assert_eq!(text, "Up there");
        assert_eq!((runs[0].start, runs[0].end), (3, 8));
        assert_eq!(plain("{not an override}"), "{not an override}");
    }

    #[test]
    fn excessive_styling_keeps_all_plain_text() {
        let (text, runs) = parse(&"<i>x</i>y".repeat(1000), false).unwrap();
        assert_eq!(text.len(), 2000);
        assert_eq!(runs.len(), MAX_RUNS);
    }
}
