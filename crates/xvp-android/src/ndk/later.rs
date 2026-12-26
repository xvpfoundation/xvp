//! Functions that the oldest supported version of Android does not have.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    mem::{size_of, transmute_copy},
};

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A library of the system, which stays loaded.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    /// Find a library that this one is linked with anyway.
    pub fn new(name: &CStr) -> Self {
        // Android gave this another number with 32 bits.
        const NOW: c_int = if size_of::<usize>() == 4 { 0 } else { 2 };
        // SAFETY: The name ends with a zero. The libraries of the system have no code of
        // ours to run when they are loaded.
        Self(unsafe { dlopen(name.as_ptr(), NOW) })
    }

    /// Find a function, if this version of Android has it.
    ///
    /// # Safety
    /// `F` is the type of the function with this name.
    pub unsafe fn find<F: Copy>(self, name: &CStr) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
        if self.0.is_null() {
            return None;
        }
        // SAFETY: The library was opened and is never closed. The name ends with a zero.
        let found = unsafe { dlsym(self.0, name.as_ptr()) };
        // SAFETY: Both have the size of a pointer, and the caller vouches for the type.
        (!found.is_null()).then(|| unsafe { transmute_copy::<*mut c_void, F>(&found) })
    }
}

/// A table of functions that are looked up once, by their names.
macro_rules! later {
    ($table:ident from $library:literal {
        $(fn $name:ident($($type:ty),* $(,)?) $(-> $result:ty)?;)*
    }) => {
        #[expect(non_snake_case, reason = "has the names of the functions")]
        struct $table {
            $($name: Option<unsafe extern "C" fn($($type),*) $(-> $result)?>,)*
        }

        impl $table {
            fn get() -> &'static Self {
                static TABLE: std::sync::LazyLock<$table> = std::sync::LazyLock::new(|| {
                    let library = $crate::ndk::later::Library::new($library);
                    $table {
                        $($name: {
                            const NAME: &std::ffi::CStr = match std::ffi::CStr::from_bytes_with_nul(
                                concat!(stringify!($name), "\0").as_bytes(),
                            ) {
                                Ok(name) => name,
                                Err(_) => unreachable!(),
                            };
                            // SAFETY: The table declares it as the header of the NDK does.
                            unsafe { library.find(NAME) }
                        },)*
                    }
                });
                &TABLE
            }
        }
    };
}
pub(super) use later;
