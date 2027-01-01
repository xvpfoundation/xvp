//! Chapters among the comments of a file. Ogg and FLAC write them in the same way:
//! <https://wiki.xiph.org/Chapter_Extension>.

use super::Chapter;
use super::labels::in_order;

/// Chapters by the number that the file gives them. Nobody says when they end.
#[derive(Default)]
pub struct Chapters(Vec<Entry>);

/// What the comments say about one chapter. Its time and its name come in any order.
struct Entry {
    number: u16,
    start: Option<f64>,
    title: String,
}

impl Chapters {
    /// Take in a comment, with its name in capitals. One has the start of a chapter and
    /// another one its name: `CHAPTER01` and `CHAPTER01NAME`.
    pub fn comment(&mut self, name: &str, value: &[u8]) {
        let Some(rest) = name.strip_prefix("CHAPTER") else {
            return;
        };
        let count = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Some((number, rest)) = rest.split_at_checked(count).filter(|_| count <= 3) else {
            return;
        };
        let (Ok(number), Ok(value)) = (number.parse(), std::str::from_utf8(value)) else {
            return;
        };
        match (rest, seconds(value)) {
            ("", Some(start)) => {
                self.entry(number).start.get_or_insert(start);
            }
            ("NAME", _) => value.clone_into(&mut self.entry(number).title),
            _ => {}
        }
    }

    /// The chapter with this number, which may be a new one.
    fn entry(&mut self, number: u16) -> &mut Entry {
        let known = self.0.iter().position(|entry| entry.number == number);
        let at = known.unwrap_or_else(|| {
            self.0.push(Entry {
                number,
                start: None,
                title: String::new(),
            });
            self.0.len() - 1
        });
        &mut self.0[at]
    }

    /// All that have a time, in order, for a file that ends at this time.
    pub fn in_order(self, end: f64) -> Vec<Chapter> {
        let chapters = self.0.into_iter().filter_map(|entry| {
            let start = entry.start?;
            Some(Chapter {
                start,
                end: start,
                title: entry.title,
            })
        });
        in_order(chapters.collect(), end)
    }
}

/// A time such as `01:02:03.456`.
fn seconds(value: &str) -> Option<f64> {
    let mut parts = value.trim().split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    let hours: u16 = hours.parse().ok()?;
    let minutes: u16 = minutes.parse().ok()?;
    let plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
    let seconds: f64 = Some(seconds)
        .filter(|s| s.bytes().all(plain))?
        .parse()
        .ok()?;
    let whole = f64::from(hours) * 3600. + f64::from(minutes) * 60. + seconds;
    parts.next().is_none().then_some(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_have_a_time_and_a_name() {
        let mut all = Chapters::default();
        for (name, value) in [
            ("CHAPTER001", b"00:00:00.000".as_slice()),
            ("CHAPTER001NAME", b"One"),
            ("CHAPTER002", b"01:02:03.5"),
            ("CHAPTER002NAME", b"Two"),
            // None of these is one.
            ("CHAPTER002URL", b"https://a.test/"),
            ("CHAPTER003", b"00:-1:00"),
            ("CHAPTER004", b"1:2"),
            ("CHAPTER005", b"1:2:inf"),
            ("CHAPTER006NAME", b"Lost"),
            ("CHAPTER0007", b"00:00:01"),
            ("CHAPTERS", b"2"),
            ("CHAPTER08", b"0:1:2:3"),
        ] {
            all.comment(name, value);
        }
        let chapters = all.in_order(4000.);
        let chapters: Vec<_> = chapters.iter().map(|c| (c.start, &*c.title)).collect();
        assert_eq!(chapters, [(0., "One"), (3723.5, "Two")]);
    }

    #[test]
    fn a_name_may_come_before_its_time() {
        let mut all = Chapters::default();
        all.comment("CHAPTER002NAME", b"Two");
        all.comment("CHAPTER001NAME", b"One");
        all.comment("CHAPTER001", b"00:00:00");
        all.comment("CHAPTER002", b"00:00:03");
        let chapters = all.in_order(6.);
        let chapters: Vec<_> = chapters
            .iter()
            .map(|c| (&*c.title, c.start, c.end))
            .collect();
        assert_eq!(chapters, [("One", 0., 3.), ("Two", 3., 6.)]);
    }
}
