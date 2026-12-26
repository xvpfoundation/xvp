//! What a station says about itself and about what it plays.

use crate::playback::News;
use std::collections::VecDeque;
use xvp_core::time::Time;

/// No station changes its song so often that more of them matter.
const MOST: usize = 256;

/// See the [module](self).
#[derive(Default)]
pub struct Songs {
    station: Option<String>,
    /// The names with the moments from which on they count.
    list: VecDeque<(Time, String)>,
    /// What the application heard last. None if it heard nothing yet.
    told: Option<(Option<String>, Option<String>)>,
}

/// Text as a header has it. A platform reads that as Latin-1, but many stations send UTF-8.
fn text(header: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = header.chars().map(|c| u8::try_from(c).ok()).collect();
    let text = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
    let text = text.unwrap_or_else(|| header.to_owned());
    let text = text.replace(char::is_control, " ");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Songs {
    /// The station says its name. A later connection need not repeat it.
    pub fn name(&mut self, header: Option<&str>) {
        self.station = header.and_then(text).or(self.station.take());
    }

    /// Forget what was on until now.
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// Another song plays from a moment on. An empty name says that nobody knows which.
    pub fn add(&mut self, from: Time, name: String) {
        // One that nobody reached yet does not count when another one takes its place.
        while self.list.back().is_some_and(|last| last.0 >= from) {
            self.list.pop_back();
        }
        if self.list.back().is_none_or(|last| last.1 != name) {
            self.list.push_back((from, name));
        }
        if self.list.len() > MOST {
            self.list.pop_front();
        }
    }

    /// Tell what plays at a position, if that is news.
    pub fn tell(&mut self, position: Time) -> Option<News> {
        let mut past = self.list.iter().rev();
        let song = past.find(|song| song.0 <= position);
        let song = song
            .map(|song| song.1.trim())
            .filter(|name| !name.is_empty());
        let now = (self.station.clone(), song.map(str::to_owned));
        if self.told.as_ref() == Some(&now) || self.told.is_none() && now == (None, None) {
            return None;
        }
        let (station, song) = self.told.insert(now).clone();
        let mut tags = Vec::new();
        if let Some(title) = song.clone().or(station.clone()) {
            tags.push(("title", title));
        }
        if let Some(artist) = station.clone().filter(|_| song.is_some()) {
            tags.push(("artist", artist));
        }
        tags.extend(station.map(|station| ("icy-name", station)));
        // Whoever hears of the end of a song has to know that this is one.
        let is_radio = song.is_some() || !self.list.is_empty();
        tags.extend(is_radio.then(|| ("StreamTitle", song.unwrap_or_default())));
        let chapters = Vec::new();
        Some(News::About { tags, chapters })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(songs: &mut Songs, at: i64) -> Option<Vec<(&'static str, String)>> {
        songs.tell(Time::from_millis(at)).map(|news| match news {
            News::About { tags, .. } => tags,
            _ => panic!("{news:?}"),
        })
    }

    #[test]
    fn a_song_is_news_when_it_is_heard() {
        let mut songs = Songs::default();
        assert_eq!(hear(&mut songs, 0), None);
        songs.name(Some("CafÃ© FM"));
        let station = ("icy-name", "Café FM".to_owned());
        let expected = [("title", "Café FM".to_owned()), station.clone()];
        assert_eq!(hear(&mut songs, 0).unwrap(), expected);
        songs.add(Time::from_millis(500), "One - It's \"me\"".to_owned());
        songs.add(Time::from_millis(500), "One - It's me".to_owned());
        songs.add(Time::from_millis(900), String::new());
        assert_eq!(hear(&mut songs, 400), None);
        let expected = [
            ("title", "One - It's me".to_owned()),
            ("artist", "Café FM".to_owned()),
            station.clone(),
            ("StreamTitle", "One - It's me".to_owned()),
        ];
        assert_eq!(hear(&mut songs, 600).unwrap(), expected);
        assert_eq!(hear(&mut songs, 800), None);
        assert_eq!(hear(&mut songs, 900).unwrap().len(), 3);
        // The viewer goes back.
        assert_eq!(hear(&mut songs, 600).unwrap(), expected);
        // The next connection says nothing, or something in Latin-1.
        songs.name(None);
        assert_eq!(hear(&mut songs, 600), None);
        songs.name(Some("Caf\u{e9}"));
        assert_eq!(hear(&mut songs, 600).unwrap()[1].1, "Café");
    }
}
