use super::*;
use xvp_core::download::{MAX_READ, STATE};

const ADDRESS: &str = "https://a.test/film.mp4";

fn answer(status: u32, length: i64) -> Answer {
    Answer {
        length,
        wait_ms: -1,
        status,
        ..Answer::default()
    }
}

#[test]
fn only_what_was_asked_for_counts() {
    let part = Some("bytes 100-199/1000");
    let asked = Some((100, 199));
    let good = |answer: &Answer, range, asked, bytes, is_file| {
        judge(answer, range, asked, bytes, is_file).map_err(|failure| match failure {
            Failure::Status(status) => status,
            Failure::Damaged => 0,
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(
        good(&answer(206, 100), part, asked, 100, true),
        Ok(Some(1000))
    );
    // Another part, and less than the server said.
    assert_eq!(
        good(&answer(206, 100), part, Some((0, 99)), 100, true),
        Err(0)
    );
    assert_eq!(good(&answer(206, 100), part, asked, 60, true), Err(0));
    // The end of a text can come sooner. A file has to have all of it.
    let end = Some("bytes 100-149/150");
    assert_eq!(good(&answer(206, 50), end, asked, 50, false), Ok(Some(150)));
    assert_eq!(good(&answer(206, 50), end, asked, 50, true), Err(0));
    // The system went on by itself in the middle, and only the last answer is left.
    let rest = Some("bytes 160-199/1000");
    assert_eq!(
        good(&answer(206, 40), rest, asked, 100, true),
        Ok(Some(1000))
    );
    assert_eq!(good(&answer(206, 40), rest, asked, 40, true), Err(0));
    assert_eq!(good(&answer(206, 40), rest, asked, 40, false), Err(0));
    let rest = Some("bytes 600-999/1000");
    assert_eq!(
        good(&answer(206, 400), rest, None, 1000, true),
        Ok(Some(1000))
    );
    assert_eq!(good(&answer(206, 400), rest, None, 400, true), Err(0));
    assert_eq!(good(&answer(206, 400), rest, None, 0, true), Err(0));
    // A server that knows no parts.
    assert_eq!(
        good(&answer(200, 1000), None, Some((0, 99)), 1000, false),
        Ok(None)
    );
    assert_eq!(
        good(&answer(200, 1000), None, Some((0, 99)), 1000, true),
        Err(200)
    );
    assert_eq!(good(&answer(200, 1000), None, asked, 1000, false), Err(200));
    assert_eq!(
        good(&answer(200, 1000), None, None, 1000, true),
        Ok(Some(1000))
    );
    assert_eq!(good(&answer(200, -1), None, None, 1000, true), Ok(None));
    assert_eq!(good(&answer(404, 9), None, None, 9, true), Err(404));
}

#[test]
fn a_server_that_is_busy_says_for_how_long() {
    let mut busy = answer(503, 0);
    busy.wait_ms = 2000;
    let wait = Duration::from_secs(2);
    assert_eq!(refusal(&busy), Failure::Busy { status: 503, wait });
}

#[expect(unsafe_code, reason = "what a step lends is valid until the next one")]
fn read(text: Text) -> String {
    // SAFETY: nobody asked for another step yet.
    unsafe { text.read() }.unwrap_or_default().to_owned()
}

#[test]
fn a_host_is_led_to_a_film_that_it_can_find_again() {
    let mut plan = Plan::new(Download::new(ADDRESS, Wishes::default()));
    let mut folder = Vec::new();
    loop {
        let step = plan.next(Duration::ZERO);
        let name = read(step.name);
        match step.kind {
            1 => {
                assert_eq!((read(step.address).as_str(), step.first), (ADDRESS, 0));
                let body = vec![1; usize::try_from(step.last).unwrap() + 1];
                plan.attempt(|d| d.received(&name, &body, ADDRESS, Some(20_000_000)));
            }
            2 => {
                assert_eq!(step.reason, 1);
                let bytes = u64::try_from(step.last - step.first).unwrap() + 1;
                plan.attempt(|d| d.stored(&name, bytes, Some(20_000_000)));
            }
            3 => folder.push((name, plan.data.clone())),
            6 => break,
            kind => panic!("{kind}"),
        }
    }
    let (name, state) = folder.last().unwrap();
    assert_eq!(name, STATE);
    let offline = Offline::read(state).unwrap().unwrap();
    let mut name = [0; NAME];
    // At a border, the rest is in the next file.
    let piece = 16 * 1024 * 1024;
    let place = find(&offline, ADDRESS, piece - 10, piece + 10, &mut name);
    assert_eq!((place.known, place.total), (1, 20_000_000));
    assert_eq!((place.first, place.count), (piece - 10, 10));
    assert!(place.name > 0);
    let place = find(&offline, ADDRESS, piece, piece + 10, &mut name);
    assert_eq!((place.first, place.count), (0, 11));
    let place = find(&offline, ADDRESS, 20_000_000, 20_000_010, &mut name);
    assert_eq!((place.known, place.count), (1, 0));
    let place = find(&offline, "https://a.test/other.mp4", 0, 10, &mut name);
    assert_eq!(place.known, 0);
}

#[test]
fn an_error_has_a_code_and_a_status() {
    let mut plan = Plan::new(Download::new(ADDRESS, Wishes::default()));
    // The state comes first.
    assert_eq!(plan.next(Duration::ZERO).kind, 3);
    let name = read(plan.next(Duration::ZERO).name);
    plan.attempt(|d| d.failed(&name, Failure::Status(404), Duration::ZERO));
    let step = plan.next(Duration::ZERO);
    assert_eq!(step.kind, 5);
    let words: serde_json::Value = serde_json::from_str(&read(step.data)).unwrap();
    assert_eq!(
        (&words["code"], &words["status"]),
        (&json!("http"), &json!(404))
    );
}

#[test]
fn the_header_knows_the_same_numbers() {
    let header = include_str!("../../include/XVPBridge.h");
    assert!(header.contains(&format!("XVP_DOWNLOAD_STATE \"{STATE}\"")));
    assert!(header.contains(&format!("XVP_DOWNLOAD_NAME {NAME}")));
    assert!(header.contains(&format!("XVP_DOWNLOAD_READ {MAX_READ}")));
}
