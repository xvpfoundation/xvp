//! Subtitle files from before SubRip and WebVTT took over. Each reader turns
//! its syntax into timed lines with the few tags that the shared markup reader
//! understands. Nothing else in a file reaches the renderer.
use super::{MAX_BYTES, MAX_CUE_BYTES, MAX_CUES, cea608, timestamp};
use crate::order::{rank, sort_by_key};
use crate::tags::{Token, Tokens, attribute, decode};

/// Used for frame numbers when neither the file nor the player knows better.
const FILM: f64 = 24_000. / 1_001.;
/// How long a line stays when the format has no way to clear it.
const HOLD: f64 = 8.;
/// Lines examined before giving up on an unknown file.
const PREVIEW: usize = 64;

/// A line of text on the media clock. An empty one clears the screen.
pub(super) struct Event {
    pub(super) start: f64,
    pub(super) end: Option<f64>,
    pub(super) text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    MicroDvd,
    Mpl2,
    PowerDivx,
    DvdSubtitle,
    /// SubViewer 2 and YouTube share one layout.
    SubViewer,
    /// SubViewer 1 and DKS mark both ends with a clock in brackets.
    Bracketed,
    VPlayer,
    JacoSub,
    MpSub,
    AqTitle,
    Phoenix,
    Scenarist,
}

/// Take whole numbers from the front of a line, in the order of a pattern.
/// `#` stands for a number and any other character for itself.
fn scan<'a>(line: &'a str, pattern: &str) -> Option<(Vec<u32>, &'a str)> {
    let mut numbers = Vec::new();
    let mut rest = line;
    for expected in pattern.chars() {
        if expected == '#' {
            rest = rest.trim_start_matches(' ');
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            numbers.push(rest[..end].parse().ok()?);
            rest = &rest[end..];
        } else {
            rest = rest.strip_prefix(expected)?;
        }
    }
    Some((numbers, rest))
}

fn clock(hours: u32, minutes: u32, seconds: u32) -> Option<f64> {
    (hours < 1_000 && minutes < 60 && seconds < 60)
        .then(|| f64::from(hours * 3_600 + minutes * 60 + seconds))
}

fn detect(line: &str) -> Option<Format> {
    let starts = |pattern| scan(line, pattern).is_some();
    let range = || {
        line.split_once(',')
            .is_some_and(|(a, b)| timestamp(a).is_some() && timestamp(b).is_some())
    };
    Some(if line.starts_with("Scenarist_SCC") {
        Format::Scenarist
    } else if line.eq_ignore_ascii_case("[INFORMATION]") || range() {
        Format::SubViewer
    } else if starts("{#:#:#}") {
        Format::PowerDivx
    } else if starts("{#}{") {
        Format::MicroDvd
    } else if starts("{T #:#:#:#") {
        Format::DvdSubtitle
    } else if starts("[#:#:#]") {
        Format::Bracketed
    } else if starts("[#][") {
        Format::Mpl2
    } else if starts("#:#:#.# #:#:#.#") || starts("@# @#") {
        Format::JacoSub
    } else if starts("#:#:#:") || starts("#:#:# ") || starts("#:#:#=") {
        Format::VPlayer
    } else if starts("-->> #") {
        Format::AqTitle
    } else if starts("#,#,\"") {
        Format::Phoenix
    } else if line.starts_with("FORMAT=") {
        Format::MpSub
    } else {
        return None;
    })
}

/// Read a file whose format has no other reader. `rate` is the frame rate of
/// the video, for formats that count frames.
pub(super) fn parse(source: &str, rate: Option<f64>) -> Option<Vec<Event>> {
    let start = source.trim_start();
    if start.starts_with('<') {
        return markup(start);
    }
    let format = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(PREVIEW)
        .find_map(detect)?;
    let frame = 1. / rate.filter(|r| r.is_finite() && *r > 1.).unwrap_or(FILM);
    let mut events = match format {
        Format::MicroDvd => microdvd(source, frame),
        Format::Mpl2 => mpl2(source),
        Format::PowerDivx => powerdivx(source),
        Format::DvdSubtitle => dvd_subtitle(source),
        Format::SubViewer => subviewer(source),
        Format::Bracketed => bracketed(source),
        Format::VPlayer => vplayer(source),
        Format::JacoSub => jacosub(source),
        Format::MpSub => mpsub(source),
        Format::AqTitle => aqtitle(source, frame),
        Format::Phoenix => phoenix(source),
        Format::Scenarist => scenarist(source),
    };
    events.truncate(MAX_CUES + 1);
    Some(events)
}

/// Give every open line an end. It lasts until the next event, or for a while
/// if this file never clears the screen.
pub(super) fn close(mut events: Vec<Event>) -> impl Iterator<Item = (f64, f64, String)> {
    sort_by_key(&mut events, |event| rank(event.start));
    let clears = events.iter().any(|event| event.text.is_empty());
    let mut next = f64::INFINITY;
    // Two events at one instant share the end that follows both.
    let mut later = f64::INFINITY;
    for event in events.iter_mut().rev() {
        if event.start < next {
            later = next;
            next = event.start;
        }
        let limit = if clears && later.is_finite() {
            later
        } else {
            later.min(event.start + HOLD)
        };
        event.end.get_or_insert(limit);
    }
    events
        .into_iter()
        .filter(|event| !event.text.is_empty())
        .filter_map(|event| Some((event.start, event.end?, event.text)))
}

/// Bars separate lines, and a leading symbol styles one of them.
fn styled_lines(text: &str, tag: impl Fn(char) -> Option<char>) -> String {
    let mut out = String::new();
    for (index, line) in text.split('|').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let mut rest = line.trim();
        let mut open = Vec::new();
        while let Some(style) = rest.chars().next().and_then(&tag) {
            out += &format!("<{style}>");
            open.push(style);
            rest = &rest[1..];
        }
        out += rest;
        for style in open.iter().rev() {
            out += &format!("</{style}>");
        }
    }
    out
}

fn slash(symbol: char) -> Option<char> {
    (symbol == '/').then_some('i')
}

fn plain(text: &str) -> String {
    styled_lines(text, |_| None)
}

/// `{start}{stop}text|text` in frames. A first line that shows only a number
/// states the frame rate.
fn microdvd(source: &str, mut frame: f64) -> Vec<Event> {
    let mut events = Vec::new();
    for line in source.lines() {
        let Some((start, rest)) = scan(line.trim(), "{#}{") else {
            continue;
        };
        let Some((end, text)) = rest.split_once('}') else {
            continue;
        };
        if events.is_empty()
            && start[0] <= 1
            && let Ok(rate) = text.trim().replace(',', ".").parse::<f64>()
        {
            if (5. ..=240.).contains(&rate) {
                frame = 1. / rate;
            }
            continue;
        }
        events.push(Event {
            start: f64::from(start[0]) * frame,
            end: end.trim().parse::<u32>().ok().map(|n| f64::from(n) * frame),
            text: microdvd_text(text),
        });
    }
    events
}

/// Codes in braces style one line, or all that follow if they are capital.
fn microdvd_text(text: &str) -> String {
    const STYLES: [char; 4] = ['b', 'i', 'u', 's'];
    let merge =
        |set: [bool; 4], codes: &str| std::array::from_fn(|n| set[n] || codes.contains(STYLES[n]));
    let mut whole = [false; 4];
    let mut out = String::new();
    for (index, line) in text.split('|').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let mut own = [false; 4];
        let mut rest = line.trim();
        while let Some((code, tail)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
            if let Some(styles) = code.strip_prefix("y:") {
                own = merge(own, styles);
            } else if let Some(styles) = code.strip_prefix("Y:") {
                whole = merge(whole, styles);
            }
            rest = tail;
        }
        if let Some(tail) = rest.strip_prefix('/') {
            own = merge(own, "i");
            rest = tail;
        }
        let used = || (0..4).filter(|n| whole[*n] || own[*n]).map(|n| STYLES[n]);
        used().for_each(|s| out.extend(['<', s, '>']));
        out += rest;
        used().rev().for_each(|s| out.extend(['<', '/', s, '>']));
    }
    out
}

/// `[start][stop]text|text` in tenths of a second.
fn mpl2(source: &str) -> Vec<Event> {
    let style = |symbol| match symbol {
        '/' => Some('i'),
        '\\' => Some('b'),
        '_' => Some('u'),
        _ => None,
    };
    source
        .lines()
        .filter_map(|line| {
            let (start, rest) = scan(line.trim(), "[#][")?;
            let (end, text) = rest.split_once(']')?;
            Some(Event {
                start: f64::from(start[0]) / 10.,
                end: end.trim().parse::<u32>().ok().map(|n| f64::from(n) / 10.),
                text: styled_lines(text, style),
            })
        })
        .collect()
}

/// `{h:m:s}{h:m:s}text|text`.
fn powerdivx(source: &str) -> Vec<Event> {
    source
        .lines()
        .filter_map(|line| {
            let (n, text) = scan(line.trim(), "{#:#:#}{#:#:#}")?;
            Some(Event {
                start: clock(n[0], n[1], n[2])?,
                end: clock(n[3], n[4], n[5]),
                text: plain(text),
            })
        })
        .collect()
}

/// A block opens with `{T h:m:s:c` and closes with a brace on its own line.
fn dvd_subtitle(source: &str) -> Vec<Event> {
    let mut lines = source.lines().map(str::trim);
    let mut events = Vec::new();
    while let Some(line) = lines.next() {
        let Some((n, _)) = scan(line, "{T #:#:#:#") else {
            continue;
        };
        let text: Vec<_> = lines.by_ref().take_while(|line| *line != "}").collect();
        if let Some(start) = clock(n[0], n[1], n[2]) {
            events.push(Event {
                start: start + f64::from(n[3].min(99)) / 100.,
                end: None,
                text: text.join("\n").trim().to_owned(),
            });
        }
    }
    events
}

/// Two clocks and a comma, then lines up to a blank one.
fn subviewer(source: &str) -> Vec<Event> {
    let mut lines = source.lines().map(str::trim);
    let mut events = Vec::new();
    while let Some(line) = lines.next() {
        let Some((start, end)) = line
            .split_once(',')
            .and_then(|(a, b)| Some((timestamp(a)?, timestamp(b)?)))
        else {
            continue;
        };
        let text: Vec<_> = lines.by_ref().take_while(|line| !line.is_empty()).collect();
        events.push(Event {
            start,
            end: Some(end),
            text: text.join("\n").replace("[br]", "\n").replace("[BR]", "\n"),
        });
    }
    events
}

/// `[h:m:s]` with its text beside or below it. The next clock ends it.
fn bracketed(source: &str) -> Vec<Event> {
    let mut lines = source.lines().map(str::trim).peekable();
    let mut events = Vec::new();
    while let Some(line) = lines.next() {
        let Some((n, beside)) = scan(line, "[#:#:#]") else {
            continue;
        };
        let text = if beside.is_empty() {
            lines
                .next_if(|line| scan(line, "[#:#:#]").is_none())
                .unwrap_or_default()
        } else {
            beside
        };
        if let Some(start) = clock(n[0], n[1], n[2]) {
            events.push(Event {
                start,
                end: None,
                text: plain(&text.replace("[br]", "|")),
            });
        }
    }
    events
}

/// `h:m:s:text|text`. The separator before the text varies.
fn vplayer(source: &str) -> Vec<Event> {
    source
        .lines()
        .filter_map(|line| {
            let (n, rest) = scan(line.trim(), "#:#:#")?;
            let text = rest.strip_prefix([':', ' ', '=']).unwrap_or(rest);
            Some(Event {
                start: clock(n[0], n[1], n[2])?,
                end: None,
                text: styled_lines(text, slash),
            })
        })
        .collect()
}

/// Two times, optional layout directives and one line of text. A trailing
/// backslash joins the next line.
fn jacosub(source: &str) -> Vec<Event> {
    let mut resolution = 30.;
    let mut events = Vec::new();
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim().to_owned();
        while line.ends_with('\\') && line.len() < MAX_CUE_BYTES {
            line.pop();
            let Some(next) = lines.next() else { break };
            line += next.trim();
        }
        if let Some(directive) = line.strip_prefix('#') {
            let value = directive.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if directive.starts_with(['T', 't'])
                && let Some((ticks, _)) = scan(value, "#")
                && (1..=1_000).contains(&ticks[0])
            {
                resolution = f64::from(ticks[0]);
            }
            continue;
        }
        let (start, end, rest) = if let Some((n, rest)) = scan(&line, "#:#:#.# #:#:#.#") {
            let at = |i: usize| {
                Some(clock(n[i], n[i + 1], n[i + 2])? + f64::from(n[i + 3]) / resolution)
            };
            (at(0), at(4), rest)
        } else if let Some((n, rest)) = scan(&line, "@# @#") {
            let at = |i: usize| Some(f64::from(n[i]) / resolution);
            (at(0), at(1), rest)
        } else {
            continue;
        };
        if let Some(start) = start {
            events.push(Event {
                start,
                end,
                text: jacosub_text(rest.trim()),
            });
        }
    }
    events
}

fn jacosub_text(text: &str) -> String {
    // A first word of capital letters and digits places the line. Skip it if
    // more text follows, so that a line of one shouted word survives.
    let mut rest = text;
    if let Some((word, tail)) = text.split_once(char::is_whitespace)
        && word.starts_with(['J', 'V', 'H', 'D', 'C', 'F', 'R', 'W'])
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"[]:.-+".contains(&b))
        && (word.len() <= 3 || word.bytes().any(|b| b.is_ascii_digit()))
    {
        rest = tail.trim_start();
    }
    let mut out = String::new();
    let mut comment = 0_u32;
    let mut open = Vec::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => comment += 1,
            '}' if comment > 0 => comment -= 1,
            _ if comment > 0 => {}
            '~' => out.push('\u{a0}'),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(style @ ('B' | 'I' | 'U')) => {
                    let style = style.to_ascii_lowercase();
                    open.push(style);
                    out += &format!("<{style}>");
                }
                Some(style @ ('b' | 'i' | 'u')) => {
                    open.retain(|s| *s != style);
                    out += &format!("</{style}>");
                }
                Some('N') => open.drain(..).for_each(|s| out += &format!("</{s}>")),
                Some(symbol @ ('\\' | '{' | '}' | '~')) => out.push(symbol),
                _ => {}
            },
            _ => out.push(c),
        }
    }
    out
}

/// Each block gives a wait since the last line and a duration, in seconds or
/// in frames of the rate named at the top.
fn mpsub(source: &str) -> Vec<Event> {
    let mut unit = 1.;
    let mut clock = 0.;
    let mut lines = source.lines().map(str::trim);
    let mut events = Vec::new();
    while let Some(line) = lines.next() {
        if let Some(format) = line.strip_prefix("FORMAT=") {
            unit = format
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|rate| (5. ..=240.).contains(rate))
                .map_or(1., |rate| 1. / rate);
            continue;
        }
        let mut fields = line.split_whitespace().map(str::parse::<f64>);
        let (Some(Ok(wait)), Some(Ok(duration)), None) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !wait.is_finite() || !duration.is_finite() || duration < 0. {
            continue;
        }
        let start = clock + wait * unit;
        clock = start + duration * unit;
        let text: Vec<_> = lines.by_ref().take_while(|line| !line.is_empty()).collect();
        events.push(Event {
            start,
            end: Some(clock),
            text: text.join("\n"),
        });
    }
    events.retain(|event| event.start >= 0.);
    events
}

/// `-->> frame`, then the text shown from there. A frame alone clears it.
fn aqtitle(source: &str, frame: f64) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    for line in source.lines().map(str::trim) {
        if let Some((n, _)) = scan(line, "-->> #") {
            events.push(Event {
                start: f64::from(n[0]) * frame,
                end: None,
                text: String::new(),
            });
        } else if let Some(event) = events.last_mut().filter(|_| !line.is_empty()) {
            if !event.text.is_empty() {
                event.text.push('\n');
            }
            event.text += line;
        }
    }
    events
}

/// `start,stop,"text|text"` in tenths of a second.
fn phoenix(source: &str) -> Vec<Event> {
    source
        .lines()
        .filter_map(|line| {
            let (n, text) = scan(line.trim(), "#,#,\"")?;
            Some(Event {
                start: f64::from(n[0]) / 10.,
                end: Some(f64::from(n[1]) / 10.),
                text: plain(text.strip_suffix('"').unwrap_or(text)),
            })
        })
        .collect()
}

/// Closed caption bytes with a timecode per run, one pair for each frame.
fn scenarist(source: &str) -> Vec<Event> {
    let mut decoder = cea608::Decoder::default();
    let mut shown = String::new();
    let mut events = Vec::new();
    // Every pair of characters can repeat a full screen of text.
    let mut size = 0;
    for line in source.lines().map(str::trim) {
        if size > MAX_BYTES || events.len() > MAX_CUES {
            break;
        }
        let Some((n, rest)) = scan(line, "#:#:#") else {
            continue;
        };
        let drop_frame = rest.starts_with([';', '.']);
        let Some((frames, bytes)) = rest.get(1..).and_then(|rest| scan(rest, "#")) else {
            continue;
        };
        if clock(n[0], n[1], n[2]).is_none() {
            continue;
        }
        // Drop-frame timecode skips two numbers a minute, but not every tenth.
        let minutes = n[0] * 60 + n[1];
        let skipped = if drop_frame {
            2 * (minutes - minutes / 10)
        } else {
            0
        };
        let mut frame = (minutes * 60 + n[2]) * 30 + frames[0].min(29) - skipped;
        for pair in bytes.split_whitespace() {
            let Some((first, second)) = pair.split_at_checked(2).and_then(|(a, b)| {
                Some((
                    u8::from_str_radix(a, 16).ok()?,
                    u8::from_str_radix(b, 16).ok()?,
                ))
            }) else {
                continue;
            };
            frame += 1;
            if decoder.push(0, first, second) != 1 {
                continue;
            }
            let text = decoder.text(1);
            if text != shown {
                size += text.len();
                shown.clone_from(&text);
                events.push(Event {
                    start: f64::from(frame) * 1_001. / 30_000.,
                    end: None,
                    text: escape(text.trim()),
                });
            }
        }
    }
    events
}

/// Keep text that looks like a tag as text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

fn markup(source: &str) -> Option<Vec<Event>> {
    let mut tokens = Tokens::new(source);
    let Some(Token::Open(root, _)) = tokens.next() else {
        return None;
    };
    if root.eq_ignore_ascii_case("sami") {
        Some(sami(tokens))
    } else if root.eq_ignore_ascii_case("window") {
        Some(realtext(tokens))
    } else {
        None
    }
}

/// Append text and the tags the shared reader understands.
fn append(out: &mut String, token: &Token<'_>) {
    if out.len() > MAX_CUE_BYTES {
        return;
    }
    match token {
        Token::Text(text, encoded) => {
            let text = if *encoded {
                decode(text).replace("&nbsp;", "\u{a0}")
            } else {
                (*text).to_owned()
            };
            // Line breaks come from tags. Those in the file are layout.
            let gap = text.starts_with(|c: char| c.is_ascii_whitespace());
            if gap && !out.is_empty() && !out.ends_with(['\n', ' ']) {
                out.push(' ');
            }
            let words: Vec<_> = text.split_ascii_whitespace().collect();
            *out += &escape(&words.join(" "));
            if text.ends_with(|c: char| c.is_ascii_whitespace()) && !words.is_empty() {
                out.push(' ');
            }
        }
        Token::Open(name, _) if name.eq_ignore_ascii_case("br") => {
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\n');
        }
        Token::Open(name, _) | Token::Close(name) if name.len() == 1 => {
            let slash = if matches!(token, Token::Close(_)) {
                "/"
            } else {
                ""
            };
            if let Some(style) = ["b", "i", "u", "s"]
                .iter()
                .find(|style| name.eq_ignore_ascii_case(style))
            {
                *out += &format!("<{slash}{style}>");
            }
        }
        _ => {}
    }
}

fn settle(text: &str) -> String {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{a0}');
    text.to_owned()
}

/// `<SYNC Start=ms>` replaces the screen. A file may carry several languages
/// under different classes. The first one with text is kept.
fn sami(tokens: Tokens<'_>) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    let mut language: Option<String> = None;
    let mut class = String::new();
    let mut open = false;
    for token in tokens {
        match &token {
            Token::Open(name, fields) if name.eq_ignore_ascii_case("sync") => {
                let start = attribute(fields, "start")
                    .and_then(|value| value.trim_end_matches("ms").parse::<f64>().ok())
                    .filter(|ms| ms.is_finite() && *ms >= 0.);
                open = start.is_some();
                class.clear();
                if let Some(start) = start {
                    events.push(Event {
                        start: start / 1_000.,
                        end: None,
                        text: String::new(),
                    });
                }
            }
            Token::Open(name, fields) if name.eq_ignore_ascii_case("p") => {
                class = attribute(fields, "class")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
            }
            token => {
                let Some(event) = events.last_mut().filter(|_| open) else {
                    continue;
                };
                if let Token::Text(text, _) = token
                    && !text.trim().is_empty()
                    && !text.trim().eq_ignore_ascii_case("&nbsp;")
                {
                    language.get_or_insert_with(|| class.clone());
                }
                if language.as_ref().is_none_or(|language| *language == class) {
                    append(&mut event.text, token);
                }
            }
        }
    }
    for event in &mut events {
        event.text = settle(&event.text);
    }
    events
}

/// `<time begin="…"/>` starts a line and `<clear/>` removes what came before.
fn realtext(tokens: Tokens<'_>) -> Vec<Event> {
    // Hours and minutes are optional, and so is the fraction.
    fn time(value: &str) -> Option<f64> {
        let mut total = 0.;
        for field in value.split(':') {
            total = total * 60. + field.trim().parse::<f64>().ok()?;
        }
        (total.is_finite() && total >= 0.).then_some(total)
    }
    let mut events: Vec<Event> = Vec::new();
    for token in tokens {
        if let Token::Open(name, fields) = &token
            && name.eq_ignore_ascii_case("time")
        {
            let start = attribute(fields, "begin").and_then(|value| time(&value));
            let end = attribute(fields, "end").and_then(|value| time(&value));
            let previous = events.last().map_or(0., |event| event.start);
            events.push(Event {
                start: start.unwrap_or(previous),
                end,
                text: String::new(),
            });
        } else if let Some(event) = events.last_mut() {
            append(&mut event.text, &token);
        }
    }
    for event in &mut events {
        event.text = settle(&event.text);
    }
    events
}

#[cfg(test)]
mod tests {
    use super::super::{Cue, parse, parse_at};

    fn cues(text: &str) -> Vec<(f64, f64, String)> {
        parse(text).map_or_else(Vec::new, |cues| cues.into_iter().map(row).collect())
    }

    fn row(cue: Cue) -> (f64, f64, String) {
        let round = |time: f64| (time * 1_000.).round() / 1_000.;
        (round(cue.start), round(cue.end), cue.text)
    }

    fn rows(list: &[(f64, f64, &str)]) -> Vec<(f64, f64, String)> {
        list.iter()
            .map(|(a, b, text)| (*a, *b, (*text).to_owned()))
            .collect()
    }

    #[test]
    fn frame_counts_use_the_file_then_the_video_then_film() {
        let body = "{25}{50}{y:i}One|two\n{75}{}{c:$0000FF}open\n";
        assert_eq!(
            cues(&format!("{{1}}{{1}}25.000\n{body}")),
            rows(&[(1., 2., "One\ntwo"), (3., 11., "open")])
        );
        let at = parse_at(body, Some(50.)).unwrap();
        assert_eq!((at[0].start, at[0].end), (0.5, 1.));
        assert_eq!(at[0].styles.len(), 1);
        let film = parse("{24000}{48000}x").unwrap();
        assert!((film[0].start - 1_001.).abs() < 1e-6);
        assert_eq!(
            cues("-->> 25\nA\nB\n\n-->> 50\n\n-->> 24000\nlast"),
            rows(&[(1.043, 2.085, "A\nB"), (1_001., 1_009., "last")])
        );
    }

    #[test]
    fn one_line_formats_keep_their_units_and_styles() {
        assert_eq!(
            cues("[10][25]/i|\\b|_u\n[30][]next\n[60][70]end"),
            rows(&[(1., 2.5, "i\nb\nu"), (3., 6., "next"), (6., 7., "end")])
        );
        assert_eq!(parse("[10][25]/i|\\b|_u").unwrap()[0].styles.len(), 3);
        assert_eq!(cues("{0:00:01}{0:00:03}a|b"), rows(&[(1., 3., "a\nb")]));
        assert_eq!(
            cues("   80,  164,\"a, \"b\"|c\""),
            rows(&[(8., 16.4, "a, \"b\"\nc")])
        );
        assert_eq!(
            cues("00:00:01:one|two\n00:00:03:\n0:0:20 three\n00:00:21=four"),
            rows(&[
                (1., 3., "one\ntwo"),
                (20., 21., "three"),
                (21., 29., "four")
            ])
        );
    }

    #[test]
    fn a_long_style_code_does_not_slow_every_line() {
        // Comparing the whole code again for each line would take minutes.
        let source = format!("{{Y:{}i}}{}", "x".repeat(900_000), "a|".repeat(400_000));
        let began = std::time::Instant::now();
        let text = super::microdvd_text(&source);
        assert!(text.starts_with("<i>a</i>\n<i>a</i>\n"));
        assert!(began.elapsed().as_secs() < 5);
    }

    #[test]
    fn block_formats_stop_at_their_own_marks() {
        assert_eq!(
            cues(
                "[INFORMATION]\n[TITLE]x\n[SUBTITLE]\n00:00:01.50,00:00:02.25\none[br]two\nthree\n\n00:00:03.00,00:00:04.00\nnext"
            ),
            rows(&[(1.5, 2.25, "one\ntwo\nthree"), (3., 4., "next")])
        );
        assert_eq!(
            cues("0:00:00.599,0:00:04.160\n>> ALICE: Hi\n\n0:00:04.160,0:00:06.770\nlast"),
            rows(&[(0.599, 4.16, ">> ALICE: Hi"), (4.16, 6.77, "last")])
        );
        assert_eq!(
            cues(
                "[TITLE]\nx\n[BEGIN]\n[00:00:01]\none|two\n[00:00:02]\n\n[00:00:05]\nthree\n[END]"
            ),
            rows(&[(1., 2., "one\ntwo"), (5., 13., "three")])
        );
        assert_eq!(
            cues("[00:00:01]one[br]two\n[00:00:02]\n[00:00:04]three\n[00:00:05]"),
            rows(&[(1., 2., "one\ntwo"), (4., 5., "three")])
        );
        assert_eq!(
            cues("{HEAD\nCODEPAGE=1252\n}\n{T 00:00:01:50\nfirst\nsecond\n}\n{T 00:00:03:00\n}\n"),
            rows(&[(1.5, 3., "first\nsecond")])
        );
        assert_eq!(
            cues("TITLE=x\nFORMAT=TIME\n# comment\n1.5 2\nHello\nthere\n\n1 1.5\nBye"),
            rows(&[(1.5, 3.5, "Hello\nthere"), (4.5, 6., "Bye")])
        );
        assert_eq!(cues("FORMAT=25\n25 50\nHello"), rows(&[(1., 3., "Hello")]));
    }

    #[test]
    fn jacosub_applies_resolution_styles_comments_and_joins() {
        let text = "#TIMERES 100\n# a comment\n0:00:01.50 0:00:02.00 VTJC {note}\\Bbold\\b plain~x\\nnew \\\njoined\n\
            @300 @400 HELLO\n@500 @600 D1 I am here";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed[0].styles.len(), 1);
        assert_eq!(
            cues(text),
            rows(&[
                (1.5, 2., "VTJC bold plain\u{a0}x\nnew joined"),
                (3., 4., "HELLO"),
                (5., 6., "I am here")
            ])
        );
    }

    #[test]
    fn sami_keeps_one_language_and_real_text_clears() {
        let sami = "<SAMI><HEAD><STYLE><!-- P { margin: 1pt } --></STYLE></HEAD><BODY>\n\
            <SYNC Start=1000><P Class=ENCC>It's <i>one</i> &amp;\n two<br>&lt;three&gt;\n<P Class=FRCC>un\n\
            <SYNC Start=2500><P Class=ENCC>&nbsp;\n<SYNC Start=\"3000\"><P Class=ENCC>last</BODY></SAMI>";
        assert_eq!(
            cues(sami),
            rows(&[(1., 2.5, "It's one & two\n<three>"), (3., 11., "last")])
        );
        assert_eq!(parse(sami).unwrap()[0].styles.len(), 1);
        let real = "<window type=\"generic\" duration=\"10\">\n<time begin=\"1.5\"/><clear/>One<br/><b>two</b>\n\
            <time begin=\"0:03\" end=\"0:00:04.5\"/><clear/>three</window>";
        assert_eq!(
            cues(real),
            rows(&[(1.5, 3., "One\ntwo"), (3., 4.5, "three")])
        );
    }

    #[test]
    fn closed_caption_scripts_run_through_the_broadcast_decoder() {
        // Load "HELLO" off screen, show it, then clear the screen.
        let text = "Scenarist_SCC V1.0\n\n00:00:01:00\t9420 9420 9470 9470 c845 4c4c 4f80\n\n\
            00:00:02:00\t942f 942f\n\n00:00:04:00\t942c 942c\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "HELLO");
        assert!((parsed[0].start - 61. * 1_001. / 30_000.).abs() < 1e-9);
        assert!((parsed[0].end - 121. * 1_001. / 30_000.).abs() < 1e-9);
        // Drop-frame numbers follow the clock on the wall.
        let late = text
            .replace("00:00:02:00", "01:00:00;00")
            .replace("00:00:04:00", "01:00:02;00");
        let start = parse(&late).unwrap()[0].start;
        assert!((start - 3_600.).abs() < 0.05, "{start}");
    }

    #[test]
    fn unrelated_text_is_not_a_subtitle() {
        for text in [
            "plain words\nand 12:30 more",
            "{\"json\": 1}",
            "[section]\nkey=1",
            "<html><body>text</body></html>",
            "{99999999999}{1}x",
            "Scenarist_SCC V1.0\n\nzz:00:00:00 9420",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
