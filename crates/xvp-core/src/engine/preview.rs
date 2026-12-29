//! Pictures for the timeline. They load apart from playback and never hold it up.

use super::{
    Attempt, Command, Failure, Outbox, Picture, Purpose, RequestId, View,
    list::{Item, ROUNDING, Rendition},
    routes::Routes,
};
use crate::{
    adaptive::{Resource, hls::Tiles},
    time::Time,
};
use std::time::Duration;

/// The largest image or piece of video to load for one picture.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// A picture is good enough for a moment this close to what it shows. A live
/// stream moves on while the viewer looks for a place.
const NEAR: Time = Time::from_millis(2_000);
/// Try this often. The viewer has moved on by then.
const TRIES: u32 = 2;

/// Where the pictures of a stream come from.
pub(super) struct Source {
    pub media: Rendition,
    /// An HLS image playlist. DASH can have a different kind in each period.
    pub images: bool,
    /// Each piece of video starts with the only picture that it has.
    pub single: bool,
    /// The grid in the images of each part. HLS says that in its playlist.
    pub tiles: Vec<Option<Tiles>>,
}

/// What the host has or is about to have.
struct Object {
    resource: Resource,
    attempt: Attempt,
    stored: Option<RequestId>,
}

/// The piece of media that shows the wanted moment.
struct Piece {
    setup: Option<Object>,
    media: Object,
    /// Where it lies on the timeline.
    span: (Time, Time),
    image: bool,
    tiles: Option<Tiles>,
}

/// The pictures of a stream, and the one that the viewer wants to see.
#[derive(Default)]
pub(super) struct Previews {
    source: Option<Source>,
    wanted: Option<Time>,
    reading: Option<Attempt>,
    piece: Option<Piece>,
}

impl Object {
    fn new(resource: Resource, now: Duration) -> Self {
        Self {
            resource,
            attempt: Attempt::new(now),
            stored: None,
        }
    }

    fn due(&self) -> Option<Duration> {
        self.attempt.due().filter(|_| self.stored.is_none())
    }

    fn cancel(&self) -> Option<Command> {
        self.attempt.flight.or(self.stored).map(Command::Cancel)
    }
}

impl Piece {
    fn objects(&mut self) -> impl Iterator<Item = &mut Object> {
        self.setup.iter_mut().chain([&mut self.media])
    }

    fn due(&self) -> Option<Duration> {
        let setup = self.setup.as_ref().and_then(Object::due);
        setup.into_iter().chain(self.media.due()).min()
    }

    fn is_here(&self) -> bool {
        let setup = self.setup.as_ref();
        self.media.stored.is_some() && setup.is_none_or(|setup| setup.stored.is_some())
    }

    /// Which part of it to draw for a moment.
    fn view(&self, source: &Source, at: Time) -> View {
        let into = (at - self.span.0).max(Time::ZERO);
        if source.images || self.image {
            return cell(self.tiles, into, self.span.1 - self.span.0);
        }
        View::Frame {
            setup: self.setup.as_ref().and_then(|setup| setup.stored),
            at: if source.single {
                Time::ZERO
            } else {
                into.min(self.span.1 - self.span.0)
            },
        }
    }
}

/// The picture of a grid that shows a moment this far into an image. DASH spreads
/// the pictures over the segment, and HLS says how long each of them lasts.
fn cell(tiles: Option<Tiles>, into: Time, length: Time) -> View {
    let (columns, rows) = tiles.map_or((1, 1), |t| (t.columns.max(1), t.rows.max(1)));
    let count = i64::from(columns) * i64::from(rows);
    let stated = tiles.and_then(|tiles| tiles.duration);
    let each = stated.map_or(length.units() / count, Time::units).max(1);
    let index = ((into + ROUNDING).units() / each).clamp(0, count - 1);
    // It is less than a product of two numbers of this size.
    let (row, column) = (index / i64::from(columns), index % i64::from(columns));
    let number = |n: i64| u32::try_from(n).unwrap_or_default();
    View::Cell {
        column: number(column),
        row: number(row),
        columns,
        rows,
    }
}

impl Previews {
    /// Take in where a manifest has pictures. A newer one replaces what was there.
    pub fn adopt(&mut self, source: Option<Source>) {
        self.source = source;
    }

    /// Follow the viewer along the timeline.
    pub fn want(&mut self, at: Option<Time>, out: &mut Outbox) {
        self.wanted = at;
        if at.is_none() {
            self.drop_reading(out);
            if self.piece.as_ref().is_some_and(|piece| !piece.is_here()) {
                self.drop_piece(out);
            }
        }
    }

    fn drop_piece(&mut self, out: &mut Outbox) {
        for object in self.piece.take().iter_mut().flat_map(Piece::objects) {
            out.extend(object.cancel());
        }
    }

    fn drop_reading(&mut self, out: &mut Outbox) {
        let flight = self.reading.take().and_then(|reading| reading.flight);
        out.extend(flight.map(Command::Cancel));
    }

    /// Answer that there is no picture, if somebody still waits for one.
    fn give_up(&mut self, out: &mut Outbox) {
        self.drop_reading(out);
        self.drop_piece(out);
        if self.wanted.take().is_some() {
            out.push(Command::Preview(None));
        }
    }

    /// When this wants to do something.
    pub fn due(&self) -> Option<Duration> {
        self.wanted?;
        let reading = self.reading.as_ref().and_then(Attempt::due);
        let piece = self.piece.as_ref().and_then(Piece::due);
        reading.into_iter().chain(piece).min()
    }

    /// Load what shows the wanted moment. Without pictures of its own, a stream
    /// shows its cheapest quality that is known, one of `qualities`.
    pub fn request(
        &mut self,
        (qualities, current): (&[Rendition], &Rendition),
        routes: &Routes,
        out: &mut Outbox,
        now: Duration,
    ) {
        let Some(at) = self.wanted else {
            return;
        };
        let Some(source) = &mut self.source else {
            return self.give_up(out);
        };
        routes.guide(&mut source.media);
        if let Some(playlist) = source.media.playlist() {
            let old = source.media.due().is_some_and(|at| at <= now);
            if old || !source.media.is_read() {
                let (path, _) = playlist.request(true, now);
                let reading = self.reading.get_or_insert_with(|| Attempt::new(now));
                if reading.due().is_some_and(|at| at <= now) {
                    let from = Resource { path, range: None };
                    out.fetch(reading, from, Purpose::Playlist, None);
                }
                return;
            }
        }
        // A DASH period without previews borrows the lowest readable video
        // directly, without copying its entire index.
        let mut media = &source.media;
        if media.playlist().is_none() && media.parts.len() != current.parts.len() {
            let start = current.parts[current.locate(at + ROUNDING).part].start;
            let listed = media.parts.binary_search_by_key(&start, |part| part.start);
            if listed.is_err() {
                let Some(known) = qualities.iter().find(|q| q.is_read()) else {
                    return self.give_up(out);
                };
                media = known;
            }
        }
        // A live playlist has a timeline of its own. Only what plays now is sure to
        // be where the viewer sees it.
        let shift = if media.is_live() {
            media.behind(current, at)
        } else {
            Some(Time::ZERO)
        };
        let item = shift.and_then(|shift| {
            // A DASH preview must not skip to a later segment when playback
            // failed to load the one that contains the requested picture.
            let target = at + shift + ROUNDING;
            let place = if media.playlist().is_some() {
                media.entry(target)
            } else {
                media.locate(target)
            };
            let item = media.get(place).ok()?;
            let start = item.segment.start - shift;
            let end = start + item.segment.duration;
            if at < start - NEAR || at > end + NEAR {
                return None;
            }
            let stated = source.tiles.get(place.part).copied().flatten();
            let tiles = stated.or_else(|| media.playlist()?.window()?.tiles);
            let small = |resource: &Resource| {
                let size = resource.range.map(|(first, last)| last - first);
                size.is_none_or(|size| size < MAX_BYTES)
            };
            let open = item.media_lock.is_none() && item.setup_lock.is_none();
            let fits = small(&item.media) && item.setup.as_ref().is_none_or(small);
            (open && fits).then_some((item, start, tiles))
        });
        let Some((item, start, tiles)) = item else {
            return self.give_up(out);
        };
        self.load(item, start, tiles, out, now);
        let Some(piece) = &mut self.piece else {
            return;
        };
        for object in piece.objects() {
            if object.due().is_some_and(|at| at <= now) {
                let from = object.resource.clone();
                out.fetch(&mut object.attempt, from, Purpose::Preview, None);
            }
        }
        self.show(out);
    }

    /// Commit to a piece of media, unless it is the one that is here or coming.
    fn load(
        &mut self,
        item: Item,
        start: Time,
        tiles: Option<Tiles>,
        out: &mut Outbox,
        now: Duration,
    ) {
        let span = (start, start + item.segment.duration);
        if let Some(piece) = &mut self.piece
            && piece.media.resource == item.media
        {
            (piece.span, piece.tiles) = (span, tiles);
            return;
        }
        // Most pieces share the setup of the one before.
        let old = self.piece.as_mut();
        let shared = old.and_then(|old| {
            let same = |object: &mut Object| Some(&object.resource) == item.setup.as_ref();
            old.setup.take_if(same)
        });
        self.drop_piece(out);
        let setup = item.setup.map(|resource| Object::new(resource, now));
        self.piece = Some(Piece {
            setup: shared.or(setup),
            media: Object::new(item.media, now),
            span,
            image: item.mime.starts_with("image"),
            tiles,
        });
    }

    /// Answer once everything is here.
    fn show(&mut self, out: &mut Outbox) {
        let here = self.piece.as_ref().filter(|piece| piece.is_here());
        if let (Some(at), Some(piece), Some(source)) = (self.wanted, here, &self.source)
            && let Some(media) = piece.media.stored
        {
            let view = piece.view(source, at);
            self.wanted = None;
            out.push(Command::Preview(Some(Picture { media, view })));
        }
    }

    /// Take in a playlist that arrived. False if this did not ask for it.
    pub fn received(&mut self, id: RequestId, body: &[u8], address: &str, now: Duration) -> bool {
        let mine = |reading: &mut Attempt| reading.flight == Some(id);
        if self.reading.take_if(mine).is_none() {
            return false;
        }
        let source = self.source.as_mut();
        let text = String::from_utf8_lossy(body);
        let playlist = source.and_then(|source| source.media.playlist_mut());
        let read = playlist.map(|list| list.accept(&text, address, now));
        if !matches!(read, Some(Ok(true))) {
            self.source = None;
        }
        true
    }

    /// Take note of a finished download. False if this did not ask for it.
    pub fn stored(&mut self, id: RequestId) -> bool {
        let mut objects = self.piece.iter_mut().flat_map(Piece::objects);
        let object = objects.find(|object| object.attempt.flight == Some(id));
        let Some(object) = object else {
            return false;
        };
        object.attempt.flight = None;
        object.stored = Some(id);
        true
    }

    /// Try again, or do without. False if this did not ask for it.
    pub fn failed(
        &mut self,
        id: RequestId,
        failure: Failure,
        out: &mut Outbox,
        now: Duration,
    ) -> bool {
        let objects = self.piece.iter_mut().flat_map(Piece::objects);
        let attempts = objects.map(|object| &mut object.attempt);
        let mut attempts = self.reading.iter_mut().chain(attempts);
        let Some(attempt) = attempts.find(|attempt| attempt.flight == Some(id)) else {
            return false;
        };
        let again = attempt.failed(failure, Time::ZERO, now).is_ok() && attempt.retries < TRIES;
        if !again {
            attempt.flight = None;
            drop(attempts);
            self.give_up(out);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_shows_every_moment_once_from_left_to_right() {
        let ms = Time::from_millis;
        let tiles = |duration| Tiles {
            columns: 3,
            rows: 2,
            duration,
        };
        let place = |tiles, into, length| match cell(tiles, ms(into), ms(length)) {
            View::Cell { column, row, .. } => (column, row),
            View::Frame { .. } => unreachable!(),
        };
        // Six pictures in twelve seconds, and the last one until the end.
        let spread = Some(tiles(None));
        let shown = [0, 1_999, 2_000, 5_000, 6_000, 11_999, 13_000];
        let shown = shown.map(|into| place(spread, into, 12_000));
        let expected = [(0, 0), (1, 0), (1, 0), (2, 0), (0, 1), (2, 1), (2, 1)];
        assert_eq!(shown, expected);
        // An image at the end has empty places.
        let stated = Some(tiles(Some(ms(5_000))));
        assert_eq!(place(stated, 9_000, 12_000), (1, 0));
        assert_eq!(place(None, 9_000, 12_000), (0, 0));
        // A list without lengths.
        assert_eq!(place(spread, 0, 0), (2, 1));
    }
}
