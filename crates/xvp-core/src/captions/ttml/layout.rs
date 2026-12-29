//! Horizontal text regions use fractions of the root container.
//! Unsupported geometry keeps the text in the ordinary dialogue stack.
use crate::captions::{Direction, Place, Placement, percentage};

#[derive(Clone, Copy, Default)]
pub(super) struct Block {
    pub region: Option<u8>,
    pub align: Option<Align>,
}

#[derive(Clone, Copy)]
pub(super) enum Align {
    Left,
    Right,
    Center,
    Start,
    End,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Layout {
    origin: Option<[f64; 2]>,
    extent: Option<[f64; 2]>,
    anchor: Option<f64>,
    horizontal: Option<bool>,
    pub align: Option<Align>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Grid {
    pixels: Option<[f64; 2]>,
    cells: Option<[f64; 2]>,
}

fn pair(value: &str, parse: impl Fn(&str, usize) -> Option<f64>) -> Option<[f64; 2]> {
    let mut parts = value.split_ascii_whitespace();
    let x = parse(parts.next()?, 0)?;
    let y = parse(parts.next()?, 1)?;
    parts.next().is_none().then_some([x, y])
}

fn length(value: &str) -> Option<f64> {
    if !value.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}

impl Grid {
    pub fn read(root: roxmltree::Node<'_, '_>) -> Self {
        let pixels = root
            .attributes()
            .find(|a| a.name() == "extent" && super::styling(a.namespace()))
            .and_then(|a| {
                pair(a.value(), |v, _| {
                    length(v.strip_suffix("px")?).filter(|n| *n > 0.)
                })
            });
        let cells = pair(
            super::parameter(root, "cellResolution").unwrap_or("32 15"),
            |v, _| v.parse::<u32>().ok().filter(|n| *n > 0).map(f64::from),
        );
        Self { pixels, cells }
    }

    fn pair(self, value: &str) -> Option<[f64; 2]> {
        pair(value, |v, axis| {
            if let Some(px) = v.strip_suffix("px") {
                return Some(length(px)? / self.pixels?[axis]);
            }
            if let Some(cells) = v.strip_suffix('c') {
                return Some(length(cells)? / self.cells?[axis]);
            }
            let (n, None) = percentage(v)? else {
                return None;
            };
            Some(n)
        })
    }
}

impl Layout {
    pub fn merge(&mut self, other: Self) {
        self.origin = other.origin.or(self.origin);
        self.extent = other.extent.or(self.extent);
        self.anchor = other.anchor.or(self.anchor);
        self.horizontal = other.horizontal.or(self.horizontal);
        self.align = other.align.or(self.align);
    }

    pub fn set(&mut self, name: &str, value: &str, grid: Grid) {
        match name {
            "origin" => self.origin = Some(grid.pair(value).unwrap_or([-1.; 2])),
            "extent" => self.extent = Some(grid.pair(value).unwrap_or_default()),
            "displayAlign" => {
                self.anchor = Some(match value {
                    "before" => 0.,
                    "center" => 0.5,
                    "after" => 1.,
                    _ => -1.,
                })
            }
            "writingMode" => self.horizontal = Some(matches!(value, "lrtb" | "lr" | "rltb" | "rl")),
            "textAlign" => {
                self.align = Some(match value {
                    "left" => Align::Left,
                    "right" => Align::Right,
                    "center" => Align::Center,
                    "start" => Align::Start,
                    "end" => Align::End,
                    _ => return,
                })
            }
            _ => {}
        }
    }

    pub fn place(self) -> Option<Place> {
        let [left, top] = self.origin?;
        let [width, height] = self.extent?;
        if left < 0.
            || top < 0.
            || width <= 0.
            || height <= 0.
            || left + width > 1.
            || top + height > 1.
        {
            return None;
        }
        Some(Place {
            left,
            top,
            width,
            height,
        })
    }

    pub fn placement(self, block: Block) -> Option<Placement> {
        let Place {
            left: x,
            top,
            width,
            height,
        } = self.place()?;
        let anchor_y = self.anchor.unwrap_or_default();
        if self.horizontal == Some(false) || anchor_y < 0. {
            return None;
        }
        let (align, physical) = match block.align.or(self.align).unwrap_or(Align::Start) {
            Align::Left => (0., true),
            Align::Right => (1., true),
            Align::Center => (0.5, false),
            Align::Start => (0., false),
            Align::End => (1., false),
        };
        Some(Placement {
            x,
            y: top + height * anchor_y,
            anchor_x: 0.,
            anchor_y,
            size: Some(width),
            align,
            physical,
            logical_anchor: false,
            direction: Direction::Horizontal,
            line: None,
            region: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::captions::{Cue, parse};

    fn document(regions: &str, body: &str) -> Option<Vec<Cue>> {
        parse(&format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling">
          <head><styling>
            <style xml:id="box" s:origin="10% 12.5%" s:extent="70% 25%" s:textAlign="right"/>
            <style xml:id="middle" style="box" s:displayAlign="center"/>
          </styling><layout>{regions}</layout></head>
          <body region="a" dur="1s">{body}</body></tt>"#
        ))
    }

    #[test]
    fn region_and_alignment_inherit_independently_across_timed_spans() {
        let cues = document(
            r#"<region xml:id="a" style="box"/><region xml:id="b" style="middle"/>
               <region xml:id="c" style="middle" s:displayAlign="after"/>"#,
            r#"<p>A</p><div region="b" s:textAlign="end">
            <p>B<span begin="0.5s">2</span></p>
            <p region="c" s:textAlign="center">C</p></div><p>D</p>"#,
        )
        .unwrap();
        let at = |text| {
            cues.iter()
                .find(|c| c.text == text)
                .unwrap()
                .placement
                .unwrap()
        };
        let a = at("A");
        assert_eq!((a.x, a.y, a.size, a.anchor_y), (0.1, 0.125, Some(0.7), 0.));
        assert_eq!((a.align, a.physical), (1., true));
        assert_eq!(a, at("D"));
        let b = at("B");
        assert_eq!(
            (b.y, b.anchor_y, b.align, b.physical),
            (0.25, 0.5, 1., false)
        );
        assert_eq!(b, at("B2"));
        let c = at("C");
        assert_eq!((c.y, c.anchor_y, c.align), (0.375, 1., 0.5));
    }

    #[test]
    fn regions_can_mix_pixels_cells_and_percentages() {
        for (root, origin, extent) in [
            (r#"s:extent="1920px 1080px""#, "192px 108px", "1536px 20%"),
            (r#"p:cellResolution="20 10""#, "2c 1c", "80% 2c"),
        ] {
            let xml = format!(
                r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" xmlns:p="http://www.w3.org/ns/ttml#parameter" {root}>
            <head><layout><region xml:id="a" s:origin="{origin}" s:extent="{extent}"/></layout></head>
            <body><p region="a" dur="1s">Top</p></body></tt>"#
            );
            let cues = parse(&xml).unwrap();
            let at = cues[0].placement.unwrap();
            assert_eq!((at.x, at.y, at.size), (0.1, 0.1, Some(0.8)));
        }
        let cues = document(
            r#"<region xml:id="a" s:origin="2c 1c" s:extent="28c 3c"/>"#,
            "<p>A</p>",
        )
        .unwrap();
        assert_eq!(cues[0].placement.unwrap().size, Some(0.875));
    }

    #[test]
    fn unsupported_geometry_does_not_hide_dialogue_or_restore_overridden_geometry() {
        for property in [
            r#"s:origin="1e3c 10%""#,
            r#"s:origin="5px 10px""#,
            r#"s:origin="5%,end 10%""#,
            r#"s:origin="90% 50%""#,
            r#"s:origin="NaN% 10%""#,
            r#"s:extent="10% 0%""#,
            r#"s:extent="10% 25% 1%""#,
            r#"s:writingMode="tbrl""#,
            r#"s:displayAlign="justify""#,
        ] {
            let region = format!(r#"<region xml:id="a" style="box" {property}/>"#);
            let cues = document(&region, "<p>Visible</p>").unwrap();
            assert_eq!(cues[0].text, "Visible");
            assert!(cues[0].placement.is_none(), "{property}");
        }
        let cues = document(
            r#"<region xml:id="a" style="box"/>"#,
            r#"<p region="other">A</p>"#,
        )
        .unwrap();
        assert!(cues[0].placement.is_none());
    }

    #[test]
    fn region_table_is_bounded_and_unambiguous() {
        let mut table = (0..128)
            .map(|i| format!(r#"<region xml:id="a{i}" style="box"/>"#))
            .collect::<String>();
        assert!(
            document(&table, r#"<p region="a127">A</p>"#).unwrap()[0]
                .placement
                .is_some()
        );
        table.push_str(r#"<region xml:id="extra"/>"#);
        assert!(document(&table, "<p>A</p>").is_none());
        for invalid in [
            r#"<region xml:id="a"/><region xml:id="a"/>"#,
            r#"<region xml:id="box"/>"#,
            r#"<region xml:id="a" style="oops"/>"#,
        ] {
            assert!(document(invalid, "<p>A</p>").is_none());
        }
    }
}
