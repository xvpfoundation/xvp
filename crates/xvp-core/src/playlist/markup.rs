//! Playlists written as markup, by many players and web pages.
use crate::tags::{Token, Tokens, attribute, decode};

use super::{Entry, Invalid, MAX_ENTRIES, Playlist, TITLE_CHARS};

/// Where a format keeps its items, their names and their addresses.
struct Shape {
    /// The element that groups one item, or none if a tag alone is an item.
    item: &'static [&'static str],
    /// Elements whose text is the title.
    title: &'static str,
    /// Elements whose text is the address.
    location: &'static str,
    /// Elements and attributes that hold the address.
    links: &'static [(&'static str, &'static str)],
}

fn shape(root: &str) -> Option<Shape> {
    Some(match root {
        "asx" => Shape {
            item: &["entry"],
            title: "title",
            location: "",
            links: &[("ref", "href"), ("entryref", "href")],
        },
        "playlist" => Shape {
            item: &["track"],
            title: "title",
            location: "location",
            links: &[],
        },
        // Windows Media Player and SMIL presentations.
        "smil" => Shape {
            item: &[],
            title: "",
            location: "",
            links: &[
                ("media", "src"),
                ("audio", "src"),
                ("video", "src"),
                ("ref", "src"),
            ],
        },
        "winampxml" => Shape {
            item: &["entry"],
            title: "name",
            location: "",
            links: &[("entry", "playstring")],
        },
        // A podcast, or an Atom feed with enclosures.
        "rss" | "rdf" | "feed" => Shape {
            item: &["item", "entry"],
            title: "title",
            location: "",
            links: &[("enclosure", "url"), ("content", "url"), ("link", "href")],
        },
        "embed" => Shape {
            item: &[],
            title: "",
            location: "",
            links: &[("embed", "src")],
        },
        _ => return None,
    })
}

#[derive(Default)]
struct List {
    entries: Vec<Entry>,
}

impl List {
    fn push(&mut self, reference: &str, title: &str) -> Result<(), Invalid> {
        let reference = reference.trim();
        // Winamp marks its addresses with the kind of source.
        let reference = match reference.split_once(':') {
            Some((kind, rest)) if kind.eq_ignore_ascii_case("file") && rest.contains("://") => rest,
            _ => reference,
        };
        if reference.is_empty() || reference.contains(['\0', '\n', '\r']) {
            return Ok(());
        }
        if self.entries.len() == MAX_ENTRIES {
            return Err(Invalid::Entries);
        }
        let words = title.split_whitespace().collect::<Vec<_>>().join(" ");
        self.entries.push(Entry {
            reference: reference.to_owned(),
            title: words.chars().take(TITLE_CHARS).collect(),
        });
        Ok(())
    }
}

/// An iTunes library names every value with a preceding key.
fn library(tokens: Tokens<'_>) -> Result<Playlist, Invalid> {
    let mut list = List::default();
    let (mut key, mut name, mut location) = (String::new(), String::new(), String::new());
    let mut element = "";
    for token in tokens {
        match token {
            Token::Open(name, _) => element = name,
            Token::Text(text, encoded) => {
                let text = if encoded { decode(text) } else { text.into() };
                match (element, key.as_str()) {
                    ("key", _) => key = text,
                    ("string", "Name") => name = text,
                    ("string", "Location") => location = text,
                    _ => {}
                }
            }
            Token::Close("dict") => {
                list.push(&location, &name)?;
                name.clear();
                location.clear();
            }
            Token::Close(_) => element = "",
        }
    }
    Ok(Playlist::Channels(list.entries))
}

pub(super) fn parse(text: &str) -> Result<Playlist, Invalid> {
    let mut tokens = Tokens::new(text);
    let Some(Token::Open(root, first)) = tokens.next() else {
        return Err(Invalid::Syntax);
    };
    let root = root.to_ascii_lowercase();
    if root == "plist" {
        return library(tokens);
    }
    let shape = shape(&root).ok_or(Invalid::Syntax)?;
    let mut list = List::default();
    let grouped = !shape.item.is_empty();
    let (mut inside, mut element) = (!grouped, String::new());
    let (mut title, mut location) = (String::new(), String::new());
    let opening = std::iter::once(Token::Open("", first)).filter(|_| root == "embed");
    for token in opening.chain(tokens) {
        match token {
            Token::Open(name, attributes) => {
                // The root itself is the only link in a QuickTime file.
                element = if name.is_empty() {
                    root.clone()
                } else {
                    name.to_ascii_lowercase()
                };
                if shape.item.contains(&element.as_str()) {
                    inside = true;
                    title.clear();
                    location.clear();
                }
                let link = shape.links.iter().find(|(tag, _)| *tag == element);
                if let Some((tag, field)) = link
                    && inside
                    && location.is_empty()
                {
                    // Atom also links to pages. Only an enclosure is media.
                    let page = *tag == "link"
                        && !attribute(attributes, "rel")
                            .is_some_and(|rel| rel.eq_ignore_ascii_case("enclosure"));
                    if !page {
                        location = attribute(attributes, field).unwrap_or_default();
                    }
                }
                if !grouped && !location.is_empty() {
                    let name = attribute(attributes, "title").unwrap_or_default();
                    list.push(&location, &name)?;
                    location.clear();
                }
                // Another list can stand in place of an item.
                if element == "entryref" && !inside {
                    list.push(&attribute(attributes, "href").unwrap_or_default(), "")?;
                }
            }
            Token::Text(text, encoded) if inside && grouped => {
                let target = if element == shape.title {
                    &mut title
                } else if !shape.location.is_empty() && element == shape.location {
                    &mut location
                } else {
                    continue;
                };
                if target.is_empty() {
                    *target = if encoded { decode(text) } else { text.into() };
                }
            }
            Token::Text(..) => {}
            Token::Close(name) => {
                element.clear();
                if grouped
                    && inside
                    && shape
                        .item
                        .iter()
                        .any(|item| name.eq_ignore_ascii_case(item))
                {
                    list.push(&location, &title)?;
                    inside = false;
                }
            }
        }
    }
    Ok(Playlist::Channels(list.entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(text: &str) -> Vec<(String, String)> {
        let Ok(Playlist::Channels(list)) = Playlist::parse(text) else {
            panic!("{text}")
        };
        list.into_iter().map(|e| (e.reference, e.title)).collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn windows_media_lists_tolerate_loose_markup() {
        let text = "<ASX Version=3.0>\n<TITLE>Station</TITLE><!-- <entry> -->\
            <Entry><Title>One & Two</Title><Ref HREF='http://a.test/x?a=1&b=2'/>\
            <Ref href=\"http://backup.test/x\"/></Entry>\
            <ENTRYREF href=\"other.asx\" /><entry><ref href = two.wmv ></entry></ASX>";
        assert_eq!(
            entries(text),
            pairs(&[
                ("http://a.test/x?a=1&b=2", "One & Two"),
                ("other.asx", ""),
                ("two.wmv", ""),
            ])
        );
        assert_eq!(
            entries("[Reference]\r\nRef1=http://a.test/live?MSWMExt=.asf\r\nRef2=http://b.test/"),
            pairs(&[
                ("http://a.test/live?MSWMExt=.asf", ""),
                ("http://b.test/", "")
            ])
        );
    }

    #[test]
    fn each_player_format_keeps_order_titles_and_escapes() {
        let xspf = "\u{feff}<?xml version=\"1.0\"?><playlist version=\"1\" xmlns=\"http://xspf.org/ns/0/\">\
            <title>All</title><trackList><track><title>A &amp; B &#x6771;&#20140;</title>\
            <location>a%20b.mp3?x=1&amp;y=2</location></track>\
            <track><location><![CDATA[c&amp;.mp3]]></location></track></trackList></playlist>";
        assert_eq!(
            entries(xspf),
            pairs(&[("a%20b.mp3?x=1&y=2", "A & B 東京"), ("c&amp;.mp3", "")])
        );
        assert_eq!(
            entries(
                "<?wpl version=\"1.0\"?><smil><body><seq><media src=\"a.wma\"/><media src=\"b>c.wma\" title=\"B\"/></seq></body></smil>"
            ),
            pairs(&[("a.wma", ""), ("b>c.wma", "B")])
        );
        assert_eq!(
            entries(
                "<WinampXML><playlist><entry Playstring=\"file:http://a.test/r\"><Name>Radio</Name><Length>1</Length></entry></playlist></WinampXML>"
            ),
            pairs(&[("http://a.test/r", "Radio")])
        );
        assert_eq!(
            entries(
                "<?xml version=\"1.0\"?><?quicktime type=\"application/x-quicktime-media-link\"?><embed autoplay=\"true\" src=\"http://a.test/m.mov\"/>"
            ),
            pairs(&[("http://a.test/m.mov", "")])
        );
    }

    #[test]
    fn a_library_uses_keys_and_a_feed_uses_enclosures() {
        assert_eq!(
            entries(
                "<plist><dict><key>Tracks</key><dict><key>1</key><dict><key>Name</key><string>Song</string>\
                <key>Artist</key><string>X</string><key>Location</key><string>http://a.test/s.mp3</string></dict>\
                <key>2</key><dict><key>Name</key><string>No file</string></dict></dict></dict></plist>"
            ),
            pairs(&[("http://a.test/s.mp3", "Song")])
        );
        assert_eq!(
            entries(
                "<rss><channel><title>Show</title><link>http://a.test/</link><item><title>Ep 1</title>\
                <link>http://a.test/1</link><enclosure url=\"http://a.test/1.mp3\" type=\"audio/mpeg\"/>\
                <media:content url=\"http://a.test/1-hd.mp3\"/></item><item><title>Text only</title></item></channel></rss>"
            ),
            pairs(&[("http://a.test/1.mp3", "Ep 1")])
        );
        assert_eq!(
            entries(
                "<feed><entry><title>E</title><link rel=\"alternate\" href=\"page\"/><link rel=\"enclosure\" href=\"e.ogg\"/></entry></feed>"
            ),
            pairs(&[("e.ogg", "E")])
        );
    }

    #[test]
    fn other_markup_and_unfinished_tags_are_refused_or_stop_early() {
        for text in [
            "<html><body><a href=x.mp3>",
            "<MPD></MPD>",
            "<SmoothStreamingMedia/>",
            "<",
            "<!-- only",
            "<?xml version='1.0'?>",
        ] {
            assert_eq!(Playlist::parse(text), Err(Invalid::Syntax), "{text}");
        }
        assert_eq!(
            entries("<asx><entry><ref href=\"a\"/></entry><entry"),
            pairs(&[("a", "")])
        );
        assert_eq!(
            decode("a&b&unknown;&#0;&#xD800;&lt;&"),
            "a&b&unknown;&#0;&#xD800;<&"
        );
        let many = "<media src=\"a\"/>".repeat(MAX_ENTRIES + 1);
        assert_eq!(
            Playlist::parse(&format!("<smil>{many}</smil>")),
            Err(Invalid::Entries)
        );
    }
}
