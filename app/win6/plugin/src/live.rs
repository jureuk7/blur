// SPDX-License-Identifier: GPL-2.0-or-later
//! No allocation, I/O, time queries or locking in the audio callback.
//! A low-rate worker publishes a peak and state flags into volatile local IPC.
use super::bus::{self, Status};
use std::{
    sync::{
        atomic::{AtomicU32, Ordering::Relaxed},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
const ATTACHED: u32 = 1;
const ENABLED: u32 = 2;
const MUTED: u32 = 4;
const FAULT: u32 = 8;
const TEXTURE: u32 = 16;
const EXIT: u32 = 32;
struct Samples {
    flags: AtomicU32,
    rate: AtomicU32,
    peak: AtomicU32,
    ticks: AtomicU32,
    personal: bool,
}
struct Reporter {
    samples: Arc<Samples>,
    thread: thread::JoinHandle<()>,
}
fn run(samples: Arc<Samples>) {
    let Some(page) = bus::Channel::open(true) else {
        return;
    };
    let mut value = Status {
        state: bus::DETACHED,
        rate: 0,
        level: 0,
        personal: samples.personal,
        texture: true,
    };
    let now = bus::now();
    let mut word = value.encode(now);
    let Some(slot) = page.page().iter().find(|slot| {
        let old = slot.load(Relaxed);
        Status::decode(old, bus::now()).is_none()
            && slot.compare_exchange(old, word, Relaxed, Relaxed).is_ok()
    }) else {
        return;
    };
    let mut last = None;
    let mut ticks = 0;
    let mut input = None;
    loop {
        let f = samples.flags.load(Relaxed);
        if f & EXIT != 0 {
            break;
        }
        let count = samples.ticks.load(Relaxed);
        if count != ticks {
            last = Some(Instant::now());
            ticks = count;
        }
        let peak = samples.peak.swap(0, Relaxed);
        if peak > 0 {
            input = Some(Instant::now());
        }
        value.rate = samples.rate.load(Relaxed);
        value.texture = f & TEXTURE != 0;
        value.state = if f & ATTACHED == 0 {
            bus::DETACHED
        } else if f & ENABLED == 0 {
            bus::DISABLED
        } else if f & FAULT != 0 {
            bus::FAULT
        } else if value.rate != 48000 {
            bus::FORMAT
        } else if f & MUTED != 0 {
            bus::MUTED
        } else if last.is_some_and(|t| t.elapsed() < Duration::from_millis(650))
            && input.is_some_and(|t| t.elapsed() < Duration::from_secs(3))
        {
            bus::ACTIVE
        } else {
            bus::IDLE
        };
        if value.state != bus::ACTIVE {
            last = None;
            input = None;
        }
        value.level = if value.state == bus::ACTIVE {
            peak.min(31) as u8
        } else {
            0
        };
        let next = value.encode(bus::now());
        if slot.compare_exchange(word, next, Relaxed, Relaxed).is_err() {
            return;
        }
        word = next;
        thread::park_timeout(Duration::from_millis(230));
    }
    // A sleeping or suspended process may have lost the lease to another host.
    let _ = slot.compare_exchange(word, 0, Relaxed, Relaxed);
}

#[no_mangle]
extern "C" fn rg_live_create(personal: bool, rate: u32) -> *mut Reporter {
    let samples = Arc::new(Samples {
        flags: AtomicU32::new(0),
        peak: AtomicU32::new(0),
        ticks: AtomicU32::new(0),
        rate: AtomicU32::new(rate),
        personal,
    });
    let stats = samples.clone();
    match thread::Builder::new()
        .name("keyveil-level".into())
        .spawn(move || run(stats))
    {
        Ok(thread) => Box::into_raw(Box::new(Reporter { samples, thread })),
        Err(_) => std::ptr::null_mut(),
    }
}

// Safety contract for the bridge: OBS owns the handle and must stop signals
// and callbacks before calling destroy. Everything shared is atomic.
#[no_mangle]
unsafe extern "C" fn rg_live_flag(ptr: *const Reporter, flag: u32, value: bool) {
    let Some(handle) = ptr.as_ref() else { return };
    if value {
        handle.samples.flags.fetch_or(flag, Relaxed);
    } else {
        handle.samples.flags.fetch_and(!flag, Relaxed);
    }
}
#[no_mangle]
unsafe extern "C" fn rg_live_packet(ptr: *const Reporter, rate: u32, peak: f32, fault: bool) {
    let Some(handle) = ptr.as_ref() else { return };
    let s = &handle.samples;
    s.rate.store(rate, Relaxed);
    if fault {
        s.flags.fetch_or(FAULT, Relaxed);
    } else if s.flags.load(Relaxed) & FAULT != 0 {
        s.flags.fetch_and(!FAULT, Relaxed);
    }
    // Square-root scale gives quiet inputs enough visual range.
    s.peak
        .fetch_max((peak.min(1.).sqrt() * 31. + 0.5) as u32, Relaxed);
    s.ticks.fetch_add(1, Relaxed);
}
#[no_mangle]
unsafe extern "C" fn rg_live_destroy(ptr: *mut Reporter) {
    if !ptr.is_null() {
        let handle = Box::from_raw(ptr);
        handle.samples.flags.fetch_or(EXIT, Relaxed);
        handle.thread.thread().unpark();
        let _ = handle.thread.join();
    }
}
