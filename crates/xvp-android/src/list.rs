//! Lists of channels and podcasts, for Kotlin.

use xvp_core::{
    address::resolve,
    playlist::{Playlist, Protocol},
};

/// What such a list names, with whole addresses: where each one is, and what it is called.
/// If the text is the playlist of a stream, there is nothing in it, because the stream
/// itself is what to play. None if nobody can read it.
pub fn read(text: &[u8], address: &str) -> Option<Vec<(String, String)>> {
    let Playlist::Channels(entries) = Playlist::parse(str::from_utf8(text).ok()?).ok()? else {
        return Some(Vec::new());
    };
    let entries = entries.into_iter().filter_map(|entry| {
        let path = entry.reference.split(['?', '#']).next()?;
        // A list in a list could go round and round.
        if Protocol::from_path(path) == Protocol::Playlist {
            return None;
        }
        Some((resolve(address, &entry.reference)?, entry.title))
    });
    let entries: Vec<_> = entries.collect();
    (!entries.is_empty()).then_some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: &str = "https://example.com/tv/list.m3u?key=1";

    #[test]
    fn a_list_has_whole_addresses() {
        let list = read(
            b"#EXTM3U\n#EXTINF:-1 tvg-id=\"a,b\",News, live\nnews.m3u8\n/film.mp4?x=1\n",
            FROM,
        );
        let expected = [
            ("https://example.com/tv/news.m3u8", "News, live"),
            ("https://example.com/film.mp4?x=1", ""),
        ];
        let expected = expected.map(|(address, title)| (address.into(), title.into()));
        assert_eq!(list, Some(expected.to_vec()));
    }

    #[test]
    fn a_stream_is_no_list() {
        let stream = b"#EXTM3U\n#EXT-X-VERSION:4\n";
        assert_eq!(read(stream, FROM), Some(Vec::new()));
        // Nothing is left of a list that only names itself.
        assert_eq!(read(b"[playlist]\nFile1=loop.pls\n", FROM), None);
        assert_eq!(read(b"one\0two", FROM), None);
        assert_eq!(read(b"\xff\xfe\xfd", FROM), None);
    }
}
