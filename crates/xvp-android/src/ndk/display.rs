//! When the display begins to show another picture.

use super::later::later;
use std::{
    cell::Cell,
    ffi::{c_long, c_void},
    ptr::NonNull,
    rc::Rc,
    time::Duration,
};
use xvp_native::{contain, render::Instant};

#[repr(C)]
struct AChoreographer([u8; 0]);
/// An `AChoreographerFrameCallbackData`.
#[repr(C)]
struct Frame([u8; 0]);

type OnFrame = unsafe extern "C" fn(c_long, *mut c_void);
type OnFrame64 = unsafe extern "C" fn(i64, *mut c_void);
type OnRefresh = unsafe extern "C" fn(*const Frame, *mut c_void);
type OnRate = unsafe extern "C" fn(i64, *mut c_void);

#[link(name = "android")]
unsafe extern "C" {
    fn AChoreographer_getInstance() -> *mut AChoreographer;
    fn AChoreographer_postFrameCallback(
        choreographer: *mut AChoreographer,
        callback: OnFrame,
        data: *mut c_void,
    );
}

later! { Later from c"libandroid.so" {
    fn AChoreographer_postFrameCallback64(*mut AChoreographer, OnFrame64, *mut c_void);
    fn AChoreographer_registerRefreshRateCallback(*mut AChoreographer, OnRate, *mut c_void);
    fn AChoreographer_postVsyncCallback(*mut AChoreographer, OnRefresh, *mut c_void);
    fn AChoreographerFrameCallbackData_getFrameTimelinesLength(*const Frame) -> usize;
    fn AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos(
        *const Frame, usize
    ) -> i64;
}}

/// The display, for a thread that sleeps in a loop of the system. It has to live as long as
/// that thread, because the system keeps what it got.
pub struct Display {
    seen: Rc<Seen>,
    /// Whether the system tells the time between two refreshes by itself.
    is_told: bool,
}

/// What callbacks leave behind. They run on the same thread, while it sleeps.
struct Seen {
    choreographer: NonNull<AChoreographer>,
    /// Gets a refresh, and the time from one to the next.
    tell: fn(Instant, Duration),
    /// The last refresh that was asked for.
    refresh: Cell<Option<Instant>>,
    period: Cell<Option<Duration>>,
    /// Whether a callback is on its way.
    is_asked: Cell<bool>,
    /// The refresh before, while the period is measured, and the shortest one so far.
    before: Cell<Option<Instant>>,
    shortest: Cell<Option<Duration>>,
    /// How many refreshes it still takes.
    left: Cell<u32>,
}

impl Display {
    /// The display of this thread, which needs a looper. None if the system has none.
    pub fn new(tell: fn(Instant, Duration)) -> Option<Self> {
        // SAFETY: It gives null if this thread has no looper.
        let choreographer = NonNull::new(unsafe { AChoreographer_getInstance() })?;
        let seen = Rc::new(Seen {
            choreographer,
            tell,
            refresh: Cell::new(None),
            period: Cell::new(None),
            is_asked: Cell::new(false),
            before: Cell::new(None),
            shortest: Cell::new(None),
            left: Cell::new(0),
        });
        let later = Later::get();
        let is_told = later.AChoreographer_postVsyncCallback.is_none()
            && later
                .AChoreographer_registerRefreshRateCallback
                .is_some_and(|register| {
                    let data = Rc::into_raw(Rc::clone(&seen)).cast_mut().cast();
                    // SAFETY: The choreographer lives as long as this thread, and keeps one
                    // reference for all that time.
                    unsafe { register(choreographer.as_ptr(), on_rate, data) };
                    true
                });
        Some(Self { seen, is_told })
    }

    /// Ask when the next refresh is. The answer comes while the thread sleeps.
    pub fn ask(&self) {
        if self.seen.is_asked.replace(true) {
            return;
        }
        // Without help it takes three refreshes to tell how long one lasts, because one of
        // them can be missed.
        let is_known = self.is_told && self.seen.period.get().is_some();
        self.seen.left.set(if is_known { 0 } else { 2 });
        self.seen.before.set(None);
        self.seen.shortest.set(None);
        self.seen.post();
    }
}

impl Seen {
    /// Ask for one callback. It owns a reference, so it can come at any time. One that never
    /// comes, because the thread ends, keeps a few bytes.
    fn post(self: &Rc<Self>) {
        let choreographer = self.choreographer.as_ptr();
        let later = Later::get();
        let data = Rc::into_raw(Rc::clone(self)).cast_mut().cast();
        if let Some(post) = later.AChoreographer_postVsyncCallback {
            // SAFETY: The choreographer lives as long as this thread. The callback takes
            // over the reference behind the pointer.
            unsafe { post(choreographer, on_refresh, data) };
        } else if let Some(post) = later.AChoreographer_postFrameCallback64 {
            // SAFETY: As above.
            unsafe { post(choreographer, on_frame_64, data) };
        } else {
            // SAFETY: As above.
            unsafe { AChoreographer_postFrameCallback(choreographer, on_frame, data) };
        }
    }

    /// A refresh, without a word about how long it lasts.
    fn frame(self: &Rc<Self>, at: Instant) {
        self.refresh.set(Some(at));
        if let Some(before) = self.before.replace(Some(at)) {
            let period = Duration::from_nanos(at.since(before).max(0).cast_unsigned());
            let shortest = self
                .shortest
                .get()
                .map_or(period, |known| known.min(period));
            self.shortest.set(Some(shortest));
        }
        if let Some(left) = self.left.get().checked_sub(1) {
            self.left.set(left);
            self.post();
            return;
        }
        if let Some(period) = self.shortest.get() {
            self.period.set(Some(period));
        }
        self.over();
    }

    /// Nothing more comes until somebody asks again.
    fn over(self: &Rc<Self>) {
        if let (Some(at), Some(period)) = (self.refresh.take(), self.period.get()) {
            self.is_asked.set(false);
            (self.tell)(at, period);
        } else {
            self.post();
        }
    }
}

/// Run something with what a callback got from [`Seen::post`].
///
/// # Safety
/// `data` is that pointer, and this is the only call for it.
unsafe fn with(data: *mut c_void, run: impl FnOnce(&Rc<Seen>)) {
    // SAFETY: The caller passes on the reference that `post` gave away.
    let seen = unsafe { Rc::from_raw(data.cast_const().cast::<Seen>()) };
    contain(|| run(&seen));
}

unsafe extern "C" fn on_frame(nanos: c_long, data: *mut c_void) {
    // With 32 bits, only the lower half of the number arrives.
    #[allow(clippy::unnecessary_cast, reason = "larger with 64 bits")]
    let nanos = if size_of::<c_long>() == size_of::<i64>() {
        nanos as i64
    } else {
        let now = super::now().nanos();
        now - i64::from((now as i32).wrapping_sub(nanos as i32))
    };
    // SAFETY: It is the pointer from `post`.
    unsafe { with(data, |seen| seen.frame(Instant::from_nanos(nanos))) };
}

unsafe extern "C" fn on_frame_64(nanos: i64, data: *mut c_void) {
    // SAFETY: It is the pointer from `post`.
    unsafe { with(data, |seen| seen.frame(Instant::from_nanos(nanos))) };
}

/// The system knows when the next pictures will be seen.
unsafe extern "C" fn on_refresh(frame: *const Frame, data: *mut c_void) {
    let later = Later::get();
    let time = |index| {
        let count = later.AChoreographerFrameCallbackData_getFrameTimelinesLength?;
        let time =
            later.AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos?;
        // SAFETY: The frame is valid during this call.
        let exists = index < unsafe { count(frame) };
        // SAFETY: As above, and there is one with this index.
        exists.then(|| Instant::from_nanos(unsafe { time(frame, index) }))
    };
    let (first, second) = (time(0), time(1));
    // SAFETY: It is the pointer from `post`.
    unsafe {
        with(data, |seen| {
            seen.refresh.set(first);
            if let (Some(first), Some(second)) = (first, second)
                && let Ok(period @ 1..) = u64::try_from(second.since(first))
            {
                seen.period.set(Some(Duration::from_nanos(period)));
            }
            seen.over();
        });
    }
}

unsafe extern "C" fn on_rate(nanos: i64, data: *mut c_void) {
    contain(|| {
        // SAFETY: The system has a reference to this. It runs on the same thread, and there
        // are only cells inside.
        let seen = unsafe { &*data.cast_const().cast::<Seen>() };
        if let Ok(period @ 1..) = u64::try_from(nanos) {
            seen.period.set(Some(Duration::from_nanos(period)));
        }
    });
}
