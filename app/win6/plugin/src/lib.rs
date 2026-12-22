// SPDX-License-Identifier: GPL-2.0-or-later
//! Single-owner audio-thread bridge. The C side serializes calls per filter.
mod hybrid;
use hybrid::Hybrid as Processor;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
};

/// Called once from OBS filter creation, before any audio callbacks.
/// # Safety
/// `personal` points to a writable C bool owned by the new filter.
#[no_mangle]
pub unsafe extern "C" fn rgmask_create(personal: *mut bool) -> *mut Processor {
    if personal.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let processor = Box::new(Processor::new());
        *personal = processor.has_personal_profile();
        Box::into_raw(processor)
    })
    .unwrap_or(ptr::null_mut())
}

/// # Safety
/// `handle` must be null or an exclusively owned, live pointer from rgmask_create.
#[no_mangle]
pub unsafe extern "C" fn rgmask_destroy(handle: *mut Processor) {
    if !handle.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(handle))));
    }
}

/// # Safety
/// The caller exclusively owns handle and supplies n writable, initialized f32s.
/// On failure retire the handle and discard the entire packet, including earlier blocks.
#[no_mangle]
pub unsafe extern "C" fn rgmask_process(
    handle: *mut Processor,
    mono: *mut f32,
    n: usize,
    texture: bool,
    reset: bool,
    packet: usize,
) -> bool {
    if handle.is_null() || mono.is_null() || n > 480 {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let p = &mut *handle;
        if reset {
            p.reset();
        }
        p.configure(packet);
        p.set_texture(texture);
        for s in std::slice::from_raw_parts_mut(mono, n) {
            // OBS uses float PCM and short peaks can exceed full scale. Use
            // the engine's shared finite check and input headroom just like
            // offline rendering. Clipping before separation distorts speech.
            let y = p.process_sample(*s);
            if !y.is_finite() {
                return false;
            }
            *s = y.clamp(-1.0, 1.0);
        }
        true
    }))
    .unwrap_or(false)
}

mod bus;
mod live;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_peaks_use_the_same_headroom_as_offline_audio() {
        let mut live = Processor::new();
        live.base_only();
        let mut offline = keyboard_mask::Processor::new(true);
        offline.set_texture(false);
        let mut delay = [0.; 480];
        let mut at = 0;
        for block in 0..100 {
            let mut audio = [0_f32; 479];
            for (i, x) in audio.iter_mut().enumerate() {
                let t = ((block * 479 + i) as f32) * 0.027;
                *x = 1.15 * t.sin() + 0.29 * (t * 2.).cos();
            }
            if block == 10 {
                audio[11] = f32::INFINITY;
                audio[18] = f32::NAN;
            }
            let expected = audio.map(|x| {
                let y = delay[at];
                delay[at] = offline.process_split(x).1;
                at = (at + 1) % 480;
                y
            });
            assert!(unsafe {
                rgmask_process(
                    &mut live,
                    audio.as_mut_ptr(),
                    audio.len(),
                    false,
                    false,
                    479,
                )
            });
            assert_eq!(audio, expected);
            assert!(audio.iter().all(|x| x.is_finite() && x.abs() <= 1.));
        }
    }
}
