use super::*;
use crate::media::renewal::Renewal;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
};

fn fixture() -> (TcpListener, Url) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/clip", listener.local_addr().unwrap())).unwrap();
    listener.set_nonblocking(true).unwrap();
    (listener, url)
}

fn serve(listener: &TcpListener, response: &str) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let lines = BufReader::new(&stream)
        .lines()
        .map(|line| line.unwrap().to_ascii_lowercase())
        .take_while(|line| !line.is_empty())
        .collect();
    write!(
        stream,
        "HTTP/1.1 {response}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
    lines
}

fn client(url: &Url, renewal: &Arc<Renewal>) -> Client {
    let options = Options {
        renewal: Some(renewal.clone()),
        renew_bearer: true,
        headers: [("AUTHORIZATION".into(), "Bearer expired".into())].into(),
        request_timeout_ms: Some(1200),
        ..Default::default()
    };
    Client::new(url, Arc::new(options), Arc::new(AtomicBool::new(false)))
}

#[test]
fn retry_preserves_range_without_duplicate_fields_or_cross_origin_leaks() {
    let (a, url) = fixture();
    let (b, other) = fixture();
    let renewal = Arc::new(Renewal::default());
    let client = client(&url, &renewal);
    thread::scope(|scope| {
        let task = scope.spawn(|| client.get(&url, Some("bytes=12-20".into())));
        let original = serve(&a, "401 Unauthorized");
        assert!(
            original
                .iter()
                .any(|v| v == "authorization: bearer expired")
        );
        let end = Instant::now() + Duration::from_secs(2);
        while !renewal.poll() {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(renewal.answer(b"new-value"));
        let retry = serve(&a, &format!("302 Found\r\nLocation: {other}"));
        let redirected = serve(&b, "401 Unauthorized");
        for request in [&original, &retry, &redirected] {
            assert!(request.iter().any(|v| v == "range: bytes=12-20"));
        }
        let fields: Vec<_> = retry
            .iter()
            .filter(|v| v.starts_with("authorization:"))
            .collect();
        assert_eq!(fields, ["authorization: bearer new-value"]);
        assert!(!redirected.iter().any(|v| v.starts_with("authorization:")));
        assert_eq!(task.join().unwrap().err(), Some(401));
        assert!(!renewal.poll());
    });
}

#[test]
fn redirects_and_retry_after_do_not_prompt_the_host() {
    for redirect in [false, true] {
        let (a, url) = fixture();
        let (b, other) = fixture();
        let renewal = Arc::new(Renewal::default());
        let client = client(&url, &renewal);
        thread::scope(|scope| {
            let task = scope.spawn(|| client.get(&url, None));
            if redirect {
                serve(&a, &format!("307 Redirect\r\nLocation: {other}"));
                let request = serve(&b, "401 Unauthorized");
                assert!(!request.iter().any(|v| v.starts_with("authorization:")));
            } else {
                serve(&a, "401 Unauthorized\r\nRetry-After: 30");
            }
            assert_eq!(task.join().unwrap().err(), Some(401));
            assert!(!renewal.poll());
            assert!(!renewal.requested());
        });
    }
}
