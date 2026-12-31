//! ASS and SSA presentation. Never execute commands or forward
//! arbitrary declarations, font paths or style names to a platform renderer.
mod animation;
use crate::decimal;
use crate::map::Map;
pub(super) use animation::Program;
pub use animation::{Drawing, Frame, Syllable};
use animation::{Effects, angle, scale};

fn name(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control))
        .then(|| value.to_owned())
}

/// Read a Windows Unicode family name from a bounded single-face sfnt.
/// The platform font loader remains responsible for validating glyph data.
pub fn font_family(bytes: &[u8]) -> Option<String> {
    fn short(data: &[u8], at: usize) -> Option<usize> {
        Some(usize::from(u16::from_be_bytes(
            data.get(at..)?.first_chunk().copied()?,
        )))
    }
    fn word(data: &[u8], at: usize) -> Option<usize> {
        usize::try_from(u32::from_be_bytes(data.get(at..)?.first_chunk().copied()?)).ok()
    }
    if bytes.len() > 2 * 1024 * 1024 || !matches!(bytes.first_chunk()?, b"OTTO" | b"\0\x01\0\0") {
        return None;
    }
    let count = short(bytes, 4)?;
    if count > 128 {
        return None;
    }
    let mut names = None;
    for table in bytes.get(12..12 + 16 * count)?.as_chunks::<16>().0 {
        let data = bytes.get(word(table, 8)?..)?.get(..word(table, 12)?)?;
        match &table[..4] {
            b"name" if names.is_none() => names = Some(data),
            b"name" => return None,
            b"OS/2" if short(data, 8)? & 0x202 != 0 => return None,
            _ => {}
        }
    }
    let names = names?;
    let count = short(names, 2)?;
    if count > 512 || short(names, 0)? > 1 {
        return None;
    }
    let strings = names.get(short(names, 4)?..)?;
    let mut family = None;
    for record in names.get(6..6 + count * 12)?.as_chunks::<12>().0 {
        if short(record, 0)? != 3
            || !matches!(short(record, 2)?, 1 | 10)
            || !matches!(short(record, 6)?, 1 | 16)
        {
            continue;
        }
        let length = short(record, 8)?;
        if length > 256 || !length.is_multiple_of(2) {
            continue;
        }
        let value = strings.get(short(record, 10)?..)?.get(..length)?;
        let units: Vec<_> = value
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect();
        if let Ok(text) = String::from_utf16(&units)
            && let Some(label) = name(&text)
        {
            if short(record, 6)? == 16 {
                return Some(label);
            }
            family.get_or_insert(label);
        }
    }
    family
}

// An animated transform contains ordinary-looking commands, including nested
// clip coordinates. Its target values are not the static style of the event.
pub(super) fn static_commands(input: &str) -> impl Iterator<Item = &str> {
    commands(input).filter(|s| !s.starts_with("t("))
}

fn commands(mut input: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (_, tail) = input.split_once('\\')?;
        let tag = tail.trim_start();
        let end = if tag.starts_with("t(") {
            let mut depth = 0;
            tag.bytes().position(|byte| {
                if byte == b'(' {
                    depth += 1;
                }
                if byte == b')' {
                    depth -= 1;
                    return depth == 0;
                }
                false
            })? + 1
        } else {
            tag.find('\\').unwrap_or(tag.len())
        };
        input = &tag[end..];
        Some(tag[..end].trim_end())
    })
}

fn opacity(input: &str) -> Option<u32> {
    let value = input
        .strip_prefix("&H")
        .or_else(|| input.strip_prefix("&h"))?;
    Some(u32::from(
        255 - u8::from_str_radix(value.trim_end_matches('&'), 16).ok()?,
    ))
}

pub(super) fn primary(command: &str) -> Option<u32> {
    color(
        command
            .strip_prefix("1c")
            .or_else(|| command.strip_prefix('c'))?,
    )
}

fn color(input: &str) -> Option<u32> {
    let s = input.trim().trim_end_matches('&');
    let value = if let Some(hex) = s.strip_prefix("&H").or_else(|| s.strip_prefix("&h")) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        s.parse::<u32>()
            .ok()
            .or_else(|| s.parse::<i32>().ok().map(|n| n as u32))?
    };
    let [a, b, g, r] = value.to_be_bytes();
    Some(u32::from_be_bytes([r, g, b, 255 - a]))
}

fn number(value: &str) -> Option<f64> {
    decimal::number(value.trim()).filter(|v| v.is_finite() && (1.0..=16384.).contains(v))
}

fn depth(input: &str) -> Option<f64> {
    decimal::number(input.trim()).filter(|v| (0.0..=100.).contains(v))
}

#[derive(Clone, Debug)]
struct Style {
    family: Option<String>,
    align: u8,
    flags: u8,
    paint: Paint,
}

// Style overrides and transform targets use the same units and color order.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Paint {
    size: f64,
    scale: [f64; 2],
    rotation: f64,
    colors: [u32; 4],
    strokes: [Option<f64>; 2],
}

/// Static properties of a single event. Dimensions are fractions of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    /// Requested family. Use only as a key into the file's approved font map.
    pub family: Option<String>,
    /// Fraction of script height.
    pub size: f64,
    /// Primary color, alpha last.
    pub rgba: u32,
    /// Numeric keypad alignment.
    pub align: u8,
    /// Optional explicit position, normalized.
    pub position: Option<[f64; 2]>,
    /// Bold, italic, underline and strike-through.
    pub flags: u8,
    /// Outline radius as a fraction of picture height, and its RGBA color.
    pub outline: Option<(f64, u32)>,
    /// Shadow offset as a fraction of picture height, and its RGBA color.
    pub shadow: Option<(f64, u32)>,
    effects: Option<Effects>,
}

/// Styles and script geometry shared by events in one track.
#[derive(Default, Debug)]
pub struct Script {
    styles: Map<String, Style>,
    width: Option<f64>,
    height: Option<f64>,
}

impl Script {
    /// Read at most 128 named styles and accept custom column order.
    pub fn parse(header: &str) -> Self {
        let mut result = Self::default();
        let mut fields = Vec::new();
        let mut section = None;
        for line in header.lines() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.starts_with('[') {
                section = match line {
                    "[V4 Styles]" => Some(false),
                    "[V4+ Styles]" => Some(true),
                    "[Events]" => break,
                    _ => None,
                };
                fields.clear();
                continue;
            }
            if line.len() > 4096 {
                continue;
            }
            if let Some(value) = line.strip_prefix("PlayResX:") {
                result.width = number(value);
            }
            if let Some(value) = line.strip_prefix("PlayResY:") {
                result.height = number(value);
            }
            let Some(plus) = section else {
                continue;
            };
            if let Some(format) = line.strip_prefix("Format:") {
                fields = format.split(',').take(32).map(str::trim).collect();
            }
            let Some(row) = line.strip_prefix("Style:") else {
                continue;
            };
            if result.styles.len() >= 128 {
                continue;
            }
            let values: Vec<_> = row.split(',').take(32).map(str::trim).collect();
            let field = |key: &str| {
                fields
                    .iter()
                    .position(|v| v.eq_ignore_ascii_case(key))
                    .and_then(|i| values.get(i).copied())
                    .unwrap_or("")
            };
            let Some(id) = name(field("Name")) else {
                continue;
            };
            let mut align = field("Alignment").parse::<u8>().unwrap_or(2);
            if !plus {
                align = match align {
                    5..=7 => align + 2,
                    9..=11 => align - 5,
                    1..=3 => align,
                    _ => 2,
                };
            }
            let flags = ["Bold", "Italic", "Underline", "StrikeOut"]
                .iter()
                .enumerate()
                .fold(0, |mask, (i, key)| {
                    mask | (u8::from(matches!(field(key), "1" | "-1")) << i)
                });
            result.styles.insert(
                id,
                Style {
                    family: name(field("Fontname")),
                    align: align.clamp(1, 9),
                    paint: Paint {
                        size: number(field("Fontsize")).unwrap_or(20.),
                        colors: [
                            color(field("PrimaryColour")).unwrap_or(u32::MAX),
                            color(field("SecondaryColour")).unwrap_or(0xff0000ff),
                            color(field("OutlineColour")).unwrap_or(255),
                            color(field("BackColour")).unwrap_or(255),
                        ],
                        scale: [field("ScaleX"), field("ScaleY")].map(|s| scale(s).unwrap_or(1.)),
                        rotation: angle(field("Angle")).unwrap_or(0.),
                        strokes: [depth(field("Outline")), depth(field("Shadow"))],
                    },
                    flags,
                },
            );
        }
        result
    }

    /// Apply supported leading overrides to a copy of the named style.
    pub fn event(&self, id: &str, text: &str) -> Option<Appearance> {
        let mut program = Program::default();
        super::markup::read(text, true, Some(&mut program))?;
        self.resolve(id, text, Some(program)).1
    }

    /// Keep the position even when a viewer chooses their own font and colors.
    pub(super) fn resolve(
        &self,
        id: &str,
        text: &str,
        mut program: Option<Program>,
    ) -> (Option<super::Placement>, Option<Appearance>) {
        let known = self.styles.get(id.trim());
        if known.is_none() && program.is_none() && !text.trim_start().starts_with('{') {
            return (None, None);
        }
        let mut style = known.cloned().unwrap_or(Style {
            align: 2,
            family: None,
            flags: 0,
            paint: Paint {
                size: 20.,
                colors: [u32::MAX, 0xff0000ff, 255, 255],
                scale: [1.; 2],
                ..Paint::default()
            },
        });
        let height = self.height.unwrap_or(288.);
        let width = self.width.unwrap_or(height * 4. / 3.);
        let mut position = None;
        let mut rest = text.trim_start();
        while let Some((block, next)) = rest.strip_prefix('{').and_then(|s| s.split_once('}')) {
            rest = next;
            for command in commands(block) {
                if let Some(effects) = &mut program {
                    if command.starts_with("t(") {
                        effects.command(command);
                        continue;
                    }
                    if command.starts_with('r') {
                        effects.reset();
                    }
                }
                if let Some(name) = command.strip_prefix('r') {
                    if let Some(reset) = self.styles.get(name.trim()).or(known) {
                        style = reset.clone();
                    }
                    continue;
                }
                if let Some(v) = command
                    .strip_prefix("an")
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|v| (1..=9).contains(v))
                {
                    style.align = v;
                }
                for (i, key) in ['b', 'i', 'u', 's'].iter().enumerate() {
                    match command.strip_prefix(*key) {
                        Some("0") => style.flags &= !(1 << i),
                        Some("1" | "-1") => style.flags |= 1 << i,
                        _ => {}
                    }
                }
                if style.paint.override_tag(command) {
                    continue;
                }
                if let Some(v) = command.strip_prefix("fn").and_then(name) {
                    style.family = Some(v);
                }
                if let Some((x, y)) = command
                    .strip_prefix("pos(")
                    .and_then(|s| s.strip_suffix(')'))
                    .and_then(|s| s.split_once(','))
                    && let (Some(x), Some(y)) =
                        (decimal::number(x.trim()), decimal::number(y.trim()))
                    && (0.0..=width).contains(&x)
                    && (0.0..=height).contains(&y)
                {
                    position = Some([x / width, y / height]);
                }
            }
        }
        let placement = keypad(style.align, position);
        let effects = program
            .and_then(|effects| effects.finish(style.paint, width, height, position.is_some()));
        let paint = style.paint;
        let appearance = (known.is_some() || effects.is_some()).then_some(Appearance {
            effects,
            family: style.family,
            size: (paint.size / height).clamp(0.005, 0.5),
            rgba: paint.colors[0],
            align: style.align,
            position,
            flags: style.flags,
            outline: paint.strokes[0].map(|n| ((n / height).min(0.1), paint.colors[2])),
            shadow: paint.strokes[1].map(|n| ((n / height).min(0.1), paint.colors[3])),
        });
        (placement, appearance)
    }
}

/// ASS numbers the anchors like a numeric keypad, independent of the text direction.
fn keypad(key: u8, position: Option<[f64; 2]>) -> Option<super::Placement> {
    if key == 2 && position.is_none() {
        return None;
    }
    let anchor_x = f64::from((key - 1) % 3) / 2.;
    let anchor_y = 1. - f64::from((key - 1) / 3) / 2.;
    let [x, y] = position.unwrap_or([anchor_x, anchor_y].map(|a| 0.05 + a * 0.9));
    Some(super::Placement {
        x,
        y,
        anchor_x,
        anchor_y,
        align: anchor_x,
        physical: true,
        logical_anchor: false,
        size: None,
        line: None,
        region: None,
        direction: super::Direction::Horizontal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_named_styles_and_bounded_prefix_commands() {
        let text = "PlayResX: 640\nPlayResY: 360\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, Bold, Alignment\nStyle: Default,Helvetica,24,-1,2\n[Events]";
        let s = Script::parse(text);
        let a = s
            .event("Default", r"{\an8\c&H00FFFF&\pos(320,40)}Yellow")
            .unwrap();
        assert_eq!(a.rgba, 0xffff00ff);
        assert_eq!(a.align, 8);
        assert_eq!(a.position, Some([0.5, 40. / 360.]));
        assert_eq!(a.flags, 1);
        assert_eq!(s.event("Default", r"{\b0\i1}caption").unwrap().flags, 2);
        assert_eq!(a.family.as_deref(), Some("Helvetica"));
        assert_eq!(
            s.event("Default", r"{\pos(NaN,1)}ok").unwrap().position,
            None
        );
        assert!(s.event("Unknown", "a").is_none());
    }
    #[test]
    fn static_overrides_preserve_alpha_and_ignore_animation_targets() {
        let s = Script::parse(
            "PlayResY: 400\n[V4+ Styles]\nFormat: Name, Outline, Shadow, BackColour\nStyle: Main,3,2,&H40000000\nStyle: Sign,1,4,&H80FF0000",
        );
        let text = r"{\bord2\t(0,100,\bord10\3c&HFFFFFF&)\4c&HFF0000&\3a&H40&}Sign";
        let a = s.event("Main", text).unwrap();
        assert_eq!(a.outline, Some((0.005, 0x000000bf)));
        assert_eq!(a.shadow, Some((0.005, 0x0000ffbf)));
        let a = s
            .event("Main", r"{\alpha&H80&\1a&H00&\4a&HFF&}One")
            .unwrap();
        assert_eq!(a.rgba, 0xffffffff);
        assert_eq!(a.outline.unwrap().1, 0x7f);
        assert_eq!(a.shadow.unwrap().1, 0);
        let a = s.event("Main", r"{\bord9\rSign}Two").unwrap();
        assert_eq!(a.outline.unwrap().0, 1. / 400.);
        assert_eq!(a.shadow, Some((0.01, 0x0000ff7f)));
        assert_eq!(s.event("Main", r"{\bord9\r}A"), s.event("Main", "A"));
    }

    #[test]
    fn classic_format_reorders_columns_and_maps_top_alignment() {
        let s = Script::parse(
            "[V4 Styles]\nFormat: Alignment, Name, PrimaryColour, Fontname\nStyle: 6,Main,255,Face",
        );
        let a = s.event("Main", "Text").unwrap();
        assert_eq!((a.rgba, a.align), (0xff0000ff, 8));
    }
    #[test]
    fn malformed_directories_do_not_resolve_a_family() {
        for n in 0..64 {
            let mut bytes = [0xff; 64];
            bytes[..6].copy_from_slice(b"OTTO\0\x01");
            assert!(font_family(&bytes[..n]).is_none());
        }
    }
}

#[cfg(test)]
mod animated_tests;
