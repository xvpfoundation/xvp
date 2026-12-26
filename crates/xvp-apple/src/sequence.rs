//! Synchronous, blockwise access to local decoded audio. The Swift task
//! owns the files and the one destination. No persistent FFI handles.
use std::ffi::c_void;
use xvp_core::sequence::Sequence;
use xvp_native::contain;

const BLOCK: usize = 8192;

#[repr(C)]
pub struct Interval {
    frames: u32,
    offset: u32,
}
type Read = extern "C" fn(*mut c_void, u32, u32, *mut f32, *mut f32) -> u32;

fn assemble(
    rate: u32,
    channels: usize,
    fade: f64,
    clips: &mut [Interval],
    output: &mut [u8],
    mut read: impl FnMut(usize, &mut [f32], &mut [f32]) -> bool,
) -> Option<usize> {
    let mut mixer = Sequence::new(rate, channels, fade)?;
    let (header, mut available) = output.split_at_mut_checked(56)?;
    let mut scratch = vec![0.; BLOCK * 2];
    let (left, right) = scratch.split_at_mut(BLOCK);
    let seconds = |n: u32| f64::from(n) / f64::from(rate);
    let mut size = header.len();
    for (index, clip) in clips.iter_mut().enumerate() {
        let start = mixer.begin(0., seconds(clip.frames))?;
        clip.offset = start.try_into().ok()?;
        let mut at = 0;
        while at < clip.frames {
            let count = (clip.frames - at).min(BLOCK as u32) as usize;
            let (l, r) = (&mut left[..count], &mut right[..count]);
            if !read(index, l, r) {
                return None;
            }
            let bytes = mixer.push(seconds(at), l, if channels == 1 { &[] } else { r })?;
            let (target, rest) = available.split_at_mut_checked(bytes.len())?;
            target.copy_from_slice(&bytes);
            available = rest;
            size += bytes.len();
            at += count as u32;
        }
    }
    let (prefix, tail) = mixer.finish()?;
    available.get_mut(..tail.len())?.copy_from_slice(&tail);
    header.copy_from_slice(&prefix);
    Some(size + tail.len())
}

/// Return zero for invalid input, cancellation, short reads or insufficient space.
///
/// # Safety
/// Caller lends disjoint initialized, writable arrays of count intervals and
/// capacity bytes. The callback can only write the two supplied planes, each
/// of the requested length. It may use its own context but cannot retain the
/// planes or access either borrowed array during this synchronous call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_audio_sequence(
    rate: u32,
    channels: u32,
    fade: f64,
    clips: *mut Interval,
    count: usize,
    output: *mut u8,
    capacity: usize,
    context: *mut c_void,
    read: Option<Read>,
) -> usize {
    let Some(read) = read else { return 0 };
    if clips.is_null()
        || output.is_null()
        || !(2..=32).contains(&count)
        || !(56..=32 * 1024 * 1024).contains(&capacity)
    {
        return 0;
    }
    contain(|| {
        // SAFETY: Swift provides exclusive arrays with the bounded lengths
        // above. Neither borrow escapes this synchronous call.
        let (clips, output) = unsafe {
            (
                std::slice::from_raw_parts_mut(clips, count),
                std::slice::from_raw_parts_mut(output, capacity),
            )
        };
        assemble(rate, channels as usize, fade, clips, output, |i, l, r| {
            let n = l.len() as u32;
            read(context, i as u32, n, l.as_mut_ptr(), r.as_mut_ptr()) == n
        })
    })
    .flatten()
    .unwrap_or(0)
}

/// Check mono objects using the web mix policy and prepare a stereo WAVE header.
///
/// # Safety
/// Caller provides count records of five doubles and a disjoint writable
/// header of 56 bytes. No addresses survive this synchronous call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_audio_scene(
    rate: u32,
    channels: u32,
    frames: u32,
    objects: *const [f64; 5],
    count: usize,
    header: *mut u8,
) -> i32 {
    if objects.is_null() || header.is_null() || !(1..=8).contains(&count) {
        return 0;
    }
    contain(|| {
        // SAFETY: the caller lends exactly these records for this call.
        let records = unsafe { std::slice::from_raw_parts(objects, count) };
        if !xvp_core::mix::valid_scene(channels as usize, records) {
            return 0;
        }
        let Some(bytes) = xvp_core::sequence::wave_header(rate, 2, frames as usize) else {
            return 0;
        };
        // SAFETY: the fixed-size output and local header do not overlap.
        unsafe { std::slice::from_raw_parts_mut(header, 56) }.copy_from_slice(&bytes);
        1
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_blocks_or_no_program() {
        let mut clips = [
            Interval {
                frames: 8200,
                offset: 0,
            },
            Interval {
                frames: 800,
                offset: 0,
            },
        ];
        let mut data = vec![0; 56 + 8200 * 8];
        let mut sizes = vec![];
        let size = assemble(8000, 2, 0.1, &mut clips, &mut data, |i, l, r| {
            sizes.push((i, l.len()));
            l.fill(i as f32);
            r.fill(-(i as f32));
            true
        });
        assert_eq!(size, Some(data.len()));
        assert_eq!(sizes, [(0, 8192), (0, 8), (1, 800)]);
        assert_eq!(clips[1].offset, 7400);
        assert!(data.starts_with(b"RIFF"));
        assert!(data.ends_with(&(-1f32).to_le_bytes()));
        assert!(assemble(8000, 2, 0.1, &mut clips, &mut data[1..], |_, _, _| true).is_none());
        assert!(assemble(8000, 1, 0., &mut clips, &mut data, |i, _, _| i == 0).is_none());
        assert!(
            assemble(8000, 1, 0., &mut clips, &mut data, |_, l, _| {
                l[0] = f32::NAN;
                true
            })
            .is_none()
        );
    }
}
