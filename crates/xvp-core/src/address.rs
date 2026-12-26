//! Absolute addresses from the references in a manifest, by RFC 3986.

/// The address of `reference` in a document that came from `base`. Fragments
/// never reach a server and are left out. None if the base has no hierarchy.
pub fn resolve(base: &str, reference: &str) -> Option<String> {
    let whole = |text: &str| text.split('#').next().unwrap_or_default().to_owned();
    let reference = whole(reference.trim());
    if scheme(&reference).is_some() {
        return Some(reference);
    }
    let base = whole(base.trim());
    let scheme = scheme(&base)?;
    if reference.is_empty() {
        return Some(base);
    }
    if reference.starts_with("//") {
        return Some(format!("{scheme}:{reference}"));
    }
    let rest = base[scheme.len() + 1..].strip_prefix("//")?;
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let path = path.split('?').next().unwrap_or_default();
    let (target, query) = match reference.split_once('?') {
        Some((target, query)) => (target, Some(query)),
        None => (&*reference, None),
    };
    let path = if target.is_empty() {
        path.to_owned()
    } else if target.starts_with('/') {
        plain(target)
    } else {
        let folder = path.rfind('/').map_or("", |at| &path[..at]);
        plain(&format!("{folder}/{target}"))
    };
    let query = query.map_or(String::new(), |query| format!("?{query}"));
    Some(format!("{scheme}://{authority}{path}{query}"))
}

/// The address of `reference`, if a document from `base` may refer to it. One
/// from a server must not reach into the device that plays it.
pub(crate) fn follow(base: &str, reference: &str) -> Option<String> {
    let address = resolve(base, reference)?;
    let is = |name: &str| scheme(&address).is_some_and(|own| own.eq_ignore_ascii_case(name));
    let open = is("https") || is("http") || is("data");
    (open || scheme(base.trim()).is_some_and(is)).then_some(address)
}

/// Put parameters behind an address, in place of any with the same names.
pub(crate) fn with_query(address: &str, parameters: &[(&str, String)]) -> String {
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let old = query.split('&').filter(|item| {
        let name = item.split('=').next();
        !item.is_empty() && !parameters.iter().any(|(own, _)| Some(*own) == name)
    });
    let new = parameters
        .iter()
        .map(|(name, value)| format!("{name}={value}"));
    let all: Vec<_> = old.map(str::to_owned).chain(new).collect();
    let mark = if all.is_empty() { "" } else { "?" };
    format!("{path}{mark}{}", all.join("&"))
}

/// The same address on another host, which can name a port.
pub(crate) fn with_host(address: &str, host: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let path = &rest[rest.find(['/', '?']).unwrap_or(rest.len())..];
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    let valid = !host.is_empty() && host.chars().all(plain);
    valid.then(|| format!("{scheme}://{host}{path}"))
}

/// Text as a part of a query.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

/// Names of files that say nothing about the show.
const COMMON: [&str; 7] = [
    "index", "main", "manifest", "master", "playlist", "stream", "video",
];

/// What to call something at this path until it says so itself: the name of the file, or
/// of its folder if many files have that name. None if the server is a better name.
///
/// A title is on the screen and in lists, and a path can hold a password or a token. So a
/// folder counts only if it is the only one, and nothing counts that looks like a code.
/// Files of the device are shown as they are. The path is without `%` codes.
pub fn title(path: &str, is_local: bool) -> Option<&str> {
    // A path that ends with a slash has no file.
    let (folders, file) = path.rsplit_once('/').unwrap_or(("", path));
    if is_local {
        return path.rsplit('/').find(|name| !name.is_empty()).map(stem);
    }
    let name = stem(file);
    let common = COMMON.iter().any(|own| own.eq_ignore_ascii_case(name));
    if name.chars().nth(1).is_some() && !common {
        return Some(name).filter(|name| !is_code(name));
    }
    let mut folders = folders.split('/').filter(|name| !name.is_empty());
    let folder = stem(folders.next()?);
    let named = folder.chars().nth(1).is_some() && !is_code(folder);
    (folders.next().is_none() && named).then_some(folder)
}

/// A name without its extension.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, end))
            if !stem.is_empty() && !end.is_empty() && !end.contains(char::is_whitespace) =>
        {
            stem
        }
        _ => name,
    }
}

/// Whether this looks like something that a machine made up.
fn is_code(name: &str) -> bool {
    let digit = |text: &str| text.contains(|c: char| c.is_ascii_digit());
    let runs = name.split(|c: char| !c.is_alphanumeric());
    // Words of other scripts can be long, and take more bytes than they have letters.
    let long = |run: &str| run.is_ascii() && (run.len() >= 24 || run.len() >= 16 && digit(run));
    let hex = |c: char| c.is_ascii_hexdigit() || c == '-';
    runs.into_iter().any(long) || name.len() >= 16 && digit(name) && name.chars().all(hex)
}

fn scheme(address: &str) -> Option<&str> {
    let (scheme, _) = address.split_once(':')?;
    let mut letters = scheme.bytes();
    let valid = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.');
    (letters.next()?.is_ascii_alphabetic() && letters.all(valid)).then_some(scheme)
}

/// An absolute path without its `.` and `..` steps.
fn plain(path: &str) -> String {
    let mut steps: Vec<&str> = Vec::new();
    let mut open = false;
    for step in path.split('/').skip(1) {
        open = matches!(step, "." | "..");
        match step {
            "." => (),
            ".." => {
                steps.pop();
            }
            _ => steps.push(step),
        }
    }
    let end = if open && !steps.is_empty() { "/" } else { "" };
    format!("/{}{end}", steps.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_of_the_standard_resolve() {
        for (reference, expected) in [
            ("g:h", "g:h"),
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q"),
            ("g#s", "http://a/b/c/g"),
            (";x", "http://a/b/c/;x"),
            ("", "http://a/b/c/d;p?q"),
            (".", "http://a/b/c/"),
            ("..", "http://a/b/"),
            ("../g", "http://a/b/g"),
            ("../..", "http://a/"),
            ("../../../g", "http://a/g"),
            ("/../g", "http://a/g"),
            ("g.", "http://a/b/c/g."),
            ("./g/.", "http://a/b/c/g/"),
            ("g/../h", "http://a/b/c/h"),
            ("g?y/../x", "http://a/b/c/g?y/../x"),
        ] {
            let actual = resolve("http://a/b/c/d;p?q", reference);
            assert_eq!(actual.as_deref(), Some(expected), "{reference}");
        }
    }

    #[test]
    fn a_secret_in_a_path_is_no_title() {
        for (path, name) in [
            ("/films/Night Signal.mp4", Some("Night Signal")),
            ("/live/user/pass/104.ts", Some("104")),
            ("/night-signal/master.m3u8", Some("night-signal")),
            ("/night-signal.ism/Manifest", Some("night-signal")),
            ("/Season 1. The night", Some("Season 1. The night")),
            (
                "/films/night-signal-2024-episode-12.mp4",
                Some("night-signal-2024-episode-12"),
            ),
            // A letter of these takes two or three bytes.
            ("/films/千と千尋の神隠し2.mp4", Some("千と千尋の神隠し2")),
            ("/films/Преступление 2.mkv", Some("Преступление 2")),
            // The folder can be a password, and the one above it a name.
            ("/live/viewer/summer/index.m3u8", None),
            ("/live/viewer/summer/", None),
            ("/hls/summer/PLAYLIST.m3u8", None),
            ("/0f1e2d3c4b5a6978/index.m3u8", None),
            ("/a/0f1e2d3c4b5a69788796a5b4c3d2e1f0", None),
            ("/a/550e8400-e29b-41d4-a716-446655440000.ts", None),
            (
                "/a/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIi.c2ln",
                None,
            ),
            ("/index.m3u8", None),
            ("/", None),
            ("", None),
        ] {
            assert_eq!(title(path, false), name, "{path}");
        }
        // Nobody else sees these.
        let film = "/films/viewer/0f1e2d3c4b5a6978.mkv";
        assert_eq!(title(film, true), Some("0f1e2d3c4b5a6978"));
        assert_eq!(title("/films/index.mp4", true), Some("index"));
        assert_eq!(title("/films/.hidden/", true), Some(".hidden"));
        assert_eq!(title("/", true), None);
    }

    #[test]
    fn a_host_alone_and_an_address_without_a_hierarchy() {
        let at = |base, reference| resolve(base, reference);
        assert_eq!(at("https://a", "g").as_deref(), Some("https://a/g"));
        assert_eq!(at("https://a?q", "g").as_deref(), Some("https://a/g"));
        assert_eq!(at("https://a/b", "data:,x").as_deref(), Some("data:,x"));
        assert_eq!(at("data:,x", "g"), None);
        assert_eq!(at("folder/list", "g"), None);
    }

    #[test]
    fn a_server_cannot_refer_to_files_of_the_device() {
        let at = |base, reference| follow(base, reference).is_some();
        assert!(at("https://a/b", "http://c/d"));
        assert!(at("https://a/b", "data:,x"));
        assert!(!at("https://a/b", "file:///etc/passwd"));
        assert!(!at("https://a/b", "blob:https://a/1"));
        // A film that was stored on the device can.
        assert!(at("file:///films/list", "part"));
        assert!(at("file:///films/list", "https://a/key"));
    }

    #[test]
    fn parameters_replace_their_own_kind() {
        let two = [("n", "7".to_owned()), ("p", "0".to_owned())];
        assert_eq!(with_query("http://a/b", &two), "http://a/b?n=7&p=0");
        assert_eq!(
            with_query("http://a/b?t=1&n=6", &two),
            "http://a/b?t=1&n=7&p=0"
        );
        assert_eq!(with_query("http://a/b?", &[]), "http://a/b");
        assert_eq!(encode("\"a b\"/é"), "%22a%20b%22%2F%C3%A9");
    }

    #[test]
    fn a_host_can_be_replaced() {
        let on = |address, host| with_host(address, host);
        let (from, to) = ("https://a:81/b/c?d=//e", "f.test:82");
        assert_eq!(on(from, to).as_deref(), Some("https://f.test:82/b/c?d=//e"));
        assert_eq!(on("https://a?b", "c").as_deref(), Some("https://c?b"));
        for wrong in ["", "a/b", "me@a", "a?b"] {
            assert_eq!(on(from, wrong), None);
        }
        assert_eq!(on("data:,x", "a"), None);
    }
}
