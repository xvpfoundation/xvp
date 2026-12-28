//! Files that another reader reads, on its real thread.

use super::*;
use std::{
    io::{self, ErrorKind, Read},
    sync::mpsc,
};
use xvp_core::file::{Kind, Packing, Track};
use xvp_native::playback::{Bytes, Contents, Reader, Sample};

/// Two seconds of pictures behind three letters.
struct Strange {
    bytes: Option<Box<dyn Bytes>>,
    number: i64,
}

impl Reader for Strange {
    fn open(&mut self, mut bytes: Box<dyn Bytes>) -> io::Result<Contents> {
        let mut name = [0; 3];
        bytes.read_exact(&mut name)?;
        if name != *b"odd" {
            return Err(ErrorKind::Unsupported.into());
        }
        self.bytes = Some(bytes);
        let track = Track {
            kind: Kind::Video,
            codec: "mpeg4",
            language: String::new(),
            title: String::new(),
            enabled: true,
            forced: false,
            description: false,
            hearing_impaired: false,
            commentary: false,
            scale: 1000,
            grain: 1,
            width: 320,
            height: 180,
            rotation: 0,
            mirrored: false,
            aspect: (0, 0),
            rate: 25.,
            bitrate: 0,
            profile: -99,
            level: -99,
            color: None,
            dolby: false,
            sample_rate: 0,
            channels: 0,
            config: Vec::new(),
            records: Vec::new(),
            packing: Packing::Plain,
        };
        Ok(Contents {
            tracks: vec![track],
            end: Some(ms(2_000)),
            ..Contents::default()
        })
    }

    fn select(&mut self, _: &[usize]) {}

    fn seek(&mut self, _: Time) -> io::Result<()> {
        self.number = 0;
        Ok(())
    }

    fn next(&mut self) -> io::Result<Option<Sample>> {
        if self.number == 50 {
            return Ok(None);
        }
        let mut bytes = vec![0; 100];
        self.bytes.as_mut().unwrap().read_exact(&mut bytes)?;
        let present = ms(40 * self.number);
        self.number += 1;
        Ok(Some(Sample {
            track: 0,
            bytes,
            present: Some(present),
            decode: Some(present),
            duration: ms(40),
            key: true,
        }))
    }
}

#[test]
fn a_file_that_only_another_reader_understands_plays() {
    let mut desk = Desk::new();
    let odd = [&b"odd"[..], &[7; 10_000]].concat();
    let addresses = ["file:///film.odd", "https://example.com/film.odd"];
    for address in addresses {
        desk.files.insert(address.to_owned(), odd.clone());
    }
    let nobody = "file:///film.even";
    desk.files.insert(nobody.to_owned(), vec![8; 10_000]);
    let (bell, rings) = mpsc::channel();
    let make = || {
        let reader = Strange {
            bytes: None,
            number: 0,
        };
        Some(Box::new(reader) as Box<dyn Reader>)
    };
    let ring = move || bell.send(()).unwrap_or_default();
    desk.engine.invite(Readers::new(make, ring));
    let wait = |desk: &mut Desk, done: &dyn Fn(&Desk) -> bool| {
        while !done(desk) {
            // The bell is all that wakes the engine, and then it looks at its deadline.
            let rang = rings.recv_timeout(Duration::from_secs(20));
            rang.expect("the bell rings");
            if desk.engine.deadline().is_some_and(|at| at <= desk.now) {
                desk.engine.look(desk.moment(), desk.last(), desk.landed);
                desk.settle();
            }
        }
    };
    for (item, address) in (1..).zip(addresses) {
        desk.send(Command::Open(Box::new(opening(item, address))));
        wait(&mut desk, &|desk| desk.is_ready(item, item));
        assert!(desk.heard(item, 15).is_empty());
    }
    desk.send(Command::Open(Box::new(opening(3, nobody))));
    wait(&mut desk, &|desk| {
        desk.statuses(3).last() == Some(&(3, FAILED))
    });
    assert_eq!(desk.heard(3, 15).len(), 1);
}
