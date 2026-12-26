//! The virtual machine.
//!
//! JNI is a table of functions, and nothing in it checks what it gets. So this has a type
//! for everything that Kotlin passes in, and each of them can only do what is allowed. An
//! exception in Kotlin never stays behind: it goes to the log, and the caller gets nothing.
#![expect(unsafe_code, reason = "calls the virtual machine")]

use std::{
    ffi::{CStr, c_char, c_void},
    marker::PhantomData,
    mem::transmute,
    ptr::{NonNull, null, null_mut},
    sync::OnceLock,
};

/// The functions of a thread or of the machine, in the order of the specification.
type Table = *const *const c_void;
type Raw = *mut c_void;

/// The version of JNI that this needs. Android has had it from the start.
pub const VERSION: i32 = 0x0001_0006;

/// Call the function at this place of the table.
macro_rules! call {
    ($table:expr, $place:literal ($($value:expr => $kind:ty),*) $(-> $result:ty)?) => {{
        let table: *mut Table = $table;
        let function = *(*table).add($place);
        let function = transmute::<
            *const c_void,
            unsafe extern "system" fn(*mut Table $(, $kind)*) $(-> $result)?,
        >(function);
        function(table $(, $value)*)
    }};
}

/// The machine that loaded this library.
#[derive(Clone, Copy)]
struct Machine(NonNull<Table>);

// SAFETY: Any thread may use the machine.
unsafe impl Send for Machine {}
// SAFETY: As above.
unsafe impl Sync for Machine {}

static MACHINE: OnceLock<Machine> = OnceLock::new();

/// Remember the machine. Call this once, when it loads the library.
///
/// # Safety
/// `machine` is what `JNI_OnLoad` got.
pub unsafe fn load(machine: *mut c_void) -> Option<Env<'static>> {
    let machine = Machine(NonNull::new(machine.cast())?);
    MACHINE.get_or_init(|| machine);
    env()
}

/// The machine for this thread, if it knows the thread.
fn env() -> Option<Env<'static>> {
    let machine = MACHINE.get()?;
    let mut env: *mut Table = null_mut();
    // SAFETY: The machine exists as long as the process. It writes one pointer.
    let status = unsafe {
        call!(machine.0.as_ptr(), 6 (&raw mut env => *mut *mut Table, VERSION => i32) -> i32)
    };
    let raw = NonNull::new(env).filter(|_| status == 0)?;
    Some(Env {
        raw,
        thread: PhantomData,
    })
}

/// Run something that calls Kotlin, on any thread. One that the machine does not know yet
/// has this name in it for as long as that takes. None if the machine refuses it.
pub fn visit<T>(name: &CStr, work: impl FnOnce(Env<'_>) -> T) -> Option<T> {
    /// What the machine has to know about a thread.
    #[repr(C)]
    struct Thread {
        version: i32,
        name: *const c_char,
        group: Raw,
    }

    /// Says goodbye, also if the work breaks.
    struct Visit(Machine);
    impl Drop for Visit {
        fn drop(&mut self) {
            // SAFETY: The thread was attached below, and nothing of Kotlin is on its stack.
            unsafe { call!(self.0.0.as_ptr(), 5 () -> i32) };
        }
    }

    if let Some(env) = env() {
        return Some(work(env));
    }
    let machine = *MACHINE.get()?;
    let thread = Thread {
        version: VERSION,
        name: name.as_ptr(),
        group: null_mut(),
    };
    let mut raw: *mut Table = null_mut();
    // SAFETY: The machine writes one pointer, and copies the name.
    let status = unsafe {
        call!(machine.0.as_ptr(), 4 (&raw mut raw => *mut *mut Table, &raw const thread => *const Thread) -> i32)
    };
    if status != 0 {
        return None;
    }
    let _visit = Visit(machine);
    env().map(work)
}

/// Do all the work of a thread that calls Kotlin now and then.
pub fn attached(name: &CStr, work: &dyn Fn()) {
    if visit(name, |_| work()).is_none() {
        // Whatever needs Kotlin does not work then, but the rest does.
        work();
    }
}

/// The machine, for the thread that it belongs to.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    raw: NonNull<Table>,
    /// No other thread can use it, and nobody can keep it.
    thread: PhantomData<(&'a (), *const ())>,
}

/// Anything that Kotlin has. It is there until the call from Kotlin or the [frame](Env::frame)
/// is over.
#[derive(Clone, Copy)]
pub struct Local<'a>(NonNull<c_void>, PhantomData<&'a ()>);

impl Local<'_> {
    /// What Kotlin passed in, or nothing if that is null.
    ///
    /// # Safety
    /// `raw` is null or a reference that is valid for this thread and this lifetime.
    pub unsafe fn new(raw: *mut c_void) -> Option<Self> {
        Some(Self(NonNull::new(raw)?, PhantomData))
    }

    /// The reference, for the functions of the system that want one.
    pub fn raw(self) -> *mut c_void {
        self.0.as_ptr()
    }
}

/// A `ByteArray`.
#[derive(Clone, Copy)]
pub struct Bytes<'a>(Local<'a>);

impl<'a> Bytes<'a> {
    /// # Safety
    /// It is a `ByteArray`.
    pub unsafe fn new(array: Local<'a>) -> Self {
        Self(array)
    }
}

/// Something that Rust keeps after the call from Kotlin is over.
pub struct Global(NonNull<c_void>);

// SAFETY: Global references are for all threads.
unsafe impl Send for Global {}
// SAFETY: As above.
unsafe impl Sync for Global {}

impl Global {
    /// The same object, for a call.
    pub fn local(&self) -> Local<'_> {
        Local(self.0, PhantomData)
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        visit(c"xvp.release", |env| {
            // SAFETY: Nobody else releases this reference.
            unsafe { call!(env.raw.as_ptr(), 22 (self.0.as_ptr() => Raw)) };
        });
    }
}

/// Something to pass to a function of Kotlin.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Value(u64);

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self(u64::from(value.cast_unsigned()))
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self(value.cast_unsigned())
    }
}

impl From<f32> for Value {
    fn from(value: f32) -> Self {
        Self(u64::from(value.to_bits()))
    }
}

impl From<Local<'_>> for Value {
    fn from(value: Local<'_>) -> Self {
        Self(value.0.as_ptr().expose_provenance() as u64)
    }
}

/// A function that Kotlin has for Rust, with what it returns. It stays valid as long as the
/// class does.
pub struct Method<T> {
    id: NonNull<c_void>,
    /// So many values go into it.
    count: usize,
    result: PhantomData<fn() -> T>,
}

// SAFETY: The machine never moves or frees it, and any thread may use it.
unsafe impl<T> Send for Method<T> {}
// SAFETY: As above.
unsafe impl<T> Sync for Method<T> {}

/// A function that returns any object.
#[derive(Debug)]
pub enum Object {}

/// What a function of Kotlin can return.
pub trait Outcome {
    /// The same for Rust.
    type Result<'a>;

    /// Call a method and take what it returns.
    ///
    /// # Safety
    /// The method belongs to the class of the object, takes these values, and returns this.
    unsafe fn call<'a>(
        env: Env<'a>,
        object: Raw,
        method: Raw,
        values: *const Value,
    ) -> Option<Self::Result<'a>>;
}

macro_rules! outcomes {
    ($($kind:ty => $result:ty: $place:literal $raw:ty, |$value:ident| $made:expr;)*) => {$(
        impl Outcome for $kind {
            type Result<'a> = $result;

            unsafe fn call<'a>(
                env: Env<'a>,
                object: Raw,
                method: Raw,
                values: *const Value,
            ) -> Option<Self::Result<'a>> {
                // SAFETY: The caller vouches for all of it.
                let $value = unsafe {
                    call!(env.raw.as_ptr(), $place (
                        object => Raw, method => Raw, values => *const Value
                    ) -> $raw)
                };
                env.is_fine().then_some(())?;
                $made
            }
        }
    )*};
}

outcomes! {
    () => (): 63 (), |_value| Some(());
    bool => bool: 39 u8, |value| Some(value != 0);
    i32 => i32: 51 i32, |value| Some(value);
    i64 => i64: 54 i64, |value| Some(value);
    // SAFETY: The machine has just made this reference, or gave null.
    Object => Local<'a>: 36 Raw, |value| unsafe { Local::new(value) };
}

/// One function of this library that Kotlin can call.
#[repr(C)]
pub struct Export {
    name: *const c_char,
    signature: *const c_char,
    function: *const c_void,
}

impl Export {
    /// # Safety
    /// The function is a `system` one that takes the table, the class and what the
    /// signature says.
    pub const unsafe fn new(
        name: &'static CStr,
        signature: &'static CStr,
        function: *const c_void,
    ) -> Self {
        Self {
            name: name.as_ptr(),
            signature: signature.as_ptr(),
            function,
        }
    }
}

impl<'a> Env<'a> {
    /// The machine for a call from Kotlin.
    ///
    /// # Safety
    /// `raw` is what Kotlin passed in, and the lifetime ends with the call.
    pub unsafe fn new(raw: *mut c_void) -> Option<Self> {
        Some(Self {
            raw: NonNull::new(raw.cast())?,
            thread: PhantomData,
        })
    }

    /// The pointer, for the functions of the system that want it.
    pub fn raw(self) -> *mut c_void {
        self.raw.as_ptr().cast()
    }

    /// Whether no exception was thrown. If there is one, it goes to the log, and is over.
    pub fn is_fine(self) -> bool {
        // SAFETY: This is allowed at any time.
        if unsafe { call!(self.raw.as_ptr(), 228 () -> u8) } == 0 {
            return true;
        }
        // SAFETY: As above. The first one writes it to the log.
        unsafe {
            call!(self.raw.as_ptr(), 16());
            call!(self.raw.as_ptr(), 17());
        }
        false
    }

    /// Run something, and let go of all objects that it got. A thread that never returns to
    /// Kotlin would keep them for ever.
    pub fn frame<T>(self, work: impl FnOnce(Env<'_>) -> T) -> Option<T> {
        // SAFETY: It needs no more than a few places.
        if unsafe { call!(self.raw.as_ptr(), 19 (16 => i32) -> i32) } != 0 {
            self.is_fine();
            return None;
        }
        let result = work(self);
        // SAFETY: It ends the frame from above. No object can leave it, because of its
        // lifetime.
        unsafe { call!(self.raw.as_ptr(), 20 (null_mut() => Raw) -> Raw) };
        Some(result)
    }

    /// Keep an object.
    pub fn keep(self, object: Local<'_>) -> Option<Global> {
        // SAFETY: The reference is valid.
        let raw = unsafe { call!(self.raw.as_ptr(), 21 (object.0.as_ptr() => Raw) -> Raw) };
        NonNull::new(raw).map(Global)
    }

    /// Find a class of the application. That only works while it loads the library.
    pub fn class(self, name: &CStr) -> Option<Local<'a>> {
        // SAFETY: The name ends with a zero.
        let raw = unsafe { call!(self.raw.as_ptr(), 6 (name.as_ptr() => *const c_char) -> Raw) };
        self.is_fine().then_some(())?;
        // SAFETY: The machine has just made it.
        unsafe { Local::new(raw) }
    }

    /// Find a function of a class. `count` says how many values the signature has.
    ///
    /// # Safety
    /// The signature returns `T`, and has `count` values. The function is only called for
    /// objects of this class, which is never unloaded.
    pub unsafe fn method<T>(
        self,
        class: Local<'_>,
        name: &CStr,
        signature: &CStr,
        count: usize,
    ) -> Option<Method<T>> {
        // SAFETY: It is a class, and both texts end with a zero.
        let id = unsafe {
            call!(self.raw.as_ptr(), 33 (
                class.0.as_ptr() => Raw,
                name.as_ptr() => *const c_char,
                signature.as_ptr() => *const c_char
            ) -> Raw)
        };
        self.is_fine().then_some(())?;
        Some(Method {
            id: NonNull::new(id)?,
            count,
            result: PhantomData,
        })
    }

    /// Call a function of an object. None if it threw something, or returned null.
    ///
    /// # Safety
    /// The object is of the class that has the method, and the values are what its
    /// signature says.
    pub unsafe fn call<T: Outcome>(
        self,
        object: Local<'_>,
        method: &Method<T>,
        values: &[Value],
    ) -> Option<T::Result<'a>> {
        if values.len() != method.count {
            return None;
        }
        // SAFETY: The caller vouches for it.
        unsafe { T::call(self, object.0.as_ptr(), method.id.as_ptr(), values.as_ptr()) }
    }

    /// Let Kotlin call these functions of a class.
    pub fn register(self, class: Local<'_>, exports: &[Export]) -> bool {
        // No library has that many.
        let count = i32::try_from(exports.len()).unwrap_or(i32::MAX);
        // SAFETY: Whoever made an `Export` vouches for it. The machine copies the names.
        let status = unsafe {
            call!(self.raw.as_ptr(), 215 (
                class.0.as_ptr() => Raw,
                exports.as_ptr() => *const Export,
                count => i32
            ) -> i32)
        };
        self.is_fine() && status == 0
    }

    /// Copy a part of an array to the end of a list. False if it has no such part.
    pub fn read(self, array: Bytes<'_>, from: usize, count: usize, out: &mut Vec<u8>) -> bool {
        let raw = array.0.0.as_ptr();
        // SAFETY: It is an array.
        let size = unsafe { call!(self.raw.as_ptr(), 171 (raw => Raw) -> i32) };
        let size = usize::try_from(size).unwrap_or(0);
        if from.checked_add(count).is_none_or(|end| end > size) {
            return false;
        }
        out.reserve(count);
        // Both fit, since an array has no more than this.
        let (from, wanted) = (from as i32, count as i32);
        let place = out.spare_capacity_mut().as_mut_ptr();
        // SAFETY: The array has this part, and there is room for it.
        unsafe {
            call!(self.raw.as_ptr(), 200 (
                raw => Raw, from => i32, wanted => i32, place.cast() => *mut u8
            ));
        }
        if !self.is_fine() {
            return false;
        }
        // SAFETY: The machine has written all of them.
        unsafe { out.set_len(out.len() + count) };
        true
    }

    /// The memory of a direct buffer. None if it is another one, or has fewer bytes.
    ///
    /// # Safety
    /// Nobody writes to the buffer or frees it as long as the result is there.
    pub unsafe fn memory(self, buffer: Local<'a>, from: usize, count: usize) -> Option<&'a [u8]> {
        let raw = buffer.0.as_ptr();
        // SAFETY: Both take any buffer, and say if it is not a direct one.
        let (start, size) = unsafe {
            (
                call!(self.raw.as_ptr(), 230 (raw => Raw) -> *const u8),
                call!(self.raw.as_ptr(), 231 (raw => Raw) -> i64),
            )
        };
        let size = usize::try_from(size).ok()?;
        if start.is_null() || from.checked_add(count)? > size {
            return None;
        }
        // SAFETY: The buffer has these bytes, and the caller vouches for the rest.
        Some(unsafe { std::slice::from_raw_parts(start.add(from), count) })
    }

    /// A buffer of Kotlin for memory of Rust.
    ///
    /// # Safety
    /// Kotlin only reads it, and only as long as the memory is there and nobody writes to it.
    pub unsafe fn buffer(self, memory: &[u8]) -> Option<Local<'a>> {
        let start: *const u8 = if memory.is_empty() {
            null()
        } else {
            memory.as_ptr()
        };
        let size = i64::try_from(memory.len()).ok()?;
        // SAFETY: The caller vouches for it.
        let raw = unsafe { call!(self.raw.as_ptr(), 229 (start => *const u8, size => i64) -> Raw) };
        self.is_fine().then_some(())?;
        // SAFETY: The machine has just made it.
        unsafe { Local::new(raw) }
    }

    /// An array of Kotlin with these bytes.
    pub fn bytes(self, bytes: &[u8]) -> Option<Local<'a>> {
        let size = i32::try_from(bytes.len()).ok()?;
        // SAFETY: It gives null if there is no memory.
        let raw = unsafe { call!(self.raw.as_ptr(), 176 (size => i32) -> Raw) };
        self.is_fine().then_some(())?;
        // SAFETY: The machine has just made it.
        let array = unsafe { Local::new(raw) }?;
        // SAFETY: The array has room for all of them.
        unsafe {
            call!(self.raw.as_ptr(), 208 (
                raw => Raw, 0 => i32, size => i32, bytes.as_ptr() => *const u8
            ));
        }
        Some(array)
    }

    /// An array of Kotlin with these numbers.
    pub fn numbers(self, numbers: &[i64]) -> Option<Local<'a>> {
        let size = i32::try_from(numbers.len()).ok()?;
        // SAFETY: As above.
        let raw = unsafe { call!(self.raw.as_ptr(), 180 (size => i32) -> Raw) };
        self.is_fine().then_some(())?;
        // SAFETY: As above.
        let array = unsafe { Local::new(raw) }?;
        // SAFETY: As above.
        unsafe {
            call!(self.raw.as_ptr(), 212 (
                raw => Raw, 0 => i32, size => i32, numbers.as_ptr() => *const i64
            ));
        }
        Some(array)
    }
}
