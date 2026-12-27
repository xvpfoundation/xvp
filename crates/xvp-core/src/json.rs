//! The little JSON that streaming services send next to their media.

use crate::decimal;

/// Nothing a service sends is nested deeper than this.
const DEPTH: usize = 32;

/// One JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Nothing.
    Null,
    /// Yes or no.
    Bool(bool),
    /// Any number.
    Number(f64),
    /// A string.
    Text(String),
    /// An array.
    List(Vec<Value>),
    /// An object, with its members in the order of the document.
    Map(Vec<(String, Value)>),
}

impl Value {
    /// Read a whole document. None if any of it is not JSON.
    pub fn parse(text: &str) -> Option<Self> {
        let mut reader = Reader {
            rest: text.trim_start_matches('\u{feff}'),
        };
        let value = reader.value(DEPTH)?;
        reader.space();
        reader.rest.is_empty().then_some(value)
    }

    /// The first member of an object with this name.
    pub fn get(&self, name: &str) -> Option<&Self> {
        let Self::Map(members) = self else {
            return None;
        };
        let member = members.iter().find(|(own, _)| own == name);
        member.map(|(_, value)| value)
    }

    /// The text, if it is one.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The number, if it is one.
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// The items of an array. Everything else has none.
    pub fn items(&self) -> &[Self] {
        match self {
            Self::List(items) => items,
            _ => &[],
        }
    }

    /// The members of an object. Everything else has none.
    pub fn members(&self) -> &[(String, Self)] {
        match self {
            Self::Map(members) => members,
            _ => &[],
        }
    }
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn space(&mut self) {
        let space = |c| matches!(c, ' ' | '\t' | '\n' | '\r');
        self.rest = self.rest.trim_start_matches(space);
    }

    /// Step over a token, if it comes next.
    fn take(&mut self, token: &str) -> Option<()> {
        self.space();
        self.rest = self.rest.strip_prefix(token)?;
        Some(())
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        let depth = depth.checked_sub(1)?;
        self.space();
        Some(match self.rest.bytes().next()? {
            b'"' => Value::Text(self.string()?),
            b'[' => {
                self.take("[")?;
                let mut items = Vec::new();
                while self.take("]").is_none() {
                    if !items.is_empty() {
                        self.take(",")?;
                    }
                    items.push(self.value(depth)?);
                }
                Value::List(items)
            }
            b'{' => {
                self.take("{")?;
                let mut members = Vec::new();
                while self.take("}").is_none() {
                    if !members.is_empty() {
                        self.take(",")?;
                    }
                    self.space();
                    let name = self.string()?;
                    self.take(":")?;
                    members.push((name, self.value(depth)?));
                }
                Value::Map(members)
            }
            b't' => self.take("true").map(|()| Value::Bool(true))?,
            b'f' => self.take("false").map(|()| Value::Bool(false))?,
            b'n' => self.take("null").map(|()| Value::Null)?,
            _ => self.number()?,
        })
    }

    fn number(&mut self) -> Option<Value> {
        let part = |c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E');
        let end = self.rest.find(|c| !part(c)).unwrap_or(self.rest.len());
        let (number, rest) = self.rest.split_at(end);
        self.rest = rest;
        let whole = number.trim_start_matches('-');
        let begins = whole.starts_with(|c: char| c.is_ascii_digit());
        let number = decimal::number(number).filter(|_| begins)?;
        number.is_finite().then_some(Value::Number(number))
    }

    fn string(&mut self) -> Option<String> {
        self.rest = self.rest.strip_prefix('"')?;
        let mut text = String::new();
        loop {
            let end = self.rest.find(['"', '\\'])?;
            let (plain, rest) = self.rest.split_at(end);
            if plain.contains(|c: char| c < ' ') {
                return None;
            }
            text.push_str(plain);
            if let Some(rest) = rest.strip_prefix('"') {
                self.rest = rest;
                return Some(text);
            }
            let mut letters = rest[1..].chars();
            let letter = letters.next()?;
            self.rest = letters.as_str();
            text.push(match letter {
                '"' | '\\' | '/' => letter,
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => self.unicode()?,
                _ => return None,
            });
        }
    }

    /// The character of one escape, or of the two that make a rare one.
    fn unicode(&mut self) -> Option<char> {
        let first = self.unit()?;
        if !(0xd800..0xdc00).contains(&first) {
            // Half a character cannot stand alone. Show that something was here.
            return Some(char::from_u32(first).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        let before = self.rest;
        let second = self.rest.strip_prefix("\\u").and_then(|rest| {
            self.rest = rest;
            self.unit()
        });
        let Some(second) = second.filter(|unit| (0xdc00..0xe000).contains(unit)) else {
            self.rest = before;
            return Some(char::REPLACEMENT_CHARACTER);
        };
        char::from_u32(0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00))
    }

    fn unit(&mut self) -> Option<u32> {
        let digits = self.rest.get(..4)?;
        let valid = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        self.rest = &self.rest[4..];
        u32::from_str_radix(digits, 16).ok().filter(|_| valid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_is_read_as_it_is_written() {
        let text =
            r#" {"a": [1, -2.5e2, true, null], "b": {"c": "x\n\u00e9\ud83d\ude00\/"}, "a": 0} "#;
        let value = Value::parse(text).unwrap();
        let list = [
            Value::Number(1.0),
            Value::Number(-250.0),
            Value::Bool(true),
            Value::Null,
        ];
        assert_eq!(value.get("a").unwrap().items(), list);
        let inner = value.get("b").and_then(|b| b.get("c"));
        assert_eq!(inner.and_then(Value::text), Some("x\n\u{e9}\u{1f600}/"));
        assert_eq!(value.members().len(), 3);
        assert_eq!(Value::parse("[]"), Some(Value::List(Vec::new())));
        assert_eq!(
            Value::parse("\"\\ud800!\""),
            Some(Value::Text("\u{fffd}!".into()))
        );
    }

    #[test]
    fn what_is_not_json_is_refused() {
        for text in [
            "",
            "{",
            "[1,]",
            "[1 2]",
            "{\"a\"}",
            "{a: 1}",
            "'a'",
            "\"a",
            "\"\\x\"",
            "\"\\u12\"",
            "+1",
            ".5",
            "1e999",
            "nul",
            "[] []",
            "\"\n\"",
            "\"\\u+123\"",
            "<html>",
        ] {
            assert_eq!(Value::parse(text), None, "{text}");
        }
        let deep = |n| "[".repeat(n) + &"]".repeat(n);
        assert!(Value::parse(&deep(DEPTH)).is_some());
        assert_eq!(Value::parse(&deep(DEPTH + 1)), None);
        assert_eq!(Value::parse(&deep(1_000_000)), None);
    }
}
