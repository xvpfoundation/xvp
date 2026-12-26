//! Decodes pictures without the device, and paints them.
//!
//! Two threads do that, so that the one which decides never waits: the first decodes ahead,
//! and the second waits for the moment of each picture and copies it to the window. That is
//! what a decoder of the device does as well.

use super::artist::{Artist, Work};
use crate::{
    bell::{Bell, lock},
    canvas::{self, Colors},
    display,
    host::Host,
    landing::Landing,
    log::{self, Level},
    ndk::{self, Window},
    track::unpacked,
    window::Seat,
    wire,
    worker::Tray,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use xvp_core::{
    display::{Display, Orientation},
    file::Track,
};
use xvp_native::{
    contain,
    playback::{Format, Packet},
    render::{Decoder, Fault, Instant, Join, Made, Picture},
};
use xvp_picture::Error;

/// So many packets wait for the decoder, and so many pictures for somebody who takes them.
const AHEAD: usize = 4;
/// The renderer asks for a picture this long before the refresh that shows it.
const EARLY: Duration = Duration::from_millis(4);
/// A picture that comes later than this is worth a line in the log.
const LATE: Duration = Duration::from_millis(100);

/// See the [module](self).
pub struct Easel {
    desk: Arc<Desk>,
    /// None once it is closed.
    hands: Option<Hands>,
    /// Where it paints.
    window: Option<Window>,
    /// What the last packet belongs to.
    format: Arc<Format>,
    fault: Option<Fault>,
    /// Closes it.
    tray: Tray,
}

/// What the threads share with the one that decides.
struct Desk {
    state: Mutex<State>,
    /// Rings when there is something new.
    bell: Arc<Bell>,
}

#[derive(Default)]
struct State {
    /// Counts how often it had to forget everything.
    turn: u32,
    /// So many jobs are not done yet.
    waiting: usize,
    made: VecDeque<Made<Sheet>>,
    fault: Option<Fault>,
    /// How the last picture looks that somebody wanted to see.
    shown: Option<wire::Shape>,
    /// So many pictures were left out since somebody asked, because painting took too long.
    skipped: u64,
    landing: Landing,
}

/// The two threads.
struct Hands {
    jobs: Sender<(u32, Job)>,
    strokes: Sender<Stroke>,
    threads: Vec<JoinHandle<()>>,
}

/// What the first thread does.
enum Job {
    Decode(Packet, i64),
    /// No packet follows for now.
    Finish,
}

/// What the second thread does.
enum Stroke {
    /// Paint there from now on, or nowhere.
    Move(Option<Place>),
    Paint(Arc<xvp_picture::Picture>, Look, Instant),
    /// Leave.
    End,
}

/// A window to paint on. The copy goes first, because the window is free once nobody has the
/// seat any more.
struct Place {
    copy: Window,
    _seat: Seat,
}

/// How a picture has to be shown.
#[derive(Clone, Copy)]
struct Look {
    orientation: Orientation,
    colors: Colors,
    /// How large it is then.
    shape: wire::Shape,
}

/// A decoded picture that waits for its moment.
pub struct Sheet {
    desk: Arc<Desk>,
    picture: Arc<xvp_picture::Picture>,
    look: Look,
    strokes: Sender<Stroke>,
}

impl Easel {
    /// Begin with a track, and with the decoder that somebody has opened for it. The bell
    /// rings when there is something to ask for.
    pub fn open(
        bell: Arc<Bell>,
        format: Arc<Format>,
        artist: Artist,
        tray: Tray,
        give_up: impl Fn(&Track) + Send + 'static,
    ) -> Result<Self, Fault> {
        let desk = Arc::new(Desk {
            state: Mutex::default(),
            bell,
        });
        let (jobs, work) = mpsc::channel();
        let (strokes, paper) = mpsc::channel();
        let start = |name: &str, run: Box<dyn FnOnce() + Send>| {
            let body = move || {
                contain(run);
            };
            let thread = thread::Builder::new().name(name.to_owned()).spawn(body);
            thread.map_err(|_| Fault::Busy)
        };
        let mut hands = Hands {
            jobs,
            strokes: strokes.clone(),
            threads: Vec::new(),
        };
        let decode = {
            let (desk, format) = (desk.clone(), format.clone());
            move || decode(&desk, artist, format, &work, &strokes, give_up)
        };
        let paint = {
            let desk = desk.clone();
            move || paint(&desk, &paper)
        };
        hands.threads.push(start("xvp.decoder", Box::new(decode))?);
        hands.threads.push(start("xvp.painter", Box::new(paint))?);
        Ok(Self {
            desk,
            hands: Some(hands),
            window: None,
            format,
            fault: None,
            tray,
        })
    }

    /// The window that it paints on.
    pub fn window(&self) -> Option<Window> {
        self.window.clone()
    }

    /// Paint on this window from now on, beginning with the last picture.
    pub fn sit(&mut self, seat: Seat, host: &Host) {
        // A window remembers who used it, and the ones that a processor has painted on take
        // nothing from a decoder of the device any more. A copy takes that with it.
        let Some(copy) = host.copy(seat.window()) else {
            self.stand();
            self.fault = Some(Fault::Busy);
            return;
        };
        self.window = Some(seat.window().clone());
        self.move_to(Some(Place { copy, _seat: seat }));
    }

    /// Let go of the window.
    pub fn stand(&mut self) {
        self.window = None;
        self.move_to(None);
    }

    fn move_to(&self, place: Option<Place>) {
        if let Some(hands) = &self.hands {
            // Without a thread, nobody has the last window any more.
            let _ = hands.strokes.send(Stroke::Move(place));
        }
    }

    /// How the last picture looks that somebody wanted to see.
    pub fn shown(&self) -> Option<wire::Shape> {
        lock(&self.desk.state).shown
    }

    /// How many pictures nobody could paint in time, since the last question.
    pub fn skipped(&self) -> u64 {
        std::mem::take(&mut lock(&self.desk.state).skipped)
    }

    /// Whether the pictures are painted that the renderer has given away after so many
    /// orders. If not, the bell rings once they are.
    pub fn is_painted(&self, landed: u32) -> bool {
        lock(&self.desk.state).landing.is_done(landed)
    }

    /// What it decodes.
    pub fn track(&self) -> &Track {
        &self.format.track
    }

    fn put(&self, job: Job) -> Result<(), Fault> {
        let mut state = lock(&self.desk.state);
        state.waiting += 1;
        let hands = self.hands.as_ref().ok_or(Fault::Broken)?;
        let sent = hands.jobs.send((state.turn, job));
        sent.map_err(|_| Fault::Broken)
    }
}

impl Decoder for Easel {
    type Output = Sheet;

    fn join(&self, last: &Format, next: &Packet) -> Join {
        let (last, next) = (&last.track, &next.format.track);
        // A film can be here only because it is mirrored, or not know its own colors.
        let is_alike =
            (last.codec, last.dolby, last.mirrored) == (next.codec, next.dolby, next.mirrored);
        if !is_alike {
            Join::Other
        } else if Artist::goes_on(last, next) {
            Join::On
        } else {
            Join::Anew
        }
    }

    fn has_room(&mut self) -> Result<bool, Fault> {
        self.fault.take().map_or(Ok(()), Err)?;
        let state = lock(&self.desk.state);
        Ok(state.waiting < AHEAD && state.made.len() < AHEAD)
    }

    fn feed(&mut self, packet: &Packet, key: i64) -> Result<(), Fault> {
        self.format = packet.format.clone();
        self.put(Job::Decode(packet.clone(), key))
    }

    fn drain(&mut self) -> Result<(), Fault> {
        self.put(Job::Finish)
    }

    fn flush(&mut self) -> Result<(), Fault> {
        self.desk.forget();
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Made<Sheet>>, Fault> {
        let mut state = lock(&self.desk.state);
        match state.made.pop_front() {
            Some(made) => Ok(Some(made)),
            None => state.fault.take().map_or(Ok(None), Err),
        }
    }
}

impl Drop for Easel {
    fn drop(&mut self) {
        self.desk.forget();
        // One of them may still be in the middle of a picture.
        let hands = self.hands.take();
        self.tray.put(move || drop(hands));
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        // The other one has no more jobs once this is gone.
        self.jobs = mpsc::channel().0;
        // It may have left already.
        let _ = self.strokes.send(Stroke::End);
        for thread in self.threads.drain(..) {
            // Nothing in them can break any more.
            let _ = thread.join();
        }
    }
}

impl Desk {
    fn forget(&self) {
        let mut state = lock(&self.state);
        state.turn = state.turn.wrapping_add(1);
        state.waiting = 0;
        state.made.clear();
        state.fault = None;
    }

    /// Put down what a job has brought, unless somebody wants to forget it.
    fn add(&self, turn: u32, made: Vec<Made<Sheet>>, fault: Option<Fault>) {
        let mut state = lock(&self.state);
        if state.turn == turn {
            state.waiting = state.waiting.saturating_sub(1);
            state.made.extend(made);
            state.fault = state.fault.or(fault);
            drop(state);
            self.bell.ring();
        }
    }
}

/// The first thread.
fn decode(
    desk: &Arc<Desk>,
    mut artist: Artist,
    mut format: Arc<Format>,
    jobs: &Receiver<(u32, Job)>,
    strokes: &Sender<Stroke>,
    give_up: impl Fn(&Track),
) {
    let mut last = 0;
    for (turn, job) in jobs {
        if lock(&desk.state).turn != turn {
            continue;
        }
        if std::mem::replace(&mut last, turn) != turn {
            artist.forget();
        }
        let (result, is_end) = match job {
            Job::Decode(packet, key) => {
                let track = &packet.format.track;
                let begun = if Artist::goes_on(&format.track, track) {
                    Ok(())
                } else {
                    artist.follow(track)
                };
                let bytes = packet.data.bytes();
                let bytes = bytes.and_then(|bytes| unpacked(track, bytes));
                let bytes = bytes.ok_or(Error::Damaged);
                let done = bytes.and_then(|bytes| artist.decode(&bytes, key, packet.key));
                format = packet.format;
                (begun.and(done), false)
            }
            Job::Finish => {
                artist.finish();
                (Ok(()), true)
            }
        };
        let mut made = Vec::new();
        while let Some(work) = artist.next(&format.track) {
            if let Some(look) = Look::new(&work, &format.track) {
                let sheet = Sheet {
                    desk: desk.clone(),
                    picture: work.picture,
                    look,
                    strokes: strokes.clone(),
                };
                made.push(Made::Output(work.time, sheet));
            }
        }
        if is_end {
            made.push(Made::End);
        }
        // A damaged packet is no reason to stop, because the next ones may be fine.
        let fault = (result == Err(Error::Unsupported)).then(|| {
            give_up(&format.track);
            Fault::Broken
        });
        desk.add(turn, made, fault);
    }
}

/// The second thread.
fn paint(desk: &Desk, strokes: &Receiver<Stroke>) {
    let mut place: Option<Place> = None;
    let mut last = None;
    let mut was_late = false;
    // The one after the stroke that is on its way.
    let mut ahead = None;
    let mut painted = 0;
    while let Some(stroke) = ahead.take().or_else(|| strokes.recv().ok()) {
        let mut due = None;
        match stroke {
            Stroke::Move(next) => {
                // Whoever waits for the old window gets it before the first stroke on the new
                // one.
                drop(place.take());
                place = next;
            }
            Stroke::Paint(picture, look, at) => {
                last = Some((picture, look));
                painted += 1;
                ahead = strokes.try_recv().ok();
                if let Some(Stroke::Paint(.., next)) = &ahead
                    && slot(*next).is_some_and(|slot| slot <= ndk::now())
                {
                    // Painting takes too long. The sound does not wait, so nobody would see
                    // this one for long.
                    lock(&desk.state).skipped += 1;
                    continue;
                }
                wait(at);
                due = Some(at);
            }
            Stroke::End => return,
        }
        if let (Some(place), Some((picture, look))) = (&place, &last) {
            show(&place.copy, picture, *look);
        }
        let is_awaited = lock(&desk.state).landing.paint(painted);
        if is_awaited {
            desk.bell.ring();
        }
        let late = due.map_or(0, |at| ndk::now().since(at));
        let is_late = late > LATE.as_nanos() as i64;
        if is_late && !was_late {
            let late = late / 1_000_000;
            log::write(
                Level::Debug,
                format!("A picture was painted {late} ms too late"),
            );
        }
        was_late = is_late;
    }
}

fn show(window: &Window, picture: &xvp_picture::Picture, look: Look) {
    /// Whether this device says how long the lines of its planes are, as far as anybody
    /// knows.
    static HAS_PLANES: AtomicBool = AtomicBool::new(true);
    let (colors, lines) = (look.colors, picture.height);
    let explain = |format| {
        let said = |colors| window.set_colors(canvas::space(format, colors, lines));
        // A device without a bright display can refuse the curve that is made for one.
        let usual = colors.map(|[light, _, matrix, full]| [light, 1, matrix, full]);
        said(colors) || said(usual)
    };
    let paint = |format| {
        let turn = canvas::turn(look.orientation);
        window.paint(canvas::size(picture), format, turn, |canvas, bytes| {
            canvas.paint(picture, colors, bytes);
        })
    };
    let is_clear = explain(canvas::Format::Planes) || canvas::is_usual(colors, lines);
    if is_clear && HAS_PLANES.load(Ordering::Relaxed) {
        let painted = paint(canvas::Format::Planes);
        if painted.is_some_and(|canvas| !canvas.is_guess) {
            return;
        }
        HAS_PLANES.fetch_and(painted.is_none(), Ordering::Relaxed);
    }
    explain(canvas::Format::Pixels);
    paint(canvas::Format::Pixels);
}

/// When to paint a picture for this moment, if somebody knows the display. A window shows a
/// picture at the first refresh after it got it. So a picture has to come after the refresh
/// before that one.
fn slot(at: Instant) -> Option<Instant> {
    let (_, period) = display::last()?;
    Some(at + EARLY.min(period / 2) - period)
}

fn wait(at: Instant) {
    let left = slot(at).map_or(0, |slot| slot.since(ndk::now()));
    if left > 0 {
        thread::sleep(Duration::from_nanos(left.cast_unsigned()));
    }
}

impl Look {
    fn new(work: &Work, track: &Track) -> Option<Self> {
        let Work {
            picture, aspect, ..
        } = work;
        let [width, height] = [picture.width, picture.height].map(|side| side as u32);
        let [x, y] = [aspect.0, aspect.1].map(|side| i32::try_from(side).unwrap_or(1));
        let display = Display::new(width, height, f64::from(track.rotation), x, y)?;
        let shape = display.surface();
        Some(Self {
            orientation: track.orientation(),
            colors: work.colors,
            shape: wire::Shape {
                width: shape.0,
                height: shape.1,
            },
        })
    }
}

impl Picture for Sheet {
    fn show(self, at: Instant) {
        let mut state = lock(&self.desk.state);
        // Known before anybody counts it as shown, because an app wants to know how large the
        // pictures are once playback is ready.
        state.shown = Some(self.look.shape);
        state.landing.give();
        let stroke = Stroke::Paint(self.picture, self.look, at);
        if self.strokes.send(stroke).is_err() {
            // Nobody paints any more, and nobody should wait for that.
            state.landing.give_up();
        }
    }
}
