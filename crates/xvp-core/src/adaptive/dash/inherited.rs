//! A single XML node may feed every representation, including failed optional
//! ones. Cache only document-local work. URL resolution, range eligibility and
//! the retained manifest budget still depend on the individual representation.

use super::{MAX_SEGMENTS, Node, Resource, Result, range};
use crate::map::Map;
use std::borrow::Cow;

#[derive(Default)]
pub(super) struct Inherited<'a, 'input> {
    trimmed: Map<usize, &'a str>,
    children: Map<(usize, &'static str), Option<Node<'a, 'input>>>,
    lists: Map<usize, Result<Addresses>>,
    timelines: Map<usize, usize>,
    rescanned: usize,
}

impl<'a, 'input> Inherited<'a, 'input> {
    pub(super) fn trimmed(&mut self, node: Node<'a, 'input>) -> Option<&'a str> {
        let value = node.text()?;
        if value.len() <= 256 {
            return Some(value.trim());
        }
        Some(
            *self
                .trimmed
                .or_insert_with(node.id().get_usize(), || value.trim()),
        )
    }

    pub(super) fn child(
        &mut self,
        node: Node<'a, 'input>,
        tag: &'static str,
    ) -> Option<Node<'a, 'input>> {
        // Avoid allocating cache entries for short, common lookups. Cache
        // misses too: a missing Initialization can follow thousands of URLs.
        let mut children = node.children();
        for _ in 0..4 {
            let child = children.next()?;
            if child.has_tag_name(tag) {
                return Some(child);
            }
        }
        *self
            .children
            .or_insert_with((node.id().get_usize(), tag), || {
                children.find(|n| n.has_tag_name(tag))
            })
    }

    pub(super) fn addresses(&mut self, node: Node, shared: bool) -> Result<Cow<'_, Addresses>> {
        if !shared || !node.has_children() {
            return Addresses::parse(node).map(Cow::Owned);
        }
        self.lists
            .or_insert_with(node.id().get_usize(), || Addresses::parse(node))
            .as_ref()
            .map(Cow::Borrowed)
            .map_err(|&err| err)
    }

    // Unlike URLs, open repeats depend on the effective timescale and period.
    // Always allow the first visit to a distinct timeline. Bound extra work
    // from retries, even when a failed text rendition refunds its budget.
    pub(super) fn text_timeline(&mut self, node: Node) -> Result<()> {
        let id = node.id().get_usize();
        let Some(&rows) = self.timelines.get(&id) else {
            self.timelines.insert(id, node.children().count());
            return Ok(());
        };
        // Count XML children, including whitespace and comments around S rows.
        if rows > 4 * MAX_SEGMENTS - self.rescanned {
            return Err("Too many repeated DASH text timeline entries.");
        }
        self.rescanned += rows;
        Ok(())
    }
}

#[derive(Clone, Default)]
pub(super) struct Addresses {
    pub(super) urls: Vec<Resource>,
    pub(super) bytes: usize,
    pub(super) needs_file: bool,
}

impl Addresses {
    fn parse(node: Node) -> Result<Self> {
        let mut list = Self::default();
        for url in node.children().filter(|c| c.has_tag_name("SegmentURL")) {
            if list.urls.len() >= MAX_SEGMENTS {
                return Err("Too many DASH segments.");
            }
            let media = url.attribute("media");
            let byte_range = url.attribute("mediaRange");
            list.needs_file |= media.is_none();
            let resource = Resource::new(
                media
                    .or_else(|| byte_range.map(|_| "#"))
                    .ok_or("Missing DASH media reference.")?,
                byte_range.map(range).transpose()?,
            )?;
            list.bytes += resource.path.len();
            list.urls.push(resource);
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    #[test]
    fn repeated_timeline_scans_stop_without_starving_a_distinct_timeline() {
        let rows = r#"<S d="1"/>"#.repeat(8_000);
        let xml =
            format!("<root><SegmentTimeline>{rows}</SegmentTimeline><SegmentTimeline/></root>");
        let doc = Document::parse(&xml).unwrap();
        let root = doc.root_element();
        let mut shared = Inherited::default();
        let first = root.first_child().unwrap();
        shared.text_timeline(first).unwrap();
        assert!((0..256).any(|_| shared.text_timeline(first).is_err()));
        shared.text_timeline(root.last_child().unwrap()).unwrap();
    }
}
