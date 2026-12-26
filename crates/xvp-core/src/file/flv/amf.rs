//! Read AMF 0, the format of Flash for the values of its scripts.
//!
//! Notes in a file are written in it. Many writers count their entries wrong or leave out
//! an end, so what counts is what is there.

/// Values lie no deeper inside of others than this.
const MAX_DEPTH: usize = 16;

/// A value that holds no others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Number(f64),
    Flag(bool),
    Text(&'a [u8]),
}

/// Gets one value after the other, each with the names that lead to it. The entries of a
/// list have the names of the list.
pub type Listener<'a, 'b> = dyn FnMut(&[&'a [u8]], Value<'a>) + 'b;

/// Tell every value of a note. The first one that cannot be read ends it.
pub fn read<'a>(note: &'a [u8], tell: &mut Listener<'a, '_>) {
    let mut reader = Reader {
        rest: note,
        names: Vec::new(),
    };
    while reader.value(0, tell).is_some() {}
}

struct Reader<'a> {
    rest: &'a [u8],
    names: Vec<&'a [u8]>,
}

impl<'a> Reader<'a> {
    fn value(&mut self, depth: usize, tell: &mut Listener<'a, '_>) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let value = match self.take()? {
            [0] => Value::Number(f64::from_be_bytes(self.take()?)),
            [1] => Value::Flag(self.take()? != [0]),
            [2] => Value::Text(self.text()?),
            [12] => {
                let size = u32::from_be_bytes(self.take()?);
                Value::Text(self.rest.split_off(..usize::try_from(size).ok()?)?)
            }
            [3] => return self.object(depth, tell),
            // A list with names. How many there are is wrong too often.
            [8] => {
                self.take::<4>()?;
                return self.object(depth, tell);
            }
            [16] => {
                self.text()?;
                return self.object(depth, tell);
            }
            [10] => {
                // Each entry takes a byte or more, so a wrong count ends with the note.
                for _ in 0..u32::from_be_bytes(self.take()?) {
                    self.value(depth + 1, tell)?;
                }
                return Some(());
            }
            // Nothing, in three kinds.
            [5 | 6 | 13] => return Some(()),
            // Another value again, and a date.
            [7] => return self.take::<2>().map(drop),
            [11] => return self.take::<10>().map(drop),
            _ => return None,
        };
        tell(&self.names, value);
        Some(())
    }

    // Values with a name each, until an empty name and an end mark.
    fn object(&mut self, depth: usize, tell: &mut Listener<'a, '_>) -> Option<()> {
        while !self.rest.is_empty() {
            let name = self.text()?;
            if name.is_empty() {
                self.rest = self.rest.strip_prefix(&[9]).unwrap_or(self.rest);
                break;
            }
            self.names.push(name);
            let read = self.value(depth + 1, tell);
            self.names.pop();
            read?;
        }
        Some(())
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let size = u16::from_be_bytes(self.take()?);
        self.rest.split_off(..size.into())
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (part, rest) = self.rest.split_first_chunk()?;
        self.rest = rest;
        Some(*part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(note: &[u8]) -> Vec<(String, String)> {
        let mut all = Vec::new();
        read(note, &mut |names, value| {
            let names: Vec<_> = names.iter().map(|n| String::from_utf8_lossy(n)).collect();
            let value = match value {
                Value::Number(number) => number.to_string(),
                Value::Flag(flag) => flag.to_string(),
                Value::Text(text) => String::from_utf8_lossy(text).into_owned(),
            };
            all.push((names.join("."), value));
        });
        all
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        let own = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
        expected.iter().map(own).collect()
    }

    const TWO: [u8; 9] = [0, 0x40, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn every_value_is_told_with_the_names_that_lead_to_it() {
        let note = [
            &b"\x02\0\x04note\x08\0\0\0\x63"[..],
            b"\0\x01n",
            &TWO,
            b"\0\x01f\x01\x01\0\x01t\x02\0\x02hi\0\x01l\x0c\0\0\0\x04long",
            b"\0\x01o\x03\0\x01a\x0a\0\0\0\x02",
            &TWO,
            &TWO,
            b"\0\x01b\x01\0\0\0\x09",
            // Nothing, a date and a reference tell nothing.
            b"\0\x01x\x05\0\x01y\x06\0\x01z\x0b\0\0\0\0\0\0\0\0\0\0\0\x01r\x07\0\x01",
            b"\0\x01c\x10\0\x04Kind\0\x01d\x01\0\0\0\x09",
            b"\0\x01e\x01\x01\0\0\x09",
            &TWO,
        ];
        let expected = [
            ("", "note"),
            ("n", "2"),
            ("f", "true"),
            ("t", "hi"),
            ("l", "long"),
            ("o.a", "2"),
            ("o.a", "2"),
            ("o.b", "false"),
            ("c.d", "false"),
            ("e", "true"),
            ("", "2"),
        ];
        assert_eq!(values(&note.concat()), pairs(&expected));
    }

    #[test]
    fn a_note_counts_as_far_as_it_can_be_read() {
        // Without an end, with an end that lacks its mark, and with one that is cut off.
        let start = [&b"\x08\0\0\0\0\0\x01n"[..], &TWO].concat();
        for end in [&b""[..], b"\0\0", b"\0\0\x09", b"\0\x01m\0\x40", b"\0\x09m"] {
            let note = [&start, end].concat();
            assert_eq!(values(&note), pairs(&[("n", "2")]), "{end:?}");
        }
        // A list that says it has more, and a kind that nobody knows.
        let list = [&b"\x0a\xff\xff\xff\xff"[..], &TWO, &TWO].concat();
        assert_eq!(values(&list), pairs(&[("", "2"), ("", "2")]));
        assert_eq!(values(&[&[99][..], &TWO].concat()), []);
        assert_eq!(values(&[]), []);
    }

    #[test]
    fn values_do_not_lie_inside_of_others_without_end() {
        let deep = |depth: usize| [&b"\x0a\0\0\0\x01".repeat(depth)[..], &TWO].concat();
        assert_eq!(values(&deep(MAX_DEPTH)).len(), 1);
        assert_eq!(values(&deep(MAX_DEPTH + 1)).len(), 0);
        assert_eq!(values(&deep(100_000)).len(), 0);
        assert_eq!(values(&b"\x03\0\x01a".repeat(100_000)).len(), 0);
    }
}
