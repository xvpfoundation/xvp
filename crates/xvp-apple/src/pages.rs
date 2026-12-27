//! Large pieces of memory straight from the system.
//!
//! The allocator of the system keeps large pieces that were freed for later, and they count as
//! used until then. A film is a stream of such pieces.
#![expect(unsafe_code, reason = "an allocator hands out raw memory")]

use std::{
    alloc::{GlobalAlloc, Layout, System},
    ffi::{c_int, c_void},
    ptr::null_mut,
};

/// From this size on a piece has pages of its own.
const LARGE: usize = 128 * 1024;

const READ_WRITE: c_int = 1 | 2;
const PRIVATE_ANONYMOUS: c_int = 0x2 | 0x1000;

// SAFETY: these are the declarations of the system's headers.
unsafe extern "C" {
    fn mmap(
        at: *mut c_void,
        size: usize,
        may: c_int,
        how: c_int,
        file: c_int,
        from: i64,
    ) -> *mut c_void;
    fn munmap(at: *mut c_void, size: usize) -> c_int;
}

struct Pages;

#[global_allocator]
static PAGES: Pages = Pages;

fn is_large(layout: Layout) -> bool {
    layout.size() >= LARGE && layout.align() <= 4096
}

// SAFETY: a piece goes back to where it came from, because only its layout decides that. The
// other functions of this trait are made of these two.
unsafe impl GlobalAlloc for Pages {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !is_large(layout) {
            // SAFETY: the caller promises the same to this function.
            return unsafe { System.alloc(layout) };
        }
        let how = PRIVATE_ANONYMOUS;
        // SAFETY: new pages overlap nothing.
        let pages = unsafe { mmap(null_mut(), layout.size(), READ_WRITE, how, -1, 0) };
        if pages.addr() == usize::MAX {
            null_mut()
        } else {
            pages.cast()
        }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if is_large(layout) {
            // SAFETY: `alloc` got exactly these pages.
            unsafe { munmap(at.cast(), layout.size()) };
        } else {
            // SAFETY: the caller promises the same to this function.
            unsafe { System.dealloc(at, layout) };
        }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller promises that the size fits.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if !is_large(layout) && !is_large(new) {
            // SAFETY: the caller promises the same to this function.
            return unsafe { System.realloc(at, layout, size) };
        }
        // SAFETY: the pieces are apart, and both have as much as is copied.
        unsafe {
            let to = self.alloc(new);
            if !to.is_null() {
                at.copy_to_nonoverlapping(to, layout.size().min(size));
                self.dealloc(at, layout);
            }
            to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LARGE;

    #[test]
    fn a_piece_keeps_its_bytes_when_it_moves_between_the_system_and_its_own_pages() {
        let expected = |count: usize| (0..count).map(|at| at as u8);
        let mut bytes: Vec<u8> = expected(1000).collect();
        for size in [
            LARGE - 1,
            LARGE,
            LARGE + 1,
            3 * LARGE,
            LARGE,
            LARGE - 1,
            1000,
        ] {
            let here = bytes.len();
            if size > here {
                bytes.reserve_exact(size - here);
                bytes.extend(expected(size).skip(here));
            } else {
                bytes.truncate(size);
                bytes.shrink_to_fit();
            }
            assert!(bytes.iter().copied().eq(expected(size)), "{size}");
        }
        for size in [LARGE - 1, LARGE, 3 * LARGE] {
            drop(vec![7_u8; size]);
            assert!(vec![0_u8; size].iter().all(|byte| *byte == 0), "{size}");
        }
    }
}
