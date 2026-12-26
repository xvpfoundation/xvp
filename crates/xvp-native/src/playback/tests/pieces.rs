//! One file whose samples lie in pieces, as recorders and web players leave them behind.

use super::{
    assert_plain,
    clip::{Shape, piece, setup},
    source,
    world::{Reply, World, ms},
};
use crate::playback::{Event, Fetch, Lane, Source, Status};
use xvp_core::engine::Preferences;

/// How long the film is, in milliseconds.
const LENGTH: i64 = 40_000;

fn film() -> Vec<u8> {
    let shape = Shape {
        pictures: Some(5_000),
        sound: true,
        captions: false,
        mark: 1,
    };
    let starts = (0..LENGTH).step_by(2_000);
    let pieces = starts.map(|start| piece(shape, start, start + 2_000, true));
    let pieces: Vec<_> = pieces.collect();
    [setup(shape), pieces.concat()].concat()
}

/// A server that does not say how large the file is, unless somebody asks for nothing
/// else.
fn open() -> World {
    let film = film();
    let answer = move |fetch: &Fetch, _| match fetch.range {
        Some((first, _)) if first >= film.len() as u64 => Reply::status(416),
        Some((first, last)) => {
            let last = (last as usize).min(film.len() - 1);
            Reply {
                status: 206,
                ..Reply::ok(film[first as usize..=last].to_vec())
            }
        }
        None => Reply::ok(film.clone()),
    };
    let source = Source {
        address: "https://a.test/film.mp4".to_owned(),
        ..source()
    };
    World::new(source, Preferences::default(), answer)
}

/// The picture on the screen is the one of the position.
fn assert_true(world: &World) {
    assert!(!world.seen.is_empty());
    for (position, label) in &world.seen {
        let late = *position - label.at;
        assert!(late >= ms(-2) && late <= ms(60), "{label:?} {position:?}");
    }
}

#[test]
fn a_file_in_pieces_plays_to_its_end_and_once_more_without_the_server() {
    let mut world = open();
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_plain(&world);
    assert_true(&world);
    assert_eq!(world.seen.len(), 1000);
    // Each of the twenty pieces takes a look, and the media comes in larger ones.
    let requests = world.requests.len();
    assert!(requests < 20 + 12, "{}", world.story());
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    assert_eq!(world.seen.len(), 2000);
    assert_eq!(world.requests.len(), requests, "{}", world.story());
}

#[test]
fn a_viewer_moves_through_a_file_in_pieces_and_an_output_loses_what_it_has() {
    let mut world = open();
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(1.);
    for to in [30_000, 500, 39_000, 12_345] {
        world.send(Event::Seek(ms(to)));
        world.until("playback", World::is_playing);
        assert!(world.position() >= ms(to) && world.position() < ms(to + 500));
        world.run(0.3);
    }
    for lane in Lane::ALL {
        world.lose(lane);
        world.run(1.);
        assert!(world.is_playing());
    }
    world.until("the end", |world| world.status() == Status::Ended);
    assert_true(&world);
}
