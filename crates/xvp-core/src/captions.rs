//! Bounded captions shared by file and packet adapters.
//! Text is never interpreted as HTML or executable styling.
pub mod ass;
pub mod bitmap;
pub mod broadcast;
pub mod carried;
mod cea608;
mod cea708;
mod cea_video;
mod dvb;
pub mod fragment;
pub mod layout;
mod legacy;
mod markup;
mod pgs;
mod picture;
pub mod pictures;
mod regions;
pub mod segment;
pub mod teletext;
mod ttml;
mod vobsub;
use crate::decimal;
use crate::order::{rank, sort_by_key};
pub use markup::StyleRun;
pub use picture::{Picture, Place};
pub use regions::Region;
use std::sync::Arc;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_CUE_BYTES: usize = 16 * 1024;
const MAX_CUES: usize = 20_000;

/// One half-open interval on the media clock, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    /// Inclusive presentation time.
    pub start: f64,
    /// Exclusive end time. Infinite for a picture that stays until another one comes.
    pub end: f64,
    /// Unicode text with explicit line breaks. Empty if there is a picture.
    pub text: String,
    /// Bounded decorations in plain-text order.
    pub styles: Vec<StyleRun>,
    /// Optional caption placement, normalized to the video.
    pub placement: Option<Placement>,
    /// Named ASS or SSA styling shared by copies of this cue.
    pub appearance: Option<Arc<ass::Appearance>>,
    /// What to show in place of a text, for a subtitle that is a picture.
    pub picture: Option<Arc<Picture>>,
}

/// Direction of successive lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// Horizontal text with successive lines below.
    #[default]
    Horizontal,
    /// Vertical text with successive lines to the left.
    Left,
    /// Vertical text with successive lines to the right.
    Right,
}

/// The point on a cue box placed at (x, y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Horizontal fraction of video width.
    pub x: f64,
    /// Vertical fraction of video height.
    pub y: f64,
    /// Horizontal text anchor (0 for left, 0.5 for center, 1 for right).
    pub anchor_x: f64,
    /// Vertical text anchor (0 for top, 0.5 for center, 1 for bottom).
    pub anchor_y: f64,
    /// WebVTT line number. Zero starts at the first line and -1 at the last.
    /// The renderer offsets the block anchor by the measured line height.
    pub line: Option<i32>,
    /// Width for horizontal text or height for vertical text.
    pub size: Option<f64>,
    /// Inline alignment, independent of the box anchor.
    pub align: f64,
    /// Physical left/right alignment stays fixed for right-to-left text.
    pub physical: bool,
    /// With start/end and automatic position alignment, the renderer mirrors
    /// the inline anchor when the text has a right-to-left base direction.
    pub logical_anchor: bool,
    /// Direction of the text lines.
    pub direction: Direction,
    /// A shared fixed-height region for horizontal cues.
    pub region: Option<Region>,
}

fn percentage(value: &str) -> Option<(f64, Option<&str>)> {
    let (value, anchor) = value
        .split_once(',')
        .map_or((value, None), |(v, a)| (v, Some(a)));
    let digits = value.strip_suffix('%')?;
    if !digits.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    let percent = decimal::number(digits)?;
    (0.0..=100.0)
        .contains(&percent)
        .then_some((percent / 100., anchor))
}

fn placement<'a>(
    settings: impl Iterator<Item = &'a str>,
    regions: &regions::Regions<'_>,
) -> Option<Placement> {
    let mut region = None;
    let mut numbered = None;
    let mut position = None;
    let mut line = None;
    let mut align = 0.5;
    let mut physical = false;
    let mut size = None;
    let mut direction = Direction::Horizontal;
    for setting in settings {
        let Some((key, value)) = setting.split_once(':') else {
            continue;
        };
        match key {
            "position" => position = percentage(value),
            "region" => region = regions.get(value),
            "line" => {
                line = percentage(value);
                let (number, anchor) = value.split_once(',').unwrap_or((value, "start"));
                numbered =
                    if !number.starts_with('+') && matches!(anchor, "start" | "center" | "end") {
                        number.parse::<i32>().ok()
                    } else {
                        None
                    };
            }
            "align" => {
                physical = matches!(value, "left" | "right");
                align = match value {
                    "start" | "left" => 0.,
                    "end" | "right" => 1.,
                    _ => 0.5,
                }
            }
            "vertical" => match value {
                "rl" => direction = Direction::Left,
                "lr" => direction = Direction::Right,
                _ => {}
            },
            "size" => {
                size = percentage(value)
                    .and_then(|(n, anchor)| (anchor.is_none() && n > 0.).then_some(n))
            }
            _ => {}
        }
    }
    if let Some(mut region) = region
        && line.is_none()
        && numbered.is_none()
        && size.unwrap_or(1.) == 1.
        && direction == Direction::Horizontal
    {
        region.align = align;
        region.physical = physical;
        return Some(region);
    }
    if position.is_none()
        && line.is_none()
        && numbered.is_none()
        && align == 0.5
        && size.is_none()
        && direction == Direction::Horizontal
    {
        return None;
    }
    let (x, horizontal) = position.unwrap_or((if physical { align } else { 0.5 }, None));
    let (y, vertical) = match numbered {
        Some(n) if n < 0 => (1., Some("end")),
        Some(_) => (0., Some("start")),
        None => line.unwrap_or((0.93, Some("end"))),
    };
    let anchor_x = match horizontal {
        Some("line-left") => 0.,
        Some("line-right") => 1.,
        Some("center") => 0.5,
        _ => align,
    };
    let anchor_y = match vertical {
        Some("end") => 1.,
        Some("center") => 0.5,
        _ => 0.,
    };
    let (x, y, anchor_x, anchor_y) = match direction {
        Direction::Horizontal => (x, y, anchor_x, anchor_y),
        Direction::Right => (y, x, anchor_y, anchor_x),
        Direction::Left => (1. - y, x, 1. - anchor_y, anchor_x),
    };
    Some(Placement {
        x,
        y,
        anchor_x,
        anchor_y,
        line: numbered,
        size,
        align,
        physical,
        logical_anchor: !physical && align != 0.5 && matches!(horizontal, None | Some("auto")),
        direction,
        region: None,
    })
}

/// WebM stores the same settings as a WebVTT cue on a line of their own.
pub fn webvtt_placement(settings: &str) -> Option<Placement> {
    placement(settings.split_whitespace(), &regions::Regions::default())
}

// WebVTT §6.3. The settings start immediately after the third digit of the
// fraction. Some subtitle editors use the SubRip comma here too.
fn vtt_time(input: &str, numbered: bool) -> Option<(f64, &str)> {
    let value = input.trim_ascii_start();
    let point = value.find(['.', ','])?;
    // Some converted SubRip files keep the cue number and both comma timestamps.
    if !numbered && value.as_bytes()[point] == b',' {
        return None;
    }
    let (time, rest) = value.split_at_checked(point + 4)?;
    if !time[point + 1..].bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut fields = time[..point].rsplit(':');
    if fields.next()?.len() != 2
        || fields.next()?.len() != 2
        || !time[..point]
            .bytes()
            .all(|c| c.is_ascii_digit() || c == b':')
    {
        return None;
    }
    Some((timestamp(time)?, rest))
}

fn timestamp(value: &str) -> Option<f64> {
    clock(value, false)
}

fn clock(value: &str, subrip: bool) -> Option<f64> {
    // Some tools write whole seconds without a fraction.
    let value = value.trim();
    let (whole, fraction) = value.split_once([',', '.']).unwrap_or((value, "0"));
    if !subrip && value.contains(char::is_whitespace) {
        return None;
    }
    let fraction = fraction.trim();
    let mut fields = whole.rsplit(':').map(str::trim);
    let seconds = fields.next()?.parse::<u32>().ok()?;
    let minutes = fields.next()?.parse::<u32>().ok()?;
    let hours = fields.next().unwrap_or("0").parse::<u32>().ok()?;
    if fields.next().is_some()
        || hours > 999
        || minutes >= 60
        || seconds >= 60
        || !(1..=if subrip { 4 } else { 3 }).contains(&fraction.len())
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let sub = fraction.parse::<u32>().ok()?;
    Some(
        f64::from(hours * 3600 + minutes * 60 + seconds)
            + f64::from(sub) / 10f64.powi(fraction.len() as i32),
    )
}

/// Remove common styling directives from a text packet. In Matroska the
/// container already carries the start and duration of an ASS event.
pub fn packet(input: &str, ass: bool) -> Option<String> {
    styled_packet(input, ass).map(|(text, _)| text)
}

/// Decode a text packet and retain supported decorations separately from its text.
pub fn styled_packet(input: &str, ass: bool) -> Option<(String, Vec<StyleRun>)> {
    if input.len() > MAX_CUE_BYTES {
        return None;
    }
    let text = if ass {
        input.splitn(9, ',').nth(8)?
    } else {
        input
    };
    markup::parse(text, ass)
}

// 3GPP TS 26.245 §5.17.1.1. Style records are ordered and disjoint, so
// one walk over the characters suffices, even when some take two UTF-16 units.
fn mov_styles(input: &str, boxes: &[u8]) -> Option<Vec<StyleRun>> {
    let (count, records) = fragment::unique(boxes, b"styl").ok()?.split_first_chunk()?;
    if records.len() != 12 * usize::from(u16::from_be_bytes(*count)) {
        return None;
    }
    let mut runs = Vec::new();
    let mut chars = input.chars();
    let (mut index, mut offset) = (0, 0u16);
    let trim = input[..input.len() - input.trim_start().len()]
        .encode_utf16()
        .count() as u16;
    let end = input.trim().encode_utf16().count() as u16;
    let mut position = |target: u16| {
        if target < index {
            return None;
        }
        while index < target {
            offset += chars.next()?.len_utf16() as u16;
            index += 1;
        }
        Some(offset.saturating_sub(trim).min(end))
    };
    for row in records.as_chunks::<12>().0 {
        let start = position(u16::from_be_bytes([row[0], row[1]]))?;
        let end = position(u16::from_be_bytes([row[2], row[3]]))?;
        markup::decorate(&mut runs, start, end, row[6] & 7, None);
    }
    Some(runs)
}

/// Decode a sample of a text track in a film. MOV text has its length in two bytes in
/// front and can have boxes with styles behind. An ASS event in Matroska has fields
/// instead of times. None if it says nothing, is damaged or is too long.
pub fn sample(
    codec: &str,
    data: &[u8],
    script: &ass::Script,
    start: f64,
    end: f64,
) -> Option<(Cue, Option<ass::Appearance>)> {
    if data.len() > MAX_CUE_BYTES {
        return None;
    }
    let (data, boxes) = if codec == "mov_text" {
        let (length, rest) = data.split_first_chunk()?;
        rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))?
    } else {
        (data, &[][..])
    };
    let decoded;
    let input =
        if codec == "mov_text" && matches!(data.first_chunk(), Some(b"\xfe\xff" | b"\xff\xfe")) {
            let (pairs, extra) = data[2..].as_chunks::<2>();
            if !extra.is_empty() {
                return None;
            }
            let read = if data[0] == 0xfe {
                u16::from_be_bytes
            } else {
                u16::from_le_bytes
            };
            decoded = char::decode_utf16(pairs.iter().copied().map(read))
                .collect::<Result<String, _>>()
                .ok()?;
            &decoded
        } else {
            std::str::from_utf8(data).ok()?
        };
    let ass = matches!(codec, "ass" | "ssa");
    let (style, body) = if ass {
        let mut fields = input.splitn(9, ',');
        (fields.nth(2)?, fields.nth(5)?)
    } else {
        ("", input)
    };
    let mut program = ass.then(ass::Program::default);
    let (text, mut styles) = markup::read(body, ass, program.as_mut())?;
    if !boxes.is_empty()
        && text == input.trim()
        && let Some(runs) = mov_styles(input, boxes)
    {
        styles = runs;
    }
    let (placement, appearance) = script.resolve(style, body, program);
    Some((
        Cue {
            start,
            end,
            text,
            styles,
            placement,
            appearance: appearance.clone().map(Arc::new),
            picture: None,
        },
        appearance,
    ))
}

/// Parse a TTML segment ending at `end` on its original media clock.
/// A valid empty document represents a silent interval.
pub fn parse_ttml_segment(input: &str, end: f64) -> Option<Vec<Cue>> {
    if input.len() > MAX_BYTES || !end.is_finite() || end <= 0. {
        return None;
    }
    ttml::sample(input.trim_start_matches('\u{feff}'), end)
}

/// Parse a UTF-8 subtitle file: SRT, WebVTT, ASS, media-time TTML, or one of
/// the older formats such as MicroDVD, SAMI, SubViewer and Scenarist captions.
/// Excessive input and files with no usable cues fail as a whole.
pub fn parse(input: &str) -> Option<Vec<Cue>> {
    parse_at(input, None)
}

/// Parse with the frame rate of the video, which some old formats count in.
pub fn parse_at(input: &str, rate: Option<f64>) -> Option<Vec<Cue>> {
    parse_for_media(input, rate, 0.)
}

/// A known presentation end bounds otherwise indefinite TTML text (TTML2 §12.2.5).
pub fn parse_for_media(input: &str, rate: Option<f64>, end: f64) -> Option<Vec<Cue>> {
    parse_events(
        input,
        rate,
        end,
        |mut cue, style| {
            cue.appearance = style.map(Arc::new);
            cue
        },
        |cue| cue.start,
    )
}

/// Keep named styles attached when ordering sidecar events.
pub fn parse_styled(input: &str, rate: Option<f64>) -> Option<Vec<(Cue, Option<ass::Appearance>)>> {
    parse_styled_for_media(input, rate, 0.)
}

/// Keep named styles and use the presentation end for indefinite TTML text.
pub fn parse_styled_for_media(
    input: &str,
    rate: Option<f64>,
    end: f64,
) -> Option<Vec<(Cue, Option<ass::Appearance>)>> {
    parse_events(
        input,
        rate,
        end,
        |cue, style| (cue, style),
        |event| event.0.start,
    )
}

fn subrip_times(line: &str) -> Option<(f64, f64)> {
    let (left, right) = line.split_once("-->")?;
    let end = clock(right, true).or_else(|| clock(right.split_whitespace().next()?, true))?;
    Some((clock(left, true)?, end))
}

/// A blank line can be missing or be part of the text. A number belongs to
/// the next cue only just before its times and after some text of this one.
fn subrip_body(lines: &mut std::iter::Peekable<std::str::Lines<'_>>) -> String {
    let mut body = String::new();
    let mut has_text = false;
    while let Some(&line) = lines.peek() {
        if subrip_times(line).is_some() {
            break;
        }
        lines.next();
        let text = line.trim();
        if has_text
            && !text.is_empty()
            && text.bytes().all(|c| c.is_ascii_digit())
            && lines
                .peek()
                .is_some_and(|next| subrip_times(next).is_some())
        {
            break;
        }
        has_text |= !text.is_empty();
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(line);
    }
    body
}

fn parse_events<T>(
    input: &str,
    rate: Option<f64>,
    end: f64,
    wrap: impl Fn(Cue, Option<ass::Appearance>) -> T,
    start_time: impl Fn(&T) -> f64,
) -> Option<Vec<T>> {
    if input.len() > MAX_BYTES {
        return None;
    }
    let input = input.trim_start_matches('\u{feff}');
    let markup = input.trim_start().starts_with('<');
    if markup {
        let cues = if end.is_finite() && end > 0. {
            ttml::sample(input, end)
        } else {
            ttml::parse(input)
        };
        if let Some(cues) = cues {
            return (!cues.is_empty())
                .then(|| cues.into_iter().map(|cue| wrap(cue, None)).collect());
        }
    }
    let source = input.replace("\r\n", "\n").replace('\r', "\n");
    // Older formats have their own readers, tried when no cue is found below.
    let older = || {
        let mut cues = Vec::new();
        for (start, end, text) in legacy::close(legacy::parse(&source, rate)?) {
            let Some((text, styles)) = markup::parse(&text, false).filter(|_| end > start) else {
                continue;
            };
            if cues.len() >= MAX_CUES {
                return None;
            }
            let cue = Cue {
                start,
                end,
                text,
                styles,
                placement: None,
                appearance: None,
                picture: None,
            };
            cues.push(wrap(cue, None));
        }
        (!cues.is_empty()).then_some(cues)
    };
    if markup {
        return older();
    }
    let script = if source.contains("Dialogue:") {
        ass::Script::parse(&source)
    } else {
        ass::Script::default()
    };
    let vtt = source.split_whitespace().next() == Some("WEBVTT");
    let mut cues = Vec::new();
    let mut regions = regions::Regions::default();
    let mut lines = source.lines().peekable();
    let mut number = false;
    while let Some(line) = lines.next() {
        let numbered = number;
        if vtt {
            number = !line.is_empty() && line.bytes().all(|c| c.is_ascii_digit());
            let tag = line.split_whitespace().next();
            if matches!(tag, Some("NOTE" | "STYLE" | "REGION")) {
                // A bare NOTE introduces a line of comment text. A subsequent
                // timing line starts a new block even without a blank separator.
                if line.trim() == "NOTE" {
                    lines.next_if(|s| !s.trim().is_empty());
                }
                let block = std::iter::from_fn(|| {
                    lines.next_if(|s| !s.trim().is_empty() && !s.contains("-->"))
                });
                if line.trim() == "REGION" && cues.is_empty() {
                    regions.read(block);
                } else {
                    block.for_each(drop);
                }
                continue;
            }
        }
        let mut layout = None;
        let mut appearance = None;
        let (start, end, text) = if !vtt && let Some(value) = line.strip_prefix("Dialogue:") {
            let mut fields = value.splitn(10, ',');
            let start = fields.nth(1).and_then(timestamp);
            let end = fields.next().and_then(timestamp);
            let style = fields.next().unwrap_or("");
            let text = fields.nth(5).and_then(|t| {
                let mut program = ass::Program::default();
                let parsed = markup::read(t, true, Some(&mut program))?;
                (layout, appearance) = script.resolve(style, t, Some(program));
                Some(parsed)
            });
            (start, end, text)
        } else if vtt && let Some((start, end)) = line.split_once("-->") {
            let Some((start, "")) = vtt_time(start.trim_ascii_end(), numbered) else {
                continue;
            };
            let Some((end, settings)) = vtt_time(end, numbered) else {
                continue;
            };
            layout = placement(settings.split_ascii_whitespace(), &regions);
            let mut body = String::new();
            while let Some(line) = lines.next_if(|s| !s.is_empty() && !s.contains("-->")) {
                if !body.is_empty() {
                    body.push('\n');
                }
                body.push_str(line);
                if body.len() > MAX_CUE_BYTES {
                    break;
                }
            }
            if body.contains('\0') {
                body = body.replace('\0', "�");
            }
            layout = layout.or_else(|| script.resolve("", &body, None).0);
            (Some(start), Some(end), markup::parse(&body, false))
        } else if !vtt && let Some((start, end)) = subrip_times(line) {
            let body = subrip_body(&mut lines);
            layout = script.resolve("", &body, None).0;
            (Some(start), Some(end), markup::parse(&body, false))
        } else {
            continue;
        };
        if let (Some(start), Some(end), Some((text, styles))) = (start, end, text)
            && end > start
        {
            if cues.len() >= MAX_CUES {
                return None;
            }
            cues.push(wrap(
                Cue {
                    start,
                    end,
                    text,
                    placement: layout,
                    styles,
                    appearance: None,
                    picture: None,
                },
                appearance,
            ));
        }
    }
    sort_by_key(&mut cues, |cue| rank(start_time(cue)));
    if cues.is_empty() {
        return if vtt { None } else { older() };
    }
    Some(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subrip_follows_the_times_across_extra_or_missing_blank_lines() {
        let cues =
            parse("1\n00:00:01,000 --> 00:00:02,000\nOne\n2\n00:00:03,000 --> 00:00:04,000\nTwo")
                .unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!((&*cues[0].text, &*cues[1].text), ("One", "Two"));
        let cues = parse(
            "00:01 --> 00:02\n\nOne\n\nMore\n\n2\n00:03 --> 00:04\n9\n\n3\n00:05 --> 00:06\n8",
        )
        .unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(
            (&*cues[0].text, &*cues[1].text, &*cues[2].text),
            ("One\n\nMore", "9", "8")
        );
        let vtt =
            parse("WEBVTT\n\n00:01.000 --> 00:02.000 line:0 align:start\nOne\n\nMore").unwrap();
        assert_eq!(vtt[0].text, "One");
        assert!(vtt[0].placement.is_some());
    }

    #[test]
    fn subrip_times_allow_space_between_the_parts() {
        for times in [
            "00: 00: 01, 000 --> 00: 00: 02, 000",
            "00:00:01,0000 --> 00:00:02,0000",
        ] {
            let cues = parse(&format!("1\n{times}\nOne")).unwrap();
            assert_eq!(cues.len(), 1);
            assert_eq!((cues[0].start, cues[0].end), (1., 2.));
        }
        assert!(parse("One --> Two\nNo time").is_none());
    }

    #[test]
    fn signs_keep_their_place_in_files_and_in_films() {
        let cues = parse(include_str!("../../../testdata/Styled.ass")).unwrap();
        let top = cues[0].placement.unwrap();
        assert_eq!((top.x, top.y), (0.5, 40. / 360.));
        assert_eq!((top.anchor_x, top.anchor_y), (0.5, 0.));
        assert_eq!(cues[1].placement, None);
        let header = ass::Script::parse(include_str!("../../../testdata/Styled.ass"));
        let event = br"0,0,Default,,0,0,0,,{\an8\pos(320,40)}Yellow";
        let (cue, _) = sample("ass", event, &header, 0., 3.5).unwrap();
        assert_eq!(cue.placement, Some(top));
        let (cue, _) = sample("subrip", br"{\an8}Yellow", &header, 0., 3.5).unwrap();
        assert_eq!(cue.placement.unwrap().anchor_y, 0.);
        let style = "[V4+ Styles]\nFormat: Name, Alignment\nStyle: Sign,8\n[Events]";
        let script = format!("{style}\nDialogue: 0,0:00:00.00,0:00:01.00,Sign,,0,0,0,,Hello");
        let place = parse(&script).unwrap()[0].placement.unwrap();
        assert_eq!((place.x, place.y), (0.5, 0.05));
    }

    #[test]
    fn keypad_anchors_are_physical_and_leave_ordinary_dialogue_alone() {
        for key in 1..=9 {
            let text = format!(r"{{\an{key}}}Text");
            let body = format!("00:00:00.000 --> 00:00:01.000\n{text}");
            let ass = format!("Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{text}");
            for source in [format!("WEBVTT\n\n{body}"), body, ass] {
                let cues = parse(&source).unwrap();
                assert_eq!(cues[0].text, "Text");
                if key == 2 {
                    assert_eq!(cues[0].placement, None);
                } else {
                    let place = cues[0].placement.unwrap();
                    assert!(place.physical);
                    assert_eq!(place.anchor_x, f64::from((key - 1) % 3) / 2.);
                    assert_eq!(place.anchor_y, 1. - f64::from((key - 1) / 3) / 2.);
                }
            }
        }
    }

    #[test]
    fn quiet_ttml_segments_still_validate_documents_and_end_times() {
        let empty = "<tt><body/></tt>";
        assert_eq!(parse_ttml_segment(empty, 1.), Some(Vec::new()));
        assert_eq!(parse(empty), None);
        for end in [0., -1., f64::NAN, f64::INFINITY] {
            assert_eq!(parse_ttml_segment(empty, end), None);
        }
        for invalid in [
            "<tt><body>",
            "<!DOCTYPE tt><tt><body/></tt>",
            "<tt><body><p begin='1f'>bad</p></body></tt>",
        ] {
            assert_eq!(parse_ttml_segment(invalid, 1.), None);
        }
    }

    #[test]
    fn webvtt_blocks_end_at_the_next_timing_line() {
        for heading in [
            "NOTE a comment",
            "NOTE\ncomment",
            "STYLE\n::cue {color:red}",
            "STYLE",
        ] {
            let file = format!(
                "WEBVTT\n\n{heading}\n00:00.000 --> 00:01.000\nOne\n00:01.000 --> 00:02.000\nTwo"
            );
            let cues = parse(&file).unwrap();
            assert_eq!(
                cues.iter().map(|c| &*c.text).collect::<Vec<_>>(),
                ["One", "Two"]
            );
        }
    }

    #[test]
    fn malformed_webvtt_never_becomes_a_legacy_caption() {
        for bad in [
            "00:00:00:000 --> 00:00:01.000",
            "00:00:00,000 --> 00:00:01,000",
        ] {
            let file = format!("WEBVTT\n\n{bad}\nBad");
            assert!(parse(&file).is_none());
            let cues = parse(&format!("{file}\n\n00:02.000 --> 00:03.000\nOK")).unwrap();
            assert_eq!(cues.len(), 1);
            assert_eq!(cues[0].text, "OK");
        }
        assert_eq!(
            parse("00:00:00,000 --> 00:00:01,000\nOne").unwrap()[0].text,
            "One"
        );
    }

    #[test]
    fn webvtt_recovers_after_an_arrow_and_a_bad_time() {
        let cues = parse(
            "WEBVTT\n\n-->\n00:00.000 --> 00:01.000\nA\0B\n\
            00:01.000 --> 00:02.000\nC\n\n0:2.000 --> 00:03.000\nBad\n\n\
            00:03.00 --> 00:04.000\nBad\n\n\u{b}00:04.000 --> 00:05.000\nBad\n\n\
            00:05.000 --> 00:06.000\0\nD",
        )
        .unwrap();
        assert_eq!(
            cues.iter().map(|cue| &*cue.text).collect::<Vec<_>>(),
            ["A�B", "C", "D"]
        );
        assert_eq!((cues[2].start, cues[2].end), (5., 6.));
    }

    #[test]
    fn unicode_styling_and_intervals() {
        let cues=parse("\u{feff}WEBVTT\r\n\r\n00:01.250 --> 00:02.000 align:center\r\n<i>سلام</i>\r\nworld\r\n\r\n2\n00:00:00,100 --> 00:00:02,020\nearlier").unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(
            cues[1],
            Cue {
                start: 1.25,
                end: 2.,
                text: "سلام\nworld".into(),
                styles: vec![StyleRun {
                    start: 0,
                    end: 4,
                    flags: 2,
                    color: None,
                }],
                placement: None,
                appearance: None,
                picture: None,
            }
        );
        assert_eq!(
            parse(r"Dialogue: 0,0:00:01.00,0:00:03.22,Default,,0,0,0,,{\i1}a,b\Nc").unwrap()[0]
                .text,
            "a,b\nc"
        );
        assert_eq!(
            packet(r"1,0,Default,,0,0,0,,A\NB", true).as_deref(),
            Some("A\nB")
        );
    }
    #[test]
    fn horizontal_cues_respect_anchors_and_ignore_invalid_percentages() {
        let cues = parse("WEBVTT\n\n00:00.000 --> 00:01.000 line:20%,center position:80% align:end\nA\n\n00:01.000 --> 00:02.000 line:NaN% position:110%\nB").unwrap();
        assert_eq!(
            cues[0].placement,
            Some(Placement {
                x: 0.8,
                y: 0.2,
                anchor_x: 1.,
                anchor_y: 0.5,
                line: None,
                size: None,
                align: 1.,
                physical: false,
                logical_anchor: true,
                direction: Direction::Horizontal,
                region: None,
            })
        );
        assert_eq!(cues[1].placement, None);
    }

    #[test]
    fn numbered_lines_anchor_to_the_correct_edge() {
        let placed = |settings| {
            parse(&format!("WEBVTT\n\n00:00.000 --> 00:01.000 {settings}\nA")).unwrap()[0].placement
        };
        for (settings, line, x, y) in [
            ("line:0", 0, 0.5, 0.),
            ("line:-1", -1, 0.5, 1.),
            ("line:-3,end vertical:lr", -3, 1., 0.5),
            ("line:3 vertical:rl", 3, 1., 0.5),
            ("line:-2147483648 vertical:rl", i32::MIN, 0., 0.5),
        ] {
            let p = placed(settings).unwrap();
            assert_eq!((p.line, p.x, p.y), (Some(line), x, y));
            assert_eq!((p.anchor_x, p.anchor_y), (x, y));
        }
        for invalid in [
            "line:+1",
            "line:2x",
            "line:2.5",
            "line:1,bad",
            "line:2147483648",
        ] {
            assert!(placed(invalid).is_none());
        }
    }

    #[test]
    fn physical_and_logical_alignment_have_different_auto_positions() {
        for (align, x, physical) in [
            ("left", 0., true),
            ("right", 1., true),
            ("start", 0.5, false),
            ("end", 0.5, false),
        ] {
            let script = format!("WEBVTT\n\n00:00.000 --> 00:01.000 align:{align}\nسلام");
            let p = parse(&script).unwrap()[0].placement.unwrap();
            assert_eq!((p.x, p.physical), (x, physical));
        }
    }

    #[test]
    fn vertical_cue_axes_and_comment_blocks() {
        let cues = parse("WEBVTT\n\nNOTE\n00:00.000 --> 00:01.000\nignored\n\n00:00.000 --> 00:01.000 vertical:rl line:25% position:60% size:40%\n海").unwrap();
        assert_eq!(cues.len(), 1);
        let placement = cues[0].placement.unwrap();
        assert_eq!((placement.x, placement.y), (0.75, 0.6));
        assert_eq!((placement.anchor_x, placement.anchor_y), (1., 0.5));
        assert_eq!(placement.size, Some(0.4));
    }

    #[test]
    fn accessible_text_excludes_ass_drawing_commands() {
        assert_eq!(
            packet(r"0,1,Default,,0,0,0,,{\p1}m 0 0 l 1 1{\p0}A\hB", true).as_deref(),
            Some("A\u{a0}B")
        );
    }

    #[test]
    fn oversized_webvtt_text_does_not_hide_the_following_cue() {
        let large = "x".repeat(MAX_CUE_BYTES);
        let file = format!(
            "WEBVTT\n\n00:00.000 --> 00:01.000\n{large}\nx\n\n00:01.000 --> 00:02.000\nNext"
        );
        let cues = parse(&file).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!((&*cues[0].text, cues[0].start), ("Next", 1.));
    }

    #[test]
    fn mov_text_styles_count_characters_and_end_before_the_next_one() {
        let mut data = b"\0\x06\xf0\x9f\x99\x82ab\0\0\0\x16styl\0\x01\0\x01\0\x02\0\x01\x07\x18\xff\xff\xff\xff".to_vec();
        let read = |bytes: &[u8]| {
            sample("mov_text", bytes, &ass::Script::default(), 0., 1.)
                .unwrap()
                .0
        };
        for end in 8..data.len() {
            let cue = read(&data[..end]);
            assert_eq!(cue.text, "🙂ab");
            assert!(cue.styles.is_empty());
        }
        let cue = read(&data);
        assert_eq!(cue.styles.len(), 1);
        let run = cue.styles[0];
        assert_eq!((run.start, run.end, run.flags), (2, 3, 7));
        let mut wide = b"\0\x0a\xfe\xff\xd8\x3d\xde\x42\0a\0b".to_vec();
        wide.extend_from_slice(&data[8..]);
        assert_eq!(read(&wide), cue);
        let mut little = b"\0\x0a\xff\xfe\x3d\xd8\x42\xde\x61\0\x62\0".to_vec();
        little.extend_from_slice(&data[8..]);
        assert_eq!(read(&little), cue);
        for malformed in [b"\0\x03\xff\xfeA".as_slice(), b"\0\x04\xfe\xff\xd8\x3d"] {
            assert!(sample("mov_text", malformed, &ass::Script::default(), 0., 1.).is_none());
        }
        // The text survives a record count larger than the box.
        little[21] = 2;
        assert_eq!(read(&little).text, cue.text);
        assert!(read(&little).styles.is_empty());
        data[21] = 4;
        assert!(read(&data).styles.is_empty());
        data[21] = 2;
        data.extend_from_within(18..30);
        data[11] = 34;
        data[17] = 2;
        assert!(read(&data).styles.is_empty());
    }

    #[test]
    fn native_packets_and_sidecar_files_keep_the_same_script_style() {
        let header = "PlayResY: 400\n[V4+ Styles]\nFormat: Name, Outline, Shadow, Alignment\nStyle: Main,3,2,8\n[Events]";
        let script = ass::Script::parse(header);
        let (cue, style) = sample("ass", b"0,0,Main,,0,0,0,,One", &script, 1., 2.).unwrap();
        let file = format!("{header}\nDialogue: 0,0:00:01.00,0:00:02.00,Main,,0,0,0,,One");
        let text = parse(&file).unwrap();
        assert_eq!(cue.appearance.as_deref(), style.as_ref());
        assert_eq!(cue.appearance, text[0].appearance);
        let named = cue.appearance.unwrap();
        assert_eq!(named.outline.unwrap().0, 3. / 400.);
        assert_eq!(named.shadow.unwrap().0, 2. / 400.);
    }

    #[test]
    fn samples_of_every_text_track_are_read() {
        let text = |codec, data| {
            sample(codec, data, &ass::Script::default(), 0., 1.).map(|(cue, _)| cue.text)
        };
        assert_eq!(text("mov_text", b"\0\x02HiSTYLE").as_deref(), Some("Hi"));
        // A film fills the time between two subtitles with samples that say nothing.
        assert_eq!(text("mov_text", b"\0\0"), None);
        assert_eq!(text("mov_text", b"\0\x03Hi"), None);
        assert_eq!(text("mov_text", b"\0"), None);
        assert_eq!(text("subrip", b"<i>Hi</i>").as_deref(), Some("Hi"));
        assert_eq!(
            text("ass", b"0,0,Default,,0,0,0,,Hi").as_deref(),
            Some("Hi")
        );
        assert_eq!(text("ass", b"0,0,Default"), None);
        assert_eq!(text("subrip", &[0xff, 0xfe]), None);
        assert_eq!(text("subrip", &[b'a'; MAX_CUE_BYTES + 1]), None);
    }

    #[test]
    fn a_missing_fraction_means_a_whole_second() {
        let cues = parse("1\n00:00:01 --> 00:00:03\nx").unwrap();
        assert_eq!((cues[0].start, cues[0].end), (1., 3.));
    }

    #[test]
    fn limits_and_malformed() {
        assert!(parse("00:60.000 --> 00:61.001\nx").is_none());
        assert!(parse("00:02.000 --> 00:01.000\nx").is_none());
        assert!(parse(&"a".repeat(MAX_BYTES + 1)).is_none());
        assert!(packet(&"b".repeat(16385), false).is_none());
    }
}
