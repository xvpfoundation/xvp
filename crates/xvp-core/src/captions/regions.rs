//! WebVTT region blocks are local to one script. Keep identifiers borrowed
//! while parsing and send only numeric geometry to the renderer.

use super::{Direction, Placement, percentage};
use crate::map::Map;

const MAX_REGIONS: usize = 128;

/// The fixed line box shared by cues in a WebVTT region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// Script-local identity. Distinct regions can have identical anchors.
    pub index: u8,
    /// Number of displayed lines, capped at 32.
    pub lines: u8,
    /// Clip older lines at the top when the box fills.
    pub scroll_up: bool,
}

#[derive(Default)]
pub(super) struct Regions<'a>(Map<&'a str, Placement>);

fn fraction(value: &str) -> Option<f64> {
    let (n, tail) = percentage(value)?;
    tail.is_none().then_some(n)
}

fn point(value: &str) -> Option<(f64, f64)> {
    let (x, y) = value.split_once(',')?;
    Some((fraction(x)?, fraction(y)?))
}

impl<'a> Regions<'a> {
    pub fn read(&mut self, lines: impl Iterator<Item = &'a str>) {
        let mut id = "";
        let mut width = 1.;
        let mut anchor = (0., 1.);
        let mut viewport = (0., 1.);
        let mut count = 3;
        let mut scroll_up = false;
        for line in lines {
            let Some((key, value)) = line.trim().split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key {
                "id" if value.len() <= 128 && !value.contains(char::is_whitespace) => id = value,
                "width" => {
                    if let Some(n) = fraction(value).filter(|n| *n > 0.) {
                        width = n;
                    }
                }
                "lines" => {
                    if let Ok(n) = value.parse::<u32>()
                        && n != 0
                    {
                        count = n.min(32) as u8;
                    }
                }
                "regionanchor" => anchor = point(value).unwrap_or(anchor),
                "viewportanchor" => viewport = point(value).unwrap_or(viewport),
                "scroll" => scroll_up = value == "up",
                _ => {}
            }
        }
        if id.is_empty() || self.0.len() >= MAX_REGIONS {
            return;
        }
        let index = self.0.len() as u8;
        self.0.or_insert_with(id, || Placement {
            x: viewport.0,
            y: viewport.1,
            anchor_x: anchor.0,
            anchor_y: anchor.1,
            line: None,
            size: Some(width),
            align: 0.5,
            physical: false,
            logical_anchor: false,
            direction: Direction::Horizontal,
            region: Some(Region {
                index,
                lines: count,
                scroll_up,
            }),
        });
    }

    pub fn get(&self, id: &str) -> Option<Placement> {
        self.0.get(id).copied()
    }
}

#[cfg(test)]
mod tests {
    use crate::captions::parse;

    #[test]
    fn regions_preserve_both_anchors_and_group_related_cues() {
        let cues = parse("WEBVTT\n\nREGION\nid:zone\nregionanchor:50%,100%\nviewportanchor:40%,80%\nwidth:60%\nlines:2\nscroll:up\n\n00:00.000 --> 00:01.000 region:zone align:start\nA\n\n00:00.500 --> 00:02.000 region:zone\nB").unwrap();
        let p = cues[0].placement.unwrap();
        assert_eq!((p.x, p.y, p.anchor_x, p.anchor_y), (0.4, 0.8, 0.5, 1.));
        assert_eq!(p.size, Some(0.6));
        assert_eq!(p.align, 0.);
        let region = p.region.unwrap();
        assert_eq!(region.lines, 2);
        assert!(region.scroll_up);
        assert_eq!(cues[1].placement.unwrap().region, Some(region));
    }

    #[test]
    fn invalid_geometry_uses_defaults_and_explicit_cues_leave_the_region() {
        let header =
            "WEBVTT\n\nREGION\nid:zone\nlines:500\nviewportanchor:NaN%,10%\nwidth:110%\n\n";
        let timed = |settings| {
            parse(&format!("{header}00:00.000 --> 00:01.000 {settings}\nA")).unwrap()[0].placement
        };
        let p = timed("region:zone").unwrap();
        assert_eq!((p.x, p.y, p.size), (0., 1., Some(1.)));
        assert_eq!(p.region.unwrap().lines, 32);
        for settings in [
            "region:missing",
            "region:zone line:0",
            "line:20% region:zone",
            "region:zone vertical:rl",
            "region:zone size:80%",
        ] {
            assert!(timed(settings).and_then(|p| p.region).is_none());
        }
    }
}
