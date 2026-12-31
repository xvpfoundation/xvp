//! TTML text and IMSC images with parallel and sequential timing. XML characters reach
//! the renderer as plain text, never as another caption or markup language.
use super::{Cue, MAX_BYTES, MAX_CUE_BYTES, MAX_CUES, markup::decorate};
use crate::order::{rank, sort_by_key};
use roxmltree::{Document, Node, ParsingOptions};

const TT: &str = "http://www.w3.org/ns/ttml";
const STYLE: &str = "http://www.w3.org/ns/ttml#styling";

fn dfxp(ns: &str) -> bool {
    matches!(
        ns,
        "http://www.w3.org/2006/04/ttaf1" | "http://www.w3.org/2006/10/ttaf1"
    )
}

fn styling(ns: Option<&str>) -> bool {
    ns == Some(STYLE)
        || ns.is_some_and(|s| {
            s.split_once('#')
                .is_some_and(|(base, kind)| dfxp(base) && matches!(kind, "style" | "styling"))
        })
}

fn parameter<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| {
            a.name() == name
                && a.namespace().is_some_and(|s| {
                    s.strip_suffix("#parameter")
                        .is_some_and(|base| base == TT || dfxp(base))
                })
        })
        .map(|a| a.value())
}
const SECOND: u64 = 1_000_000_000;
const LIMIT: u64 = 1_000 * 3_600 * SECOND;

mod clock;
mod layout;
mod styles;
use clock::Clock;
use styles::Styles;

#[derive(Clone, Copy)]
struct Context {
    clock: Clock,
    start: u128,
    end: Option<u128>,
    sequential: bool,
    fixed: bool,
    hidden: bool,
    invisible: bool,
    delimiter: bool,
    flags: u8,
    color: Option<u32>,
    reading: Option<roxmltree::NodeId>,
    block: layout::Block,
}

impl Context {
    fn child(self, node: Node<'_, '_>, styles: &Styles) -> Option<Self> {
        let mut scope = self.timed(node)?;
        styles.apply(node, &mut scope)?;
        Some(scope)
    }

    fn timed(self, node: Node<'_, '_>) -> Option<Self> {
        let mut next = Self {
            sequential: false,
            ..self
        };
        let mut stop = None;
        let mut duration = None;
        for a in node.attributes() {
            match (a.namespace(), a.name(), a.value()) {
                (None, "begin", value) => {
                    next.start = self.start.checked_add(self.clock.time(value)?)?
                }
                (None, "end", value) => {
                    stop = Some(self.start.checked_add(self.clock.time(value)?)?)
                }
                (None, "dur", value) => duration = Some(self.clock.time(value)?),
                (None, "timeContainer", "seq") if node.tag_name().namespace().is_some() => {
                    next.sequential = true;
                }
                (None, "timeContainer", "par") | (_, "timeBase", "media") => {}
                (_, "timeBase", "smpte") if self.clock.smpte && node.has_tag_name("tt") => {}
                (
                    _,
                    "begin" | "end" | "dur" | "timeContainer" | "timeBase" | "repeatCount"
                    | "repeatDur" | "condition",
                    _,
                ) => return None,
                _ => {}
            }
        }
        if stop.is_some_and(|end| end < next.start) {
            return None;
        }
        // TTML2 §12.2.5. Untimed leaves in a sequence have zero duration.
        next.fixed = stop.is_some() || duration.is_some();
        if self.sequential
            && !next.fixed
            && (matches!(node.tag_name().name(), "br" | "image")
                || (node.has_tag_name("span") && !node.children().any(|n| n.is_element())))
        {
            duration = Some(0);
        }
        let duration_end = duration.map(|d| next.start + d);
        next.end = [self.end, stop, duration_end].into_iter().flatten().min();
        let limit = self.clock.scale(LIMIT);
        (next.start < limit && next.end.is_none_or(|end| end <= limit)).then_some(next)
    }

    fn clip(&mut self, start: u128, end: Option<u128>) {
        self.start = self.start.max(start);
        if let Some(end) = end {
            self.end = Some(self.end.unwrap_or(end).min(end));
        }
    }

    // In a sequence the next sibling's offsets count from the previous end.
    // In a parallel group only the last end determines its implicit duration.
    fn advance(&mut self, latest: &mut u128, end: u128) {
        *latest = end.max(*latest);
        if self.sequential {
            self.start = *latest;
        }
    }

    fn finish(self, latest: u128) -> u128 {
        let limit = self.end.unwrap_or(latest);
        if self.fixed { limit } else { latest.min(limit) }
    }
}

struct Change {
    parts: std::ops::Range<usize>,
    start: u128,
    end: u128,
    style: styles::Properties,
}

fn content(node: Node<'_, '_>, parent: Node<'_, '_>) -> bool {
    node.tag_name().namespace() == parent.tag_name().namespace() && !node.has_tag_name("metadata")
}

#[derive(Clone, Copy)]
struct Part<'a> {
    timing: Context,
    text: Option<&'a str>, // None denotes an explicit line break.
}

fn inline<'a>(
    parent: Node<'a, '_>,
    mut timing: Context,
    styles: &Styles,
    depth: usize,
    parent_hidden: bool,
    parts: &mut Vec<Part<'a>>,
    changes: &mut Vec<Change>,
) -> Option<u128> {
    if depth > 32 {
        return None;
    }
    let first = parts.len();
    let from = changes.len();
    let mut window = None;
    for set in parent
        .children()
        .filter(|n| content(*n, parent) && n.has_tag_name("set"))
    {
        if set.has_children() || timing.sequential || parent.tag_name().namespace() != Some(TT) {
            return None;
        }
        let interval = timing.timed(set)?;
        if timing.hidden || window.is_some() {
            // A hidden element can only reveal its own text, never a hidden ancestor.
            if window.is_some()
                || (depth > 0 && parent_hidden)
                || set.attribute((STYLE, "display")) != Some("auto")
                || set.attributes().any(|a| {
                    !matches!(
                        (a.namespace(), a.name()),
                        (None, "begin" | "end" | "dur") | (Some(STYLE), "display")
                    )
                })
            {
                return None;
            }
            window = Some(interval);
            timing.hidden = parent_hidden;
        } else {
            let style = styles.properties(set)?;
            if style.changes_text()
                && let Some(end) = interval.end
                && interval.start < end
            {
                if changes.len() >= 32 {
                    return None;
                }
                changes.push(Change {
                    parts: first..first,
                    start: interval.start,
                    end,
                    style,
                });
            }
        }
    }
    let own = from..changes.len();
    let mut latest = timing.start;
    for child in parent.children() {
        if child.is_text() && !timing.sequential {
            let text = child.text();
            if !timing.fixed && text.is_some_and(|s| !s.trim().is_empty()) {
                latest = timing.end.unwrap_or(latest);
            }
            parts.push(Part { timing, text });
        } else if child.is_element() && content(child, parent) && !child.has_tag_name("set") {
            let scope = timing.child(child, styles)?;
            let end = match child.tag_name().name() {
                "span" => inline(
                    child,
                    scope,
                    styles,
                    depth + 1,
                    timing.hidden,
                    parts,
                    changes,
                )?,
                "br" if !child.has_children() => {
                    parts.push(Part {
                        timing: scope,
                        text: None,
                    });
                    scope.end.unwrap_or(scope.start)
                }
                _ => return None,
            };
            timing.advance(&mut latest, end);
        }
    }
    for change in &mut changes[own] {
        change.parts.end = parts.len();
    }
    if let Some(set) = window {
        for part in &mut parts[first..] {
            part.timing.clip(set.start, set.end);
        }
    }
    Some(timing.finish(latest))
}

fn render(parts: &[Part<'_>], clock: Clock, start: u128, end: u128) -> Cue {
    let mut text = String::new();
    let mut styles = Vec::new();
    let mut units = 0;
    let mut space = false;
    let mut reading = None;
    let mut opened = false;
    for part in parts {
        if part.timing.hidden
            || part.timing.invisible
            || part.timing.start > start
            || part.timing.end.is_some_and(|stop| stop <= start)
        {
            continue;
        }
        // Indentation between ruby spans must not separate a delimiter from its reading.
        if (opened || reading.is_some()) && part.text.is_some_and(|s| s.trim().is_empty()) {
            space = true;
            continue;
        }
        // TTML2 §10.2.35. Keep explicit fallback delimiters, including their styles.
        let delimiter = part.timing.delimiter && part.text.is_some_and(|s| !s.trim().is_empty());
        let closing = reading.is_some() && reading != part.timing.reading;
        if closing {
            if delimiter {
                space = false;
            } else {
                text.push(')');
                units += 1;
            }
            reading = None;
        }
        let Some(value) = part.text else {
            text.push('\n');
            units += 1;
            space = false;
            opened = false;
            continue;
        };
        if reading != part.timing.reading {
            if value.trim().is_empty() {
                continue;
            }
            if !opened {
                text.push('(');
                units += 1;
            }
            space = false;
            reading = part.timing.reading;
        }
        opened = delimiter && !closing;
        let offset = text.len();
        let leading = space;
        for c in value.chars() {
            if matches!(c, ' ' | '\t' | '\r' | '\n') {
                space = !text.is_empty() && !text.ends_with('\n');
            } else if !c.is_control() {
                if space {
                    text.push(' ');
                    space = false;
                }
                text.push(c);
            }
        }
        let next = units + text[offset..].encode_utf16().count() as u16;
        if next > units {
            decorate(
                &mut styles,
                units + u16::from(leading),
                next,
                part.timing.flags,
                part.timing.color,
            );
        }
        units = next;
    }
    if reading.is_some() {
        text.push(')');
    }
    Cue {
        start: clock.seconds(start),
        end: clock.seconds(end),
        text,
        styles,
        placement: None,
        appearance: None,
        picture: None,
    }
}

#[derive(Default)]
struct Script<'a> {
    styles: Styles,
    images: &'a [&'a [u8]],
    cues: Vec<Cue>,
    bytes: usize,
    work: usize,
}

impl Script<'_> {
    fn image(&mut self, source: &str, mut scope: Context) -> Option<()> {
        self.styles.clip(&mut scope);
        let Some(end) = scope
            .end
            .filter(|end| !scope.hidden && !scope.invisible && *end > scope.start)
        else {
            return Some(());
        };
        let Some(place) = self.styles.place(scope.block) else {
            return Some(());
        };
        // A resource must be embedded. Never follow a location from a subtitle.
        let bytes = if let Some(data) = source.strip_prefix("data:image/png;base64,") {
            crate::base64::decode(data.as_bytes())
        } else {
            let resource = source
                .strip_prefix("urn:mpeg:14496-30:subs:")
                .and_then(|n| n.parse::<usize>().ok()?.checked_sub(1))
                .and_then(|i| self.images.get(i));
            let Some(data) = resource else {
                return Some(());
            };
            // Repeated references must not multiply work or memory.
            self.work += data.len();
            if self.work > 4 * MAX_BYTES {
                return None;
            }
            Some(data.to_vec())
        };
        if let Some(image) = bytes.and_then(|data| super::Picture::from_png(data, place)) {
            let start = scope.clock.seconds(scope.start);
            let end = scope.clock.seconds(end);
            // Bound the decoded canvas even for many tiny compressed resources.
            let mut room = super::picture::MOST - (image.width * image.height) as usize;
            for cue in &self.cues {
                if start < cue.end
                    && cue.start < end
                    && let Some(other) = &cue.picture
                {
                    let pixels = (other.width * other.height) as usize;
                    if other.place == place || pixels > room {
                        return Some(());
                    }
                    room -= pixels;
                }
            }
            self.bytes += image.size();
            if self.bytes > MAX_BYTES || self.cues.len() >= MAX_CUES {
                return None;
            }
            self.cues
                .push(super::pictures::cue(start, end, image.into()));
        }
        Some(())
    }

    fn paragraph(
        &mut self,
        node: Node<'_, '_>,
        scope: Context,
        parent_hidden: bool,
    ) -> Option<u128> {
        let mut parts = Vec::new();
        let mut changes = Vec::new();
        let finish = inline(
            node,
            scope,
            &self.styles,
            0,
            parent_hidden,
            &mut parts,
            &mut changes,
        )?;
        let bytes = parts
            .iter()
            .map(|p| p.text.map_or(1, str::len) + 2 * usize::from(p.timing.reading.is_some()))
            .sum::<usize>();
        if bytes > MAX_CUE_BYTES {
            return None;
        }
        let mut times = Vec::new();
        for part in &mut parts {
            if part.timing.hidden {
                part.timing.end = Some(part.timing.start);
                continue;
            }
            self.styles.clip(&mut part.timing);
            let timing = &part.timing;
            if let Some(end) = timing.end {
                if end > timing.start {
                    for time in [timing.start, end] {
                        if let Err(at) = times.binary_search(&time) {
                            times.insert(at, time);
                        }
                    }
                }
            } else if part.text.is_some_and(|s| !s.trim().is_empty()) {
                return None;
            }
            // Timed spans can replicate a long paragraph at every timestamp.
            // Cap both the output and the amount scanned to produce it.
            if times.len() > 65 {
                return None;
            }
        }
        for change in &changes {
            for time in [change.start, change.end] {
                if let Err(at) = times.binary_search(&time) {
                    times.insert(at, time);
                }
            }
        }
        if times.len() > 65 {
            return None;
        }
        let updates: usize = changes.iter().map(|change| change.parts.len()).sum();
        self.work += (parts.len() + bytes + updates) * times.len().saturating_sub(1);
        if self.work > 4 * MAX_BYTES {
            return None;
        }
        let mut frame = Vec::new();
        for &[start, end] in times.array_windows() {
            let mut block = scope.block;
            let visible = if changes.is_empty() {
                &parts
            } else {
                frame.clone_from(&parts);
                for change in &changes {
                    if change.start <= start && start < change.end {
                        for part in &mut frame[change.parts.clone()] {
                            change.style.paint(&mut part.timing);
                        }
                        if change.parts == (0..parts.len()) {
                            block.align = change.style.layout.align.or(block.align);
                        }
                    }
                }
                &frame
            };
            let mut cue = render(visible, scope.clock, start, end);
            cue.placement = self.styles.placement(block);
            if cue.text.trim().is_empty() {
                continue;
            }
            self.bytes += cue.text.len();
            if self.bytes > MAX_BYTES || self.cues.len() >= MAX_CUES {
                return None;
            }
            self.cues.push(cue);
        }
        Some(finish)
    }

    fn blocks(&mut self, parent: Node<'_, '_>, mut timing: Context, depth: usize) -> Option<u128> {
        if depth > 32 {
            return None;
        }
        let mut latest = timing.start;
        for node in parent.children().filter(Node::is_element) {
            if !content(node, parent) {
                continue;
            }
            let scope = timing.child(node, &self.styles)?;
            let end = match node.tag_name().name() {
                "div" => {
                    if let Some(source) = node.attribute((
                        "http://www.smpte-ra.org/schemas/2052-1/2010/smpte-tt",
                        "backgroundImage",
                    )) {
                        self.image(source, scope)?;
                    }
                    self.blocks(node, scope, depth + 1)?
                }
                "image" if node.attribute("type") == Some("image/png") => {
                    self.image(node.attribute("src").unwrap_or_default(), scope)?;
                    scope.end.unwrap_or(scope.start)
                }
                "p" => self.paragraph(node, scope, timing.hidden)?,
                _ => return None,
            };
            timing.advance(&mut latest, end);
        }
        Some(timing.finish(latest))
    }
}

pub(super) fn parse(input: &str) -> Option<Vec<Cue>> {
    document(input, None, &[]).filter(|cues| !cues.is_empty())
}

/// A segmented TTML sample can be silent. Its presentation end also
/// bounds otherwise open-ended text on the media timeline.
pub(super) fn sample(input: &str, end: f64) -> Option<Vec<Cue>> {
    with_images(input, end, &[])
}

pub(super) fn with_images(input: &str, end: f64, images: &[&[u8]]) -> Option<Vec<Cue>> {
    let limit = ((end * SECOND as f64).ceil() as u64).min(LIMIT);
    document(input, Some(limit), images)
}

fn document(input: &str, end: Option<u64>, images: &[&[u8]]) -> Option<Vec<Cue>> {
    let doc = Document::parse_with_options(
        input,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 80_000,
            ..Default::default()
        },
    )
    .ok()?;
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    if root.tag_name().name() != "tt"
        || ns.is_some_and(|s| s != TT && !dfxp(s.strip_suffix('#').unwrap_or(s)))
    {
        return None;
    }
    let mut children = root.children().filter(Node::is_element);
    let first = children.next()?;
    let body = if first.has_tag_name("head") {
        children.next()?
    } else {
        first
    };
    if body.tag_name().namespace() != ns || !body.has_tag_name("body") || children.next().is_some()
    {
        return None;
    }
    // IMSC keeps images and text in separate tracks.
    let mut picture = false;
    for node in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().namespace() == ns)
    {
        match node.tag_name().name() {
            "image" if node.parent_element()?.has_tag_name("div") => picture = true,
            "image" | "audio" | "data" => return None,
            "div" if node.attributes().any(|a| a.name() == "backgroundImage") => picture = true,
            _ if node.has_attribute("src") => return None,
            _ => {}
        }
    }
    if picture && body.descendants().any(|n| n.has_tag_name("p")) {
        return None;
    }
    let clock = Clock::read(root)?;
    let mut timing = Context {
        clock,
        start: 0,
        sequential: false,
        fixed: false,
        hidden: false,
        invisible: false,
        delimiter: false,
        flags: 0,
        color: None,
        reading: None,
        block: layout::Block::default(),
        end: end.map(|n| clock.scale(n)),
    }
    .timed(root)?;
    let mut script = Script {
        images,
        styles: Styles::read(root, timing)?,
        ..Script::default()
    };
    script.styles.apply(root, &mut timing)?;
    let timing = timing.child(body, &script.styles)?;
    script.blocks(body, timing, 0)?;
    sort_by_key(&mut script.cues, |cue| rank(cue.start));
    Some(script.cues)
}

#[cfg(test)]
pub(super) const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_png_uses_the_image_region_and_its_inherited_time() {
        let xml = format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml"
           xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px">
           <head><layout><region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/></layout></head>
           <body begin="1s"><div region="r" dur="2s">
           <image type="image/png" s:extent="1px 1px" src="data:image/png;base64,{}"/>
           </div></body></tt>"#,
            super::RED
        );
        let cues = parse(&xml).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].start, cues[0].end), (1., 3.));
        let pic = cues[0].picture.as_ref().unwrap();
        assert_eq!((pic.width, pic.height), (1, 1));
        assert_eq!((pic.place.left, pic.place.top), (0.25, 0.5));
        assert_eq!((pic.place.width, pic.place.height), (0.25, 0.25));
        assert_eq!(crate::base64::encode(pic.png().unwrap()), super::RED);
        for bad in [
            xml.replace("data:image/png;base64,", "https://example.test/"),
            xml.replace("1px 2px", "4px 2px"),
            xml.replace("GP4", "AAA"),
            xml.replace("</div>", "<p>text</p></div>"),
        ] {
            assert!(parse(&bad).is_none());
        }
    }

    use crate::captions::{MAX_CUE_BYTES, MAX_CUES, parse};

    #[test]
    fn parallel_intervals_are_relative_and_clipped() {
        let cues = parse(r#"<?xml version="1.0"?>
          <tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:timeBase="media">
            <head><metadata>Ignore this</metadata></head>
            <body begin="0.5h" dur="1m"><div begin="00:00:20" dur="3s">
              <p begin="00:00:02.500" end="4s">Clipped</p>
              <p begin="500ms" dur="1s" end="2s">Duration wins</p>
              <div begin="1s" dur="1.5s"><p begin="0.3s">Inherited</p></div>
              <p begin="4s" dur="1s">Outside</p>
            </div></body>
          </tt>"#).unwrap();
        assert_eq!(
            cues.iter()
                .map(|c| (c.start, c.end, c.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (1820.5, 1821.5, "Duration wins"),
                (1821.3, 1822.5, "Inherited"),
                (1822.5, 1823., "Clipped"),
            ]
        );
    }

    #[test]
    fn inline_spans_and_rtl_stay_plain_with_utf16_styles() {
        let cues = parse(r##"<tt:tt xmlns:tt="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
        <tt:body><tt:div><tt:p dur="1s">
          🌅 <tt:span s:fontWeight="bold">海<tt:span s:fontStyle="italic">ن</tt:span></tt:span>
          <tt:br/> مرحبا &amp; &lt;b&gt; &amp;lt;
        </tt:p></tt:div></tt:body></tt:tt>"##).unwrap();
        assert_eq!(cues[0].text, "🌅 海ن\nمرحبا & <b> &lt;");
        assert_eq!(
            cues[0]
                .styles
                .iter()
                .map(|r| (r.start, r.end, r.flags))
                .collect::<Vec<_>>(),
            [(3, 4, 1), (4, 5, 3)]
        );
    }

    #[test]
    fn foreign_subtrees_and_metadata_are_not_caption_text() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:x="urn:extra">
        <body><div><x:p><span>Wrong</span></x:p><p dur="1s">Hi<metadata><x:data><x:note>Wrong</x:note></x:data></metadata><x:span>Wrong</x:span>!</p></div></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Hi!");
    }

    #[test]
    fn an_open_paragraph_uses_the_presentation_end() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
          <p begin="1s">One</p><p begin="2s" end="3s">Two</p></div></body></tt>"#;
        let cues = crate::captions::parse_for_media(xml, None, 4.).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start, cues[0].end, cues[1].end), (1., 4., 3.));
        assert!(crate::captions::parse_for_media(xml, None, f64::INFINITY).is_none());
        let segment = super::sample(xml, 4.).unwrap();
        assert_eq!((segment[0].end, segment[1].end), (4., 3.));
    }

    #[test]
    fn visibility_can_be_restored_but_not_inside_display_none() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
        <body><div s:visibility="hidden"><p dur="1s">Hidden<span s:visibility="visible">Seen</span></p></div></body></tt>"#;
        assert_eq!(parse(xml).unwrap()[0].text, "Seen");
        assert!(parse(&xml.replace("visibility=\"hidden", "display=\"none")).is_none());
    }

    #[test]
    fn timed_styles_keep_text_visible_only_in_its_window() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
        <body><p dur="5s"><set s:fontFamily="serif" begin="1s"/><set s:visibility="hidden" begin="2s" dur="1s"/>A<span s:display="none"><set begin="3s" dur="1s" s:display="auto"/>B</span></p></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!(
            cues.iter()
                .map(|c| (c.start, c.end, &*c.text))
                .collect::<Vec<_>>(),
            [(0., 2., "A"), (3., 4., "AB"), (4., 5., "A")]
        );
    }

    #[test]
    fn timed_spans_use_exact_boundaries_and_keep_gaps() {
        let cues = parse(
            r#"<tt><body><p begin="100ms">
          <span dur="200ms">A<span begin="0.1s">B</span></span>
          <span begin="0.2s" end="0.5s">C</span>
          <span begin="1s" dur="0.2s">D</span>
        </p></body></tt>"#,
        )
        .unwrap();
        assert_eq!(
            cues.iter()
                .map(|c| (c.start, c.end, c.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (0.1, 0.2, "A"),
                (0.2, 0.3, "AB"),
                (0.3, 0.6, "C"),
                (1.1, 1.3, "D"),
            ]
        );
    }

    #[test]
    fn rational_frames_and_ticks_share_boundaries() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter"
            ttp:frameRate="30" ttp:frameRateMultiplier="1000 1001" ttp:subFrameRate="2">
          <body begin="1s"><div><p begin="1f" dur="29f"><span dur="1f">A</span><span begin="2t">B</span></p>
          <p begin="1.001s" dur="00:00:00:14.1">C</p></div></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].end, cues[1].start);
        assert_eq!(cues[1].end, cues[2].start);
        assert_eq!(cues[2].start, 2.001);
        assert!((cues[2].end - (2.001 + 14.5 * 1.001 / 30.)).abs() < 1e-12);
    }

    #[test]
    fn explicit_ticks_and_media_time_defaults() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter"
            ttp:frameRate="25" ttp:tickRate="90000">
            <body><p begin="45000t" dur="12.5f">A</p></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (0.5, 1.));
        let clipped = super::sample(xml, 0.75).unwrap();
        assert_eq!((clipped[0].start, clipped[0].end), (0.5, 0.75));
        let cues = parse(r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><p begin="1t" dur="15f">X</p></body></tt>"#).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (1., 1.5));
    }

    #[test]
    fn hidden_paragraphs_can_be_shown_briefly_without_shifting_the_next_cue() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
            <head><styling><style xml:id="hide" s:display="none"/></styling></head>
            <body timeContainer="seq" end="19s">
              <p dur="2s" style="hide">Skipped</p>
              <p dur="6s" style="hide">First<set begin="1s" dur="2s" s:display="auto"/></p>
              <p dur="4s" s:display="none"><set begin="2s" s:display="auto"/>Second<span style="hide">hidden</span></p>
              <div dur="2s" style="hide"><p s:display="none"><set s:display="auto"/>Hidden ancestor</p></div>
              <div><p dur="9s" style="hide"><set begin="1s" dur="10s" s:display="auto"/>Last</p>
                <p dur="8s" style="hide" s:display="auto">Parallel</p></div>
            </body></tt>"#;
        let cues = parse(xml).unwrap();
        let times: Vec<_> = cues.iter().map(|c| (&*c.text, c.start, c.end)).collect();
        assert_eq!(
            times,
            [
                ("First", 3., 5.),
                ("Second", 10., 12.),
                ("Parallel", 14., 19.),
                ("Last", 15., 19.)
            ]
        );
    }

    #[test]
    fn unsupported_display_changes_do_not_leak_text() {
        for change in [
            r#"<set begin="bad" s:display="auto"/>"#,
            r#"<set s:display="auto" s:color="blue"/>"#,
            r#"<set s:display="none"/>"#,
            r#"<set s:display="auto">text</set>"#,
            r#"<set s:display="auto"/><set s:display="auto"/>"#,
            r#"<span><set s:display="auto"/></span>"#,
        ] {
            let xml = format!(
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
                <body><p dur="2s" s:display="none">{change}Hidden</p></body></tt>"#
            );
            assert!(super::sample(&xml, 2.).is_none(), "{change}");
        }
    }

    #[test]
    fn timed_regions_clip_the_cue_without_moving_its_clock() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml">
            <head><layout begin="1s"><region xml:id="a" begin="1s" dur="3s"/></layout></head>
            <body region="a" begin="1s">
                <p end="2s">Earlier</p><p begin="2s" end="3s">Inside</p>
                <p begin="3s">Open</p><p begin="4s" dur="1s">Past</p>
            </body></tt>"#;
        let cues = parse(xml).unwrap();
        let times: Vec<_> = cues.iter().map(|c| (&*c.text, c.start, c.end)).collect();
        assert_eq!(
            times,
            [("Earlier", 2., 3.), ("Inside", 3., 4.), ("Open", 4., 5.)]
        );
        let clipped = super::sample(xml, 4.5).unwrap();
        assert_eq!(clipped[2].end, 4.5);
        for bad in [r#"end="0s""#, r#"dur="not-time""#] {
            assert!(parse(&xml.replace(r#"dur="3s""#, bad)).is_none());
        }
    }

    #[test]
    fn timed_picture_region_bounds_an_otherwise_open_image() {
        let xml = image_document(r#"<div m:backgroundImage="urn:mpeg:14496-30:subs:1"/>"#)
            .replace(r#"xml:id="a""#, r#"xml:id="a" begin="2s" end="3s""#);
        let png = crate::base64::decode(super::RED.as_bytes()).unwrap();
        let cues = super::with_images(&xml, 4., &[&png]).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (2., 3.));
    }

    #[test]
    fn sequential_containers_advance_after_the_last_parallel_child() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:m="http://www.w3.org/ns/ttml#metadata">
            <body timeContainer="seq" begin="1s" end="12s">
              <metadata><m:desc>Notes</m:desc></metadata>
              <div><p begin="1s" dur="3s">Long</p><p dur="1s">Short</p></div>
              <div begin="1s" timeContainer="seq">
                <p begin="1s" end="3s">Later</p>
                <p dur="2s">Next</p>
              </div>
              <p dur="5s">Clipped</p>
              <p dur="1s">Past</p>
            </body></tt>"#;
        let cues = parse(xml).unwrap();
        let times: Vec<_> = cues.iter().map(|c| (&*c.text, c.start, c.end)).collect();
        assert_eq!(
            times,
            [
                ("Short", 1., 2.),
                ("Long", 2., 5.),
                ("Later", 7., 9.),
                ("Next", 9., 11.),
                ("Clipped", 11., 12.)
            ]
        );
    }

    #[test]
    fn sequential_spans_share_exact_frame_boundaries_and_respect_the_parent_end() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:p="http://www.w3.org/ns/ttml#parameter"
            p:frameRate="25"><body><p timeContainer="seq" begin="1s" dur="1s">
              skipped<span dur="5f">A</span><br/><span>no duration</span>
              <span><span dur="10f">B</span></span><span begin="5f" dur="10f">C</span>
            </p></body></tt>"#;
        let cues = parse(xml).unwrap();
        let times: Vec<_> = cues.iter().map(|c| (&*c.text, c.start, c.end)).collect();
        assert_eq!(times, [("A", 1., 1.2), ("B", 1.2, 1.6), ("C", 1.8, 2.)]);
    }

    #[test]
    fn sequential_open_end_stops_at_the_segment_boundary() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body timeContainer="seq">
          <div dur="2s"><p>First</p></div><p>Last</p><p dur="1s">Past</p></body></tt>"#;
        let cues = super::sample(xml, 3.5).unwrap();
        let times: Vec<_> = cues.iter().map(|c| (&*c.text, c.start, c.end)).collect();
        assert_eq!(times, [("First", 0., 2.), ("Last", 2., 3.5)]);
        assert!(parse(&xml.replace("seq", "invalid")).is_none());
    }

    #[test]
    fn ruby_uses_authored_delimiters_and_keeps_the_reading_style() {
        let xml = include_str!("../../../../testdata/Readings.ttml");
        let cues = parse(xml).unwrap();
        assert_eq!(cues[0].text, "🌅日【ひ】月(つき)");
        let run = cues[0].styles[0];
        assert_eq!((run.start, run.end, run.flags), (4, 5, 1));
    }

    #[test]
    fn ruby_only_uses_delimiters_while_they_are_visible() {
        let xml = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling">
        <body><p dur="2s">漢字<span s:ruby="delimiter" begin="1s">(</span><span s:ruby="text">かんじ</span><span s:ruby="delimiter" begin="1s">)</span>です</p></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!(cues.len(), 2);
        for cue in cues {
            assert_eq!(cue.text, "漢字(かんじ)です");
        }
    }

    #[test]
    fn final_reading_ignores_blank_spans_and_keeps_utf16_offsets() {
        let xml = r#"<tt xmlns:s="http://www.w3.org/ns/ttml#styling">
        <body><p dur="1s">🌅日<span s:ruby="text">   </span><span s:ruby="text" s:fontWeight="bold">ひ</span></p></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert_eq!(cues[0].text, "🌅日(ひ)");
        let run = cues[0].styles[0];
        assert_eq!((run.start, run.end, run.flags), (4, 5, 1));
    }

    fn image_document(content: &str) -> String {
        format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling"
            xmlns:m="http://www.smpte-ra.org/schemas/2052-1/2010/smpte-tt" s:extent="2px 2px">
            <head><layout><region xml:id="a" s:origin="0px 0px" s:extent="1px 1px"/>
            <region xml:id="b" s:origin="1px 0px" s:extent="1px 1px"/></layout></head>
            <body region="a">{content}</body></tt>"#
        )
    }

    #[test]
    fn imsc_preserves_concurrent_regions_and_releases_expired_ones() {
        let image = r#"m:backgroundImage="urn:mpeg:14496-30:subs:1""#;
        let xml = image_document(&format!(
            r#"
            <div {image} dur="0s"/><div {image} dur="2s"/><div {image} dur="1s"/>
            <div {image} region="b" begin="1s" end="3s"/><div {image} begin="2s" end="4s"/>"#
        ));
        let png = crate::base64::decode(super::RED.as_bytes()).unwrap();
        let cues = super::with_images(&xml, 5., &[&png]).unwrap();
        let intervals: Vec<_> = cues
            .iter()
            .map(|cue| (cue.start, cue.end, cue.picture.as_ref().unwrap().place.left))
            .collect();
        assert_eq!(intervals, [(0., 2., 0.), (1., 3., 0.5), (2., 4., 0.)]);
    }

    #[test]
    fn imsc_repeated_references_cannot_exhaust_memory_or_time() {
        let image = r#"m:backgroundImage="urn:mpeg:14496-30:subs:1""#;
        let xml = image_document(&format!("<div {image}/>").repeat(9));
        let damaged = vec![0; super::MAX_BYTES / 2];
        assert!(super::with_images(&xml, 1., &[&damaged]).is_none());
        let parts: String = (0..2048)
            .map(|i| format!(r#"<div {image} begin="{i}s" dur="1s"/>"#))
            .collect();
        let png = crate::base64::decode(super::RED.as_bytes()).unwrap();
        assert!(super::with_images(&image_document(&parts), 2048., &[&png]).is_none());
    }

    #[test]
    fn readings_and_colors_follow_timed_spans() {
        let xml = r##"<tt xmlns:s="http://www.w3.org/ns/ttml#styling">
        <head><styling><style xml:id="reading" s:ruby="text" s:color="#ffff00"/></styling></head>
        <body><p dur="2s" s:color="cyan">🌅<span s:ruby="container"><span s:ruby="base">漢字</span><span style="reading" begin="1s">かんじ</span><span style="reading"></span></span><span s:fontStyle="italic">です</span></p></body></tt>"##;
        let cues = parse(xml).unwrap();
        assert_eq!(cues[0].text, "🌅漢字です");
        assert_eq!(cues[1].text, "🌅漢字(かんじ)です");
        let runs = &cues[1].styles;
        assert_eq!(runs[0].color, Some(0x00ffff));
        assert!(runs.iter().any(|r| r.color == Some(0xffff00)));
        assert_eq!(
            (runs.last().unwrap().start, runs.last().unwrap().flags),
            (9, 2)
        );
    }

    #[test]
    fn archived_dfxp_uses_its_own_style_and_parameter_namespaces() {
        for version in ["04", "10"] {
            for suffix in ["", "#"] {
                let base = format!("http://www.w3.org/2006/{version}/ttaf1");
                let xml = format!(
                    r#"<tt xmlns="{base}{suffix}" xmlns:s="{base}#style" xmlns:p="{base}#parameter" p:frameRate="25">
                <head><layout><region xml:id="t" s:origin="0% 0%" s:extent="50% 20%"/></layout></head>
                <body><p dur="25f" region="t" s:fontWeight="bold" s:fontStyle="italic">Old</p></body></tt>"#
                );
                let cues = parse(&xml).unwrap();
                assert_eq!(cues[0].end, 1.);
                assert_eq!(cues[0].styles[0].flags, 3);
                assert_eq!(cues[0].placement.unwrap().size, Some(0.5));
            }
        }
    }

    #[test]
    fn smpte_counts_picture_numbers_and_refuses_discontinuities() {
        let doc = |args: &str, start: &str| {
            parse(&format!(
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:p="http://www.w3.org/ns/ttml#parameter" p:timeBase="smpte" {args}><body><p begin="{start}" dur="1f">A</p></body></tt>"#
            ))
        };
        let pal = r#"p:frameRate="25" p:dropMode="nonDrop""#;
        assert_eq!(doc(pal, "00:00:01:05").unwrap()[0].start, 1.2);
        let ntsc = r#"p:frameRate="30" p:frameRateMultiplier="1000 1001" p:dropMode="dropNTSC""#;
        assert!((doc(ntsc, "01:00:00:00").unwrap()[0].start - 3599.9964).abs() < 1e-6);
        assert!(doc(ntsc, "00:01:00:01").is_none());
        assert!(doc(ntsc, "00:10:00:00").is_some());
        assert!(doc(r#"p:markerMode="discontinuous""#, "00:00:01:05").is_none());
    }

    #[test]
    fn large_tick_counts_retain_fractional_precision() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:tickRate="27000000">
          <body><p begin="97200000000.5t" dur="27000000t">After an hour</p></body></tt>"#;
        let cues = parse(xml).unwrap();
        assert!((cues[0].start - (3600. + 0.5 / 27_000_000.)).abs() < 1e-12);
        assert!((cues[0].end - cues[0].start - 1.).abs() < 1e-12);
        assert!(parse(&xml.replace("97200000000.5t", "18446744073709551615.9t")).is_none());
    }

    #[test]
    fn reject_invalid_frame_clocks_rates_and_overflow() {
        let make = |params, time| {
            format!(
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" {params}>
          <body><p dur="{time}">X</p></body></tt>"#
            )
        };
        for params in [
            r#"ttp:tickRate="0""#,
            r#"ttp:frameRate="0""#,
            r#"ttp:frameRateMultiplier="1 0""#,
            r#"ttp:frameRateMultiplier="2 3 4""#,
            r#"ttp:subFrameRate="0""#,
            r#"ttp:dropMode="dropNTSC""#,
            r#"ttp:frameRate="4294967295" ttp:tickRate="4294967295" ttp:subFrameRate="2""#,
        ] {
            assert!(parse(&make(params, "1f")).is_none(), "{params}");
        }
        for time in [
            "00:00:00:25",
            "00:00:00:03.2",
            "00:00:00:1",
            "00:00:00.1:12",
            "00:00:00:02.",
            "9999999999999999t",
            "0.1💥",
            "",
        ] {
            assert!(
                parse(&make(r#"ttp:frameRate="25" ttp:subFrameRate="2""#, time)).is_none(),
                "{time}"
            );
        }
    }

    #[test]
    fn unsupported_timing_and_markup_fail_without_fallback() {
        for value in [
            "NaNs",
            "1e10s",
            "-1s",
            "1.s",
            ".5s",
            "0.0000001ms",
            "1:03:00",
            "00:60:00",
            "00:00:60",
            "00:00:02:12",
            "1t",
            "1f",
            "99999999999999999999h",
        ] {
            assert!(
                parse(&format!(
                    r#"<tt><body><p dur="1s">OK</p><p dur="{value}">Wrong</p></body></tt>"#
                ))
                .is_none(),
                "{value}"
            );
        }
        for invalid in [
            r#"<!DOCTYPE tt><tt><body><p dur="1s">A</p></body></tt>"#,
            r#"<tt xmlns="other"><body><p dur="1s">A</p></body></tt>"#,
            r#"<tt><body><p begin="2s" end="1s">A</p></body></tt>"#,
            r#"<tt><body><p begin="2s">A</p></body></tt>"#,
            r#"<tt><body timeContainer="seq"><p dur="1s">A</p></body></tt>"#,
            r#"<tt xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:timeBase="smpte"><body><p dur="1s">A</p></body></tt>"#,
            r#"<tt><body><p dur="1s"><script>text</script></p></body></tt>"#,
            r#"<tt><body><p dur="1s"><span xmlns="other">A</span></p></body></tt>"#,
            r#"<tt><body><p dur="1s">A</p></body>"#,
            "<tt>\n00:00.000 --> 00:01.000\nx\n</tt>",
        ] {
            assert!(parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn bound_depth_cue_count_size_and_expansion() {
        let script = |inner: String| format!(r#"<tt><body><p dur="60s">{inner}</p></body></tt>"#);
        assert!(parse(&script("a".repeat(MAX_CUE_BYTES))).is_some());
        assert!(parse(&script("a".repeat(MAX_CUE_BYTES + 1))).is_none());
        assert!(parse(&script("<span>".repeat(40) + "A" + &"</span>".repeat(40))).is_none());
        let cues = r#"<p dur="1s">X</p>"#.repeat(MAX_CUES + 1);
        assert!(parse(&format!("<tt><body>{cues}</body></tt>")).is_none());
        let spans = (1..=70)
            .map(|i| format!(r#"<span begin="{i}ms">a</span>"#))
            .collect::<String>();
        assert!(parse(&script(spans)).is_none());
    }
}
