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
    /// Optional foreground in 0xRRGGBB, before a viewer's own color.
    pub color: Option<u32>,
}

// The first eight names are the WebVTT default text classes.
const COLORS: &[(&str, u32)] = &[
    ("white", 0xffffff),
    ("lime", 0x00ff00),
    ("cyan", 0x00ffff),
    ("red", 0xff0000),
    ("yellow", 0xffff00),
    ("magenta", 0xff00ff),
    ("blue", 0x0000ff),
    ("black", 0),
    ("aqua", 0x00ffff),
    ("fuchsia", 0xff00ff),
    ("green", 0x008000),
    ("teal", 0x008080),
    ("navy", 0x000080),
    ("maroon", 0x800000),
    ("olive", 0x808000),
    ("purple", 0x800080),
    ("gray", 0x808080),
    ("silver", 0xc0c0c0),
];

pub(super) fn color(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u32::from_str_radix(hex, 16).ok())?;
    }
    COLORS
        .iter()
        .find_map(|&(name, rgb)| value.eq_ignore_ascii_case(name).then_some(rgb))
}

#[derive(Default)]
struct Decorations<'a> {
    colors: Vec<(&'a str, Option<u32>)>,
    depth: [u16; 4],
    drawing: bool,
    color: Option<u32>,
}

fn font_color(mut attrs: &str) -> Option<u32> {
    while let Some((key, rest)) = attrs.split_once('=') {
        let rest = rest.trim_start();
        let (value, next) = if let Some(quote @ ('\'' | '"')) = rest.chars().next() {
            rest[1..].split_once(quote)?
        } else {
            rest.split_once(char::is_whitespace).unwrap_or((rest, ""))
        };
        if key.trim().eq_ignore_ascii_case("color") {
            return color(value);
        }
        attrs = next;
    }
    None
}

impl<'a> Decorations<'a> {
    fn flags(&self) -> u8 {
        self.depth
            .iter()
            .enumerate()
            .fold(0, |mask, (i, &depth)| mask | (u8::from(depth > 0) << i))
    }

    fn tag(&mut self, tag: &'a str) {
        let bare = tag.strip_prefix('/').unwrap_or(tag);
        let (head, attrs) = bare.split_once(char::is_whitespace).unwrap_or((bare, ""));
        let mut classes = head.split('.');
        let name = classes.next().unwrap_or("");
        let font = name.eq_ignore_ascii_case("font");
        if font || matches!(name, "c" | "b" | "i" | "u" | "v" | "lang" | "ruby" | "rt") {
            if tag.starts_with('/') {
                if self
                    .colors
                    .last()
                    .is_some_and(|(key, _)| key.eq_ignore_ascii_case(name))
                {
                    self.color = self.colors.pop().and_then(|(_, previous)| previous);
                }
            } else {
                self.colors.push((name, self.color));
                let next = if font {
                    font_color(attrs)
                } else {
                    classes.find_map(|class| {
                        COLORS[..8]
                            .iter()
                            .find_map(|&(key, rgb)| (key == class).then_some(rgb))
                    })
                };
                self.color = next.or(self.color);
            }
        }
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

    fn override_block(
        &mut self,
        commands: &str,
        units: u16,
        mut program: Option<&mut super::ass::Program>,
    ) {
        for command in super::ass::static_commands(commands) {
            if let Some(effects) = &mut program {
                effects.inline(command, units);
            }
            if matches!(command, "1c" | "c") {
                self.color = None;
            } else if let Some(color) = super::ass::primary(command) {
                self.color = Some(color >> 8);
            }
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
pub(super) fn decorate(
    runs: &mut Vec<StyleRun>,
    start: u16,
    end: u16,
    flags: u8,
    color: Option<u32>,
) {
    if (flags == 0 && color.is_none()) || start == end {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.end == start
        && last.flags == flags
        && last.color == color
    {
        last.end = end;
    } else if runs.len() < MAX_RUNS {
        runs.push(StyleRun {
            start,
            end,
            flags,
            color,
        });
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
    read(text, ass, None)
}

pub(super) fn read(
    text: &str,
    ass: bool,
    mut program: Option<&mut super::ass::Program>,
) -> Option<(String, Vec<StyleRun>)> {
    if text.len() > super::MAX_CUE_BYTES {
        return None;
    }
    let mut result = String::new();
    let mut runs: Vec<StyleRun> = Vec::new();
    let mut style = Decorations::default();
    let mut units = 0;
    let mut rest = text.trim();
    let mut flags = 0;
    let mut ruby = false;
    let mut fallback = false;
    let mut reading = None;
    while let Some(mut c) = rest.chars().next() {
        let input = rest;
        rest = &rest[c.len_utf8()..];
        // Many SubRip and WebVTT files carry ASS overrides such as {\an8}.
        if c == '{' && rest.starts_with('\\') {
            let Some((block, tail)) = rest.split_once('}') else {
                break;
            };
            style.override_block(block, units, program.as_deref_mut());
            flags = style.flags();
            rest = tail;
            continue;
        }
        if !ass && c == '<' && opens_tag(rest) {
            let Some((tag, tail)) = rest.split_once('>') else {
                break;
            };
            match tag.split([' ', '.']).next() {
                Some("ruby") => ruby = true,
                Some("rp") if ruby => fallback = true,
                Some("/rp") => fallback = false,
                Some("rt") if ruby => reading = Some(units),
                Some("/rt" | "/ruby") => {
                    if reading.take().is_some_and(|start| start < units) {
                        result.push(')');
                        decorate(&mut runs, units, units + 1, flags, style.color);
                        units += 1;
                    }
                    if tag == "/ruby" {
                        ruby = false;
                        fallback = false;
                    }
                }
                _ => {}
            }
            style.tag(tag);
            flags = style.flags();
            rest = tail;
            continue;
        }
        if style.drawing || fallback {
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
        let start = units;
        if reading == Some(units) {
            if c.is_whitespace() {
                continue;
            }
            result.push('(');
            units += 1;
        }
        result.push(c);
        units += c.len_utf16() as u16;
        decorate(&mut runs, start, units, flags, style.color);
    }
    if let Some(program) = program {
        program.close(units);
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
                    flags: 1,
                    color: None,
                },
                StyleRun {
                    start: 3,
                    end: 4,
                    flags: 3,
                    color: None,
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
    fn ass_transforms_do_not_leak_into_static_decoration() {
        let (text, runs) = parse(r"A{\t(\b1\i1\p1)\c&H0000FF&}B{\c}C", true).unwrap();
        assert_eq!(text, "ABC");
        assert_eq!(
            runs,
            [StyleRun {
                start: 1,
                end: 2,
                color: Some(0xff0000),
                flags: 0
            }]
        );
    }

    #[test]
    fn readings_do_not_run_into_the_base_or_move_the_next_style() {
        let (text, runs) = parse(
            "<ruby>漢字<rt>かんじ</rt></ruby><i>です</i><ruby>木<rt></rt></ruby>",
            false,
        )
        .unwrap();
        assert_eq!(text, "漢字(かんじ)です木");
        assert_eq!((runs[0].start, runs[0].end), (7, 9));
    }

    #[test]
    fn unquoted_colors_and_spaces_before_ruby_keep_their_ranges() {
        let (text, runs) = parse(
            "<font face=Sans>前</font><font color=red><ruby>木<rt> き</rt></ruby></font>",
            false,
        )
        .unwrap();
        assert_eq!(text, "前木(き)");
        assert_eq!(runs.len(), 1);
        assert_eq!(
            (runs[0].start, runs[0].end, runs[0].color),
            (1, 5, Some(0xff0000))
        );
    }

    #[test]
    fn colors_follow_their_tag_and_leave_only_text() {
        let (text, runs) = parse(
            r##"<font color="#ffcc00">A<c.red>🙂</c>B</font><c.not-a-color>C</c>"##,
            false,
        )
        .unwrap();
        assert_eq!(text, "A🙂BC");
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].color, Some(0xffcc00));
        assert_eq!(
            (runs[1].start, runs[1].end, runs[1].color),
            (1, 3, Some(0xff0000))
        );
        assert_eq!(runs[2].color, runs[0].color);
    }

    #[test]
    fn only_known_colors_reach_the_renderer() {
        for (name, value) in &COLORS[..8] {
            let (_, runs) = parse(&format!("<c.{name}><b>A</b>B</c>!"), false).unwrap();
            assert_eq!(runs[0].color, Some(*value));
            assert_eq!((runs[0].flags, runs[1].flags, runs[1].end), (1, 0, 2));
        }
        let (_, runs) = parse(
            "<font face='Bold' color = 'BLUE'>A<font color='url(x)'>B</font>C</font>D",
            false,
        )
        .unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].color, runs[0].end), (Some(255), 3));
        assert!(
            parse("<c.green>text</c><font color='#-00000'>text</font>", false)
                .unwrap()
                .1
                .is_empty()
        );
        let (_, runs) = parse(&"<c.red>x</c>".repeat(1000), false).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].end, 1000);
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
