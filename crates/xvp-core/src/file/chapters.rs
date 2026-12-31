//! Chapters among the comments of a file. Ogg and FLAC write them in the same way:
//! <https://wiki.xiph.org/Chapter_Extension>.

use super::Chapter;
use super::labels::in_order;

/// Chapters by the number that the file gives them. Nobody says when they end.
#[derive(Default)]
pub struct Chapters(Vec<(u16, Chapter)>);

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
        let mut chapters = self.0.iter_mut();
        let known = chapters.find(|(known, _)| *known == number);
        match (rest, known, seconds(value)) {
            ("", None, Some(start)) => {
                let chapter = Chapter {
                    start,
                    end: start,
                    title: String::new(),
                };
                self.0.push((number, chapter));
            }
            ("NAME", Some((_, chapter)), _) => value.clone_into(&mut chapter.title),
            _ => {}
        }
    }

    /// All of them in order, for a file that ends at this time.
    pub fn in_order(self, end: f64) -> Vec<Chapter> {
        in_order(
            self.0.into_iter().map(|(_, chapter)| chapter).collect(),
            end,
        )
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
        let chapters = all.0.iter();
        let chapters = chapters.map(|(number, one)| (*number, one.start, &*one.title));
        let chapters: Vec<_> = chapters.collect();
        assert_eq!(chapters, [(1, 0., "One"), (2, 3723.5, "Two")]);
    }
}
