//! TTML2 §10.4.4.2. Resolve local references once, in declaration order.
//! Only bounded placement and known decorations can reach the renderer.
use super::{
    Context,
    layout::{Block, Grid, Layout},
    styling,
};
use crate::captions::Placement;
use crate::map::Map;
use roxmltree::Node;

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const MAX_STYLES: usize = 256;
const MAX_REFERENCES: usize = 32;

#[derive(Clone, Copy, PartialEq)]
enum Ruby {
    Text,
    Delimiter,
    Other,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Properties {
    pub(super) layout: Layout,
    color: Option<u32>,
    ruby: Option<Ruby>,
    hidden: Option<bool>,
    invisible: Option<bool>,
    bold: Option<bool>,
    italic: Option<bool>,
    decoration: Option<(u8, u8)>,
}

impl Properties {
    fn merge(&mut self, other: Self) {
        self.layout.merge(other.layout);
        self.color = other.color.or(self.color);
        self.ruby = other.ruby.or(self.ruby);
        self.hidden = other.hidden.or(self.hidden);
        self.invisible = other.invisible.or(self.invisible);
        self.bold = other.bold.or(self.bold);
        self.italic = other.italic.or(self.italic);
        self.decoration = other.decoration.or(self.decoration);
    }

    fn inline(&mut self, node: Node<'_, '_>, grid: Grid) {
        for a in node.attributes().filter(|a| styling(a.namespace())) {
            match (a.name(), a.value()) {
                ("color", value) => {
                    self.color = crate::captions::markup::color(value).or(self.color)
                }
                ("ruby", value) => {
                    self.ruby = Some(match value {
                        "text" => Ruby::Text,
                        "delimiter" => Ruby::Delimiter,
                        _ => Ruby::Other,
                    })
                }
                ("display", "none") => self.hidden = Some(true),
                ("visibility", "hidden") => self.invisible = Some(true),
                ("visibility", "visible") => self.invisible = Some(false),
                ("display", "auto") => self.hidden = Some(false),
                ("fontWeight", "bold") => self.bold = Some(true),
                ("fontWeight", "normal") => self.bold = Some(false),
                ("fontStyle", "italic" | "oblique") => self.italic = Some(true),
                ("fontStyle", "normal") => self.italic = Some(false),
                ("textDecoration", value) => {
                    let (mut mask, mut flags) = (0, 0);
                    for word in value.split_ascii_whitespace() {
                        let (bits, enabled) = match word {
                            "none" => (12, false),
                            "underline" => (4, true),
                            "noUnderline" => (4, false),
                            "lineThrough" => (8, true),
                            "noLineThrough" => (8, false),
                            _ => continue,
                        };
                        mask |= bits;
                        flags = if enabled { flags | bits } else { flags & !bits };
                    }
                    if mask != 0 {
                        self.decoration = Some((mask, flags));
                    }
                }
                (name, value) => self.layout.set(name, value, grid),
            }
        }
    }

    pub(super) fn changes_text(self) -> bool {
        self.hidden.is_some()
            || self.invisible.is_some()
            || self.bold.is_some()
            || self.italic.is_some()
            || self.color.is_some()
            || self.decoration.is_some()
            || self.layout.align.is_some()
    }

    pub(super) fn paint(self, scope: &mut Context) {
        scope.flags = self.apply(scope.flags);
        scope.hidden |= self.hidden.unwrap_or(false);
        scope.invisible = self.invisible.unwrap_or(scope.invisible);
        scope.color = self.color.or(scope.color);
    }

    fn apply(self, mut flags: u8) -> u8 {
        for (value, bit) in [(self.bold, 1), (self.italic, 2)] {
            if let Some(enabled) = value {
                flags = if enabled { flags | bit } else { flags & !bit };
            }
        }
        let (mask, set) = self.decoration.unwrap_or_default();
        (flags & !mask) | set
    }
}

struct Region {
    layout: Layout,
    start: u128,
    end: Option<u128>,
}

#[derive(Default)]
pub(super) struct Styles {
    named: Map<String, (Properties, usize)>,
    regions: Map<String, u8>,
    layouts: Vec<Region>,
    grid: Grid,
}

fn specified(
    node: Node<'_, '_>,
    grid: Grid,
    mut lookup: impl FnMut(&str) -> Option<Properties>,
) -> Option<Properties> {
    let mut result = Properties::default();
    if let Some(names) = node.attribute("style") {
        for (i, name) in names.split_ascii_whitespace().enumerate() {
            if i >= MAX_REFERENCES || name.len() > 128 {
                return None;
            }
            result.merge(lookup(name)?);
        }
    }
    result.inline(node, grid);
    Some(result)
}

impl Styles {
    pub(super) fn read(root: Node<'_, '_>, clock: Context) -> Option<Self> {
        let tag = |n: &Node<'_, '_>, name: &str| {
            n.tag_name().namespace() == root.tag_name().namespace() && n.has_tag_name(name)
        };
        let mut pending = Map::new();
        for head in root.children().filter(|n| tag(n, "head")) {
            for table in head.children().filter(|n| tag(n, "styling")) {
                for node in table.children().filter(|n| tag(n, "style")) {
                    let name = node.attribute((XML, "id"))?;
                    if name.is_empty()
                        || name.len() > 128
                        || name.chars().any(char::is_whitespace)
                        || pending.len() >= MAX_STYLES
                        || node.has_attribute("condition")
                        || pending.insert(name, node).is_some()
                    {
                        return None;
                    }
                }
            }
        }
        let mut result = Self {
            grid: Grid::read(root),
            ..Self::default()
        };
        while let Some((&name, _)) = pending.first() {
            result.resolve(name, &mut pending, 0)?;
        }
        for head in root.children().filter(|n| tag(n, "head")) {
            let header = clock.timed(head)?;
            for table in head.children().filter(|n| tag(n, "layout")) {
                let parent = header.timed(table)?;
                for node in table.children().filter(|n| tag(n, "region")) {
                    let Some(name) = node.attribute((XML, "id")) else {
                        continue;
                    };
                    if name.is_empty()
                        || name.len() > 128
                        || name.chars().any(char::is_whitespace)
                        || result.layouts.len() >= 128
                        || result.named.contains_key(name)
                        || result
                            .regions
                            .insert(name.to_owned(), result.layouts.len() as u8)
                            .is_some()
                    {
                        return None;
                    }
                    let properties = result.properties(node)?;
                    let timing = parent.timed(node)?;
                    result.layouts.push(Region {
                        layout: properties.layout,
                        start: timing.start,
                        end: timing.end,
                    });
                }
            }
        }
        Some(result)
    }

    fn resolve(
        &mut self,
        name: &str,
        pending: &mut Map<&str, Node<'_, '_>>,
        depth: usize,
    ) -> Option<(Properties, usize)> {
        if let Some(value) = self.named.get(name) {
            return Some(*value);
        }
        if depth >= MAX_REFERENCES {
            return None;
        }
        // Removing before recursion makes a cycle indistinguishable from
        // a missing definition. Neither can expand into unbounded work.
        let node = pending.remove(name)?;
        let mut height = 1;
        let value = specified(node, self.grid, |id| {
            let (style, levels) = self.resolve(id, pending, depth + 1)?;
            height = height.max(levels + 1);
            Some(style)
        })?;
        // Apply the same chain limit even if an ancestor was cached first.
        if height > MAX_REFERENCES {
            return None;
        }
        self.named.insert(name.to_owned(), (value, height));
        Some((value, height))
    }

    pub(super) fn properties(&self, node: Node<'_, '_>) -> Option<Properties> {
        specified(node, self.grid, |name| self.named.get(name).map(|v| v.0))
    }

    pub(super) fn apply(&self, node: Node<'_, '_>, scope: &mut Context) -> Option<()> {
        let props = self.properties(node)?;
        props.paint(scope);
        if let Some(ruby) = props.ruby {
            scope.reading = (ruby == Ruby::Text).then(|| node.id());
            scope.delimiter = ruby == Ruby::Delimiter;
        }
        scope.block.align = props.layout.align.or(scope.block.align);
        if let Some(name) = node.attribute("region") {
            scope.block.region = self.regions.get(name).copied();
        }
        Some(())
    }

    fn region(&self, block: Block) -> Option<&Region> {
        self.layouts.get(usize::from(block.region?))
    }

    // Region activation gates the result. Cue offsets still use the body clock.
    pub(super) fn clip(&self, scope: &mut Context) {
        if let Some(region) = self.region(scope.block) {
            scope.clip(region.start, region.end);
        }
    }

    pub(super) fn place(&self, block: Block) -> Option<crate::captions::Place> {
        self.region(block)?.layout.place()
    }

    pub(super) fn placement(&self, block: Block) -> Option<Placement> {
        self.region(block)?.layout.placement(block)
    }
}

#[cfg(test)]
mod tests {
    use crate::captions::parse;

    fn document(styles: &str, content: &str) -> String {
        format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
           <head><styling>{styles}</styling></head><body dur="1s"><p>{content}</p></body></tt>"#
        )
    }

    #[test]
    fn chains_and_inline_resets_preserve_utf16_boundaries() {
        let xml = document(
            r#"
             <style xml:id="a" style="b" s:fontWeight="bold"/>
             <style xml:id="b" s:fontStyle="italic" s:textDecoration="underline lineThrough"/>
             <style xml:id="c" s:fontWeight="normal"/>"#,
            r#"<span style="a">🌊<span s:textDecoration="noUnderline">B</span></span><span style="a c" s:fontStyle="normal">C</span><span style="c a" s:textDecoration="none">D</span>"#,
        );
        let cues = parse(&xml).unwrap();
        assert_eq!(cues[0].text, "🌊BCD");
        let runs: Vec<_> = cues[0]
            .styles
            .iter()
            .map(|r| (r.start, r.end, r.flags))
            .collect();
        assert_eq!(runs, [(0, 2, 15), (2, 3, 11), (3, 4, 12), (4, 5, 3)]);
    }

    #[test]
    fn reject_missing_duplicate_and_cyclic_styles() {
        for styles in [
            "",
            r#"<style xml:id="a" style="missing"/>"#,
            r#"<style xml:id="a"/><style xml:id="a"/>"#,
            r#"<style xml:id="a" style="a"/>"#,
            r#"<style xml:id="a" style="b"/><style xml:id="b" style="a"/>"#,
            r#"<style xmlns="foreign" xml:id="a"/>"#,
        ] {
            assert!(parse(&document(styles, r#"<span style="a">A</span>"#)).is_none());
        }
    }

    #[test]
    fn cap_chains_and_fanout_without_expanding_reference_paths() {
        let mut declarations = r#"<style xml:id="s0" s:fontStyle="italic"/>"#.to_string();
        for n in 1..=32 {
            let prev = n - 1;
            declarations.push_str(&format!(
                r#"<style xml:id="s{n}" style="s{prev} s0 s{prev}"/>"#
            ));
            let xml = document(&declarations, &format!(r#"<span style="s{n}">Y</span>"#));
            assert_eq!(parse(&xml).is_some(), n < 32);
        }
        let many = (0..257)
            .map(|n| format!(r#"<style xml:id="x{n}"/>"#))
            .collect::<String>();
        assert!(parse(&document(&many, "A")).is_none());
        let refs = "x y ".repeat(17);
        let xml = document(
            r#"<style xml:id="x"/><style xml:id="y"/>"#,
            &format!(r#"<span style="{refs}">A</span>"#),
        );
        assert!(parse(&xml).is_none());
    }
}
