//! A lenient tag reader for hand-written lists and subtitles. These files mix
//! case, leave ampersands bare and forget closing tags, which a strict XML
//! parser refuses. It runs in linear time and never builds a tree.

pub(crate) enum Token<'a> {
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(&'a str, bool),
}

/// Split the input into tags and text. Comments and declarations are skipped.
pub(crate) struct Tokens<'a> {
    rest: &'a str,
    // A self-closing tag also ends its element.
    closing: Option<&'a str>,
}

/// Drop a namespace prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The offset of the `>` that ends a tag. Quoted values may contain one.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (offset, byte) in tag.bytes().enumerate() {
        match (quote, byte) {
            (None, b'>') => return Some(offset),
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            _ => {}
        }
    }
    None
}

impl<'a> Tokens<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            rest: text,
            closing: None,
        }
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(name) = self.closing.take() {
            return Some(Token::Close(name));
        }
        while !self.rest.is_empty() {
            let Some(tag) = self.rest.strip_prefix('<') else {
                let end = self.rest.find('<').unwrap_or(self.rest.len());
                let (text, rest) = self.rest.split_at(end);
                self.rest = rest;
                if text.trim().is_empty() {
                    continue;
                }
                return Some(Token::Text(text, true));
            };
            if let Some(comment) = tag.strip_prefix("!--") {
                self.rest = &comment[comment.find("-->")? + 3..];
                continue;
            }
            if let Some(data) = tag.strip_prefix("![CDATA[") {
                let end = data.find("]]>")?;
                self.rest = &data[end + 3..];
                return Some(Token::Text(&data[..end], false));
            }
            let end = tag_end(tag)?;
            let body = &tag[..end];
            self.rest = &tag[end + 1..];
            if body.starts_with(['!', '?']) {
                continue;
            }
            if let Some(name) = body.strip_prefix('/') {
                return Some(Token::Close(local(name.trim())));
            }
            let open = body.strip_suffix('/').unwrap_or(body);
            let split = open
                .find(|c: char| c.is_ascii_whitespace())
                .unwrap_or(open.len());
            let name = local(&open[..split]);
            if open.len() < body.len() {
                self.closing = Some(name);
            }
            return Some(Token::Open(name, &open[split..]));
        }
        None
    }
}

/// Replace character references. An ampersand that starts none stays as is.
pub(crate) fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest[1..]
            .bytes()
            .take(10)
            .position(|byte| byte == b';')
            .and_then(|end| {
                let name = &rest[1..=end];
                let symbol = match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let code = name.strip_prefix('#')?;
                        let code = match code.strip_prefix(['x', 'X']) {
                            Some(hex) => u32::from_str_radix(hex, 16),
                            None => code.parse(),
                        };
                        char::from_u32(code.ok()?).filter(|c| *c != '\0')?
                    }
                };
                Some((symbol, end + 2))
            });
        let (symbol, length) = known.unwrap_or(('&', 1));
        out.push(symbol);
        rest = &rest[length..];
    }
    out + rest
}

/// Look up an attribute without regard to case or namespace prefix.
pub(crate) fn attribute(attributes: &str, wanted: &str) -> Option<String> {
    let mut rest = attributes;
    while let Some(equals) = rest.find('=') {
        let name = rest[..equals]
            .trim_end()
            .rsplit(|c: char| c.is_ascii_whitespace())
            .next()
            .unwrap_or_default();
        let value = rest[equals + 1..].trim_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split_once(quote)?,
            _ => value.split_at(
                value
                    .find(|c: char| c.is_ascii_whitespace())
                    .unwrap_or(value.len()),
            ),
        };
        if local(name).eq_ignore_ascii_case(wanted) {
            return Some(decode(value).trim().to_owned());
        }
        rest = after;
    }
    None
}
