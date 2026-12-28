//! What the files of a folder are, and which of them belong together. The host lists the
//! names, without the folder in front, and gets places in its own list back. Systems write some
//! letters in two ways, so a host sends its names in the composed form (NFC).

use std::cmp::Ordering;

/// What a file is, as far as its name says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Pictures, with or without sound.
    Video,
    /// Sound alone.
    Audio,
    /// Text for a film in a file of its own.
    Subtitles,
    /// A list of other files to play.
    Playlist,
}

impl Kind {
    /// None if the name says none of these. Such a file can still play, as a stream in an
    /// `.m3u8` or `.mpd` file does. A folder can have the name of a film too.
    pub fn of(name: &str) -> Option<Self> {
        let (_, end) = name.rsplit_once('.')?;
        Some(match end.to_ascii_lowercase().as_str() {
            "3gp" | "asf" | "avi" | "divx" | "dv" | "f4v" | "flv" | "m2ts" | "m2v" | "m4v"
            | "mk3d" | "mkv" | "mov" | "mp4" | "mpeg" | "mpg" | "mts" | "mxf" | "nut" | "ogm"
            | "ogv" | "qt" | "rm" | "rmvb" | "ts" | "vob" | "webm" | "wmv" | "y4m" => Self::Video,
            "aac" | "ac3" | "aif" | "aifc" | "aiff" | "amr" | "ape" | "caf" | "eac3" | "flac"
            | "m4a" | "m4b" | "mka" | "mp2" | "mp3" | "oga" | "ogg" | "opus" | "tta" | "wav"
            | "wma" | "wv" => Self::Audio,
            "aqt" | "ass" | "dfxp" | "dks" | "jss" | "mpl" | "mpl2" | "mpsub" | "pjs" | "psb"
            | "rt" | "sami" | "sbv" | "scc" | "smi" | "srt" | "ssa" | "sub" | "sup" | "ttml"
            | "vtt" => Self::Subtitles,
            "m3u" | "pls" => Self::Playlist,
            _ => return None,
        })
    }
}

/// The order in which people expect names: 2 before 10, and no difference for capitals and
/// accents. Equal only for the same name.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (first, second) = (stem(a), stem(b));
    let (mut left, mut right) = (key(first), key(second));
    loop {
        let (x, y) = match (left.peek(), right.peek()) {
            (Some(x), Some(y)) => (*x, *y),
            (x, y) => break x.is_some().cmp(&y.is_some()),
        };
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (x, y) = (number(&mut left), number(&mut right));
            x.len().cmp(&y.len()).then_with(|| x.cmp(&y))
        } else {
            left.next();
            right.next();
            (rank(x), x).cmp(&(rank(y), y))
        };
        if order.is_ne() {
            break order;
        }
    }
    .then_with(|| a.cmp(b))
}

/// The places of all names in the order of [`compare`].
pub fn order(names: &[impl AsRef<str>]) -> Vec<usize> {
    chosen(names, |_| true)
}

/// The places of the names that somebody wants, in the order of [`compare`].
fn chosen(names: &[impl AsRef<str>], is_wanted: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut places: Vec<_> = (0..names.len())
        .filter(|&place| is_wanted(names[place].as_ref()))
        .collect();
    places.sort_by(|&a, &b| compare(names[a].as_ref(), names[b].as_ref()));
    places
}

/// The films next to a film, or the songs next to a song, in their order. The file itself is
/// among them if the list has it.
pub fn neighbors(file: &str, names: &[impl AsRef<str>]) -> Vec<usize> {
    let kind = Kind::of(file).filter(|kind| matches!(kind, Kind::Video | Kind::Audio));
    // A film without a usual name plays too, but it is not clear what goes with it.
    let Some(kind) = kind else {
        return names
            .iter()
            .position(|name| name.as_ref() == file)
            .into_iter()
            .collect();
    };
    chosen(names, |name| Kind::of(name) == Some(kind))
}

/// Whether a folder next to a film is one that people keep its subtitles in.
pub fn holds_subtitles(folder: &str) -> bool {
    ["sub", "subs", "subtitle", "subtitles"].contains(&folder.to_ascii_lowercase().as_str())
}

/// The subtitles that belong to a film: `Film.srt`, `Film.en.srt` and `Film - English.srt`.
///
/// The second list has the names from a folder for subtitles, and its places come after those
/// of the first list. If the folder of the film has no other film, everything there is for this
/// one, also a file that has only a language as its name.
pub fn subtitles(film: &str, names: &[impl AsRef<str>], below: &[impl AsRef<str>]) -> Vec<usize> {
    let films: Vec<&str> = names
        .iter()
        .map(AsRef::as_ref)
        .filter(|name| *name != film && Kind::of(name) == Some(Kind::Video))
        .collect();
    let has_its_name = |name: &str| {
        let Some(rest) = rest(film, name) else {
            return false;
        };
        // "Film 2.en" is another film, and "Film English" is not.
        let fits = rest.is_empty() || rest.starts_with(['.', '_']) || is_only_language(&rest);
        // "Film.2.srt" is for "Film.2.mkv", if there is one.
        let is_for = |other: &&str| {
            self::rest(film, other).is_some_and(|more| !more.is_empty())
                && self::rest(other, name).is_some()
        };
        fits && !films.iter().any(is_for)
    };
    let mut places = chosen(names, |name| {
        Kind::of(name) == Some(Kind::Subtitles) && has_its_name(name)
    });
    let deeper = chosen(below, |name| {
        Kind::of(name) == Some(Kind::Subtitles) && (films.is_empty() || has_its_name(name))
    });
    places.extend(deeper.into_iter().map(|place| names.len() + place));
    places
}

/// The language in the name of a file of subtitles, as a tag of two letters.
pub fn language(film: &str, subtitles: &str) -> Option<&'static str> {
    if let Some(rest) = rest(film, subtitles) {
        return spoken(&rest);
    }
    // In a folder for subtitles, such as "2_English" and "SDH.eng.HI".
    let name: String = key(stem(subtitles)).collect();
    names_only_language(&name).then(|| spoken(&name))?
}

/// Whether a file goes on where another one ends, as the episodes of a series do. Two films
/// that only share a folder do not.
pub fn follows(file: &str, next: &str) -> bool {
    let (Some(one), Some(two)) = (Episode::of(file), Episode::of(next)) else {
        return false;
    };
    one.series == two.series && (one.season, one.number) < (two.season, two.number)
}

const BETWEEN: [char; 8] = [' ', '.', '_', '-', '(', ')', '[', ']'];

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// The letters of a name without capitals and accents. A Mac writes an accent as a character
/// of its own, and other systems do not.
fn key(name: &str) -> std::iter::Peekable<impl Iterator<Item = char>> {
    name.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(plain)
        .peekable()
}

fn plain(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// Signs come before numbers, and numbers before letters.
fn rank(c: char) -> u8 {
    if c.is_ascii_digit() {
        1
    } else if c.is_alphanumeric() {
        2
    } else {
        0
    }
}

/// The digits of a number without zeros in front. It can be longer than any integer.
fn number(key: &mut std::iter::Peekable<impl Iterator<Item = char>>) -> String {
    let mut digits = String::new();
    while let Some(digit) = key.next_if(char::is_ascii_digit) {
        if digit != '0' || !digits.is_empty() {
            digits.push(digit);
        }
    }
    digits
}

/// What the name of a file has after the name of its film.
fn rest(film: &str, file: &str) -> Option<String> {
    let mut name = key(stem(file));
    for c in key(stem(film)) {
        name.next_if_eq(&c)?;
    }
    Some(name.collect())
}

/// The language that a word names.
fn tag(word: &str) -> Option<&'static str> {
    let known = LANGUAGES
        .iter()
        .find(|(tag, names)| *tag == word || names.contains(&word))?;
    Some(known.0)
}

/// The words of a text. A region belongs to the language before it, as in `pt-BR`, so it is
/// not among them. Otherwise `fr-CA` would be Catalan.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut before = "";
    text.split_inclusive(BETWEEN).filter_map(move |part| {
        let word = part.trim_end_matches(BETWEEN);
        let is_after_tag = before
            .strip_suffix(['-', '_'])
            .is_some_and(|word| word.len() == 2 && tag(word).is_some());
        before = part;
        let is_region = match word.len() {
            2 => word.bytes().all(|c| c.is_ascii_alphabetic()),
            3 => word.bytes().all(|c| c.is_ascii_digit()),
            _ => false,
        };
        (!word.is_empty() && !(is_after_tag && is_region)).then_some(word)
    })
}

/// The last word that names a language. After another one, `hi` is for people who hear badly
/// and not Hindi.
fn spoken(rest: &str) -> Option<&'static str> {
    let tags: Vec<_> = words(rest).filter_map(tag).collect();
    match tags.as_slice() {
        [.., other, "hi"] => Some(other),
        [.., last] => Some(last),
        [] => None,
    }
}

/// Whether nothing but a language and the usual remarks follow the name of the film.
fn is_only_language(rest: &str) -> bool {
    rest.starts_with(BETWEEN) && !words(rest).any(is_number) && names_only_language(rest)
}

/// Whether a text is a language, with the remarks and the numbers that people add.
fn names_only_language(text: &str) -> bool {
    let remarks = ["cc", "default", "forced", "full", "hans", "hant", "sdh"];
    spoken(text).is_some()
        && words(text).all(|word| remarks.contains(&word) || is_number(word) || tag(word).is_some())
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|c| c.is_ascii_digit())
}

/// Tags of two letters, with the codes and the names that people write instead.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("ar", &["ara", "arabic"]),
    ("bg", &["bul", "bulgarian"]),
    ("bn", &["ben", "bengali"]),
    ("ca", &["cat", "catalan"]),
    ("cs", &["ces", "cze", "czech"]),
    ("da", &["dan", "danish"]),
    ("de", &["deu", "ger", "german", "deutsch"]),
    ("el", &["ell", "gre", "greek"]),
    ("en", &["eng", "english"]),
    ("es", &["spa", "spanish", "espanol"]),
    ("et", &["est", "estonian"]),
    ("fa", &["fas", "per", "persian", "farsi"]),
    ("fi", &["fin", "finnish"]),
    ("fr", &["fra", "fre", "french", "francais"]),
    ("he", &["heb", "hebrew"]),
    ("hi", &["hin", "hindi"]),
    ("hr", &["hrv", "croatian"]),
    ("hu", &["hun", "hungarian"]),
    ("id", &["ind", "indonesian"]),
    ("is", &["isl", "ice", "icelandic"]),
    ("it", &["ita", "italian", "italiano"]),
    ("ja", &["jpn", "japanese"]),
    ("ko", &["kor", "korean"]),
    ("ku", &["kur", "kurdish"]),
    ("lt", &["lit", "lithuanian"]),
    ("lv", &["lav", "latvian"]),
    ("ms", &["msa", "may", "malay"]),
    ("nl", &["nld", "dut", "dutch"]),
    ("no", &["nor", "nb", "nob", "nn", "nno", "norwegian"]),
    ("pl", &["pol", "polish"]),
    ("pt", &["por", "portuguese", "portugues"]),
    ("ro", &["ron", "rum", "romanian"]),
    ("ru", &["rus", "russian"]),
    ("sk", &["slk", "slo", "slovak"]),
    ("sl", &["slv", "slovenian"]),
    ("sr", &["srp", "serbian"]),
    ("sv", &["swe", "swedish"]),
    ("ta", &["tam", "tamil"]),
    ("te", &["tel", "telugu"]),
    ("th", &["tha", "thai"]),
    ("tr", &["tur", "turkish"]),
    ("uk", &["ukr", "ukrainian"]),
    ("ur", &["urd", "urdu"]),
    ("vi", &["vie", "vietnamese"]),
    ("zh", &["zho", "chi", "chs", "cht", "chinese"]),
];

/// What the name of an episode says.
struct Episode {
    series: String,
    season: u32,
    number: u32,
}

impl Episode {
    fn of(name: &str) -> Option<Self> {
        let text: Vec<char> = key(stem(name)).collect();
        (0..text.len())
            .find_map(|at| Self::at(&text, at))
            .or_else(|| Self::after_dash(&text))
    }

    /// `Series - 05`, and more in brackets or after a space.
    fn after_dash(text: &[char]) -> Option<Self> {
        let at = text.windows(3).position(|c| matches!(c, [' ', '-', ' ']))?;
        let rest = &text[at + 3..];
        let digits: String = rest.iter().take_while(|c| c.is_ascii_digit()).collect();
        let ends = matches!(rest.get(digits.len()), None | Some(' ' | '(' | '['));
        let number = digits.parse().ok().filter(|_| digits.len() <= 4 && ends);
        let series: String = text[..at].iter().collect();
        let Some(number) = number else {
            // "Series - Season - 05" has another dash.
            let mut later = Self::after_dash(rest)?;
            later.series = format!("{series} - {}", later.series);
            return Some(later);
        };
        let series = series.trim_matches(BETWEEN).to_owned();
        // A year says when a film was made, and the next one is another film.
        let is_year = digits.len() == 4 && (1900..2100).contains(&number);
        (!series.is_empty() && !is_year).then_some(Self {
            series,
            season: 0,
            number,
        })
    }

    /// `S01E02`, `1x02`, `E02`, `Episode 2` and `Part 2`, if one starts here.
    fn at(text: &[char], at: usize) -> Option<Self> {
        if at > 0 && text[at - 1].is_alphanumeric() {
            return None;
        }
        let after = |at: usize, word: &str| {
            let end = at + word.chars().count();
            (text.get(at..end)?.iter().copied().eq(word.chars())).then_some(end)
        };
        let past = |mut at: usize| {
            while text.get(at).is_some_and(|c| BETWEEN.contains(c)) {
                at += 1;
            }
            at
        };
        let digits = |at: usize, most: usize| {
            let count = text[at.min(text.len())..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let value: String = text.get(at..at + count)?.iter().collect();
            (1..=most)
                .contains(&count)
                .then(|| Some((value.parse().ok()?, at + count)))?
        };
        let series = || {
            let name: String = text[..at].iter().collect();
            name.trim_matches(BETWEEN).to_owned()
        };
        let found = |season, number| {
            Some(Self {
                series: series(),
                season,
                number,
            })
        };
        if let Some((season, end)) = after(at, "s").and_then(|at| digits(at, 2))
            && let Some((number, _)) = after(past(end), "e").and_then(|at| digits(at, 4))
        {
            return found(season, number);
        }
        // Not the size of a picture, such as 1920x1080.
        if let Some((season, end)) = digits(at, 2)
            && let Some((number, _)) = after(end, "x").and_then(|at| digits(at, 3))
        {
            return found(season, number);
        }
        // A letter alone can be anything, such as a vitamin.
        if let Some((number, _)) = after(at, "e").and_then(|at| digits(at, 4)) {
            return found(0, number);
        }
        ["episode", "ep", "part", "pt"].iter().find_map(|word| {
            let (number, _) = digits(past(after(at, word)?), 4)?;
            found(0, number)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: &[&str] = &[];

    fn picked<'a>(places: &[usize], names: &[&'a str]) -> Vec<&'a str> {
        places.iter().map(|&place| names[place]).collect()
    }

    #[test]
    fn a_name_says_what_a_file_is() {
        assert_eq!(Kind::of("Film.MKV"), Some(Kind::Video));
        assert_eq!(Kind::of("Film.wmv"), Some(Kind::Video));
        assert_eq!(Kind::of("Song.flac"), Some(Kind::Audio));
        assert_eq!(Kind::of("Song.wma"), Some(Kind::Audio));
        assert_eq!(Kind::of("Film.ar.SUP"), Some(Kind::Subtitles));
        assert_eq!(Kind::of("Film.en.srt"), Some(Kind::Subtitles));
        assert_eq!(Kind::of("List.m3u"), Some(Kind::Playlist));
        assert_eq!(Kind::of("Notes.txt"), None);
        assert_eq!(Kind::of("mkv"), None);
    }

    #[test]
    fn names_are_in_the_order_that_people_expect() {
        let sorted = [
            "2.mkv",
            "10.mkv",
            "a.mkv",
            "A 2.mkv",
            "a 10.mkv",
            "Élan.mkv",
            "elan 2.mkv",
            "Film.mkv",
            "Film 02.mkv",
            "Film 3.mkv",
            "Zoo.mkv",
        ];
        for one in 0..sorted.len() {
            for two in 0..sorted.len() {
                let expected = one.cmp(&two);
                assert_eq!(compare(sorted[one], sorted[two]), expected, "{one} {two}");
            }
        }
        // The same letter, written in the two ways that systems have.
        assert_eq!(compare("\u{e9}2.mkv", "e\u{301}10.mkv"), Ordering::Less);
        assert_eq!(compare("1".repeat(60).as_str(), "2"), Ordering::Greater);
    }

    #[test]
    fn films_and_songs_keep_to_themselves() {
        let names = ["b10.mkv", "song.mp3", "b2.mp4", "b2.srt", "notes.txt"];
        assert_eq!(
            picked(&neighbors("b2.mp4", &names), &names),
            ["b2.mp4", "b10.mkv"]
        );
        assert_eq!(picked(&neighbors("song.mp3", &names), &names), ["song.mp3"]);
        assert_eq!(
            picked(&neighbors("notes.txt", &names), &names),
            ["notes.txt"]
        );
        assert!(neighbors("other.txt", &names).is_empty());
    }

    #[test]
    fn subtitles_belong_to_the_film_with_their_name() {
        let names = [
            "film.srt",
            "Film.en.srt",
            "Film_de.ass",
            "Film - Arabic.srt",
            "Film (fr).vtt",
            "Film English forced.srt",
            "Film 2.srt",
            "Film 2.en.srt",
            "Film Is Over.srt",
            "Films.srt",
            "Film.mkv",
            "Other.srt",
        ];
        assert_eq!(
            picked(&subtitles("Film.mkv", &names, NONE), &names),
            [
                "film.srt",
                "Film (fr).vtt",
                "Film - Arabic.srt",
                "Film English forced.srt",
                "Film.en.srt",
                "Film_de.ass"
            ]
        );
        assert_eq!(
            picked(&subtitles("Film 2.mkv", &names, NONE), &names),
            ["Film 2.srt", "Film 2.en.srt"]
        );
        assert!(holds_subtitles("Subs") && !holds_subtitles("Extras"));
    }

    #[test]
    fn a_film_leaves_the_subtitles_of_another_one_alone() {
        let names = ["Alien.mkv", "Alien.3.mkv", "Alien.3.srt", "Alien.1979.srt"];
        assert_eq!(
            picked(&subtitles("Alien.mkv", &names, NONE), &names),
            ["Alien.1979.srt"]
        );
        assert_eq!(
            picked(&subtitles("Alien.3.mkv", &names, NONE), &names),
            ["Alien.3.srt"]
        );
    }

    #[test]
    fn a_folder_for_subtitles_belongs_to_the_only_film() {
        let below = [
            "2_English.srt",
            "SDH.eng.HI.srt",
            "Movie.2010.fr.srt",
            "a.txt",
        ];
        let all = [
            "Movie.2010.mp4",
            "a.nfo",
            below[0],
            below[1],
            below[2],
            below[3],
        ];
        assert_eq!(
            picked(&subtitles(all[0], &all[..2], &below), &all),
            ["2_English.srt", "Movie.2010.fr.srt", "SDH.eng.HI.srt"]
        );
        // Nobody knows which of two films a language alone is for.
        let two = ["Movie.2010.mp4", "Other.mkv"];
        assert_eq!(subtitles(two[0], &two, &below), [4]);
    }

    #[test]
    fn the_name_of_subtitles_says_their_language() {
        let of = |name| language("Film.mkv", name);
        assert_eq!(of("Film.en.srt"), Some("en"));
        assert_eq!(of("Film.eng.forced.srt"), Some("en"));
        assert_eq!(of("Film - Français.srt"), Some("fr"));
        assert_eq!(of("Film_ger.ass"), Some("de"));
        assert_eq!(of("Film.en.hi.srt"), Some("en"));
        assert_eq!(of("Film.hi.srt"), Some("hi"));
        assert_eq!(of("Film.srt"), None);
        assert_eq!(of("Film.final.srt"), None);
        assert_eq!(of("Other.en.srt"), None);
        // From a folder for subtitles.
        assert_eq!(of("2_English.srt"), Some("en"));
        assert_eq!(of("SDH.eng.HI.srt"), Some("en"));
        assert_eq!(of("It Follows.srt"), None);
        assert_eq!(of("2.srt"), None);
    }

    #[test]
    fn a_region_is_no_language() {
        let of = |name| language("Film.mkv", name);
        assert_eq!(of("Film.fr-CA.srt"), Some("fr"));
        assert_eq!(of("Film.es_AR.srt"), Some("es"));
        assert_eq!(of("Film.es-419.srt"), Some("es"));
        assert_eq!(of("Film.pt-BR.forced.srt"), Some("pt"));
        assert_eq!(of("Film.zh-Hant.srt"), Some("zh"));
        assert_eq!(of("Film.en-hi.srt"), Some("en"));
        let names = ["Film (pt-BR).srt", "Film - zh-Hans.srt", "Film 1999.srt"];
        assert_eq!(subtitles("Film.mkv", &names, NONE), [0, 1]);
    }

    #[test]
    fn only_the_next_episode_follows() {
        assert!(follows("Show.S01E02.1080p.mkv", "show s01e03.mkv"));
        assert!(follows("Show S01E10.mkv", "Show S02E01.mkv"));
        assert!(follows("Show 1x09.avi", "Show 1x10.avi"));
        assert!(follows("Talk - Part 1.mp4", "Talk - Part 2.mp4"));
        assert!(follows("Episode 9.mp4", "Episode 10.mp4"));
        assert!(follows("Show E05.mkv", "Show E06.mkv"));
        assert!(follows(
            "[Group] Series - 05 (1080p) [ABCD].mkv",
            "[Group] Series - 06 (1080p) [0123].mkv"
        ));
        assert!(follows("Show - Extras - 9.mkv", "Show - Extras - 10.mkv"));
        assert!(!follows(
            "Show - Extras - 9.mkv",
            "Show - Trailers - 10.mkv"
        ));
        assert!(!follows("Film - 1979.mkv", "Film - 1986.mkv"));
        assert!(!follows("Vitamin E 1.mp4", "Vitamin E 2.mp4"));
        assert!(!follows("Show S01E02.mkv", "Show S01E01.mkv"));
        assert!(!follows("Show S01E02.mkv", "Other S01E03.mkv"));
        assert!(!follows("Beach 1.mov", "Beach 2.mov"));
        assert!(!follows("Test 1920x1080.mp4", "Test 1920x1200.mp4"));
        assert!(!follows("Parts 1.mp4", "Parts 2.mp4"));
    }
}
