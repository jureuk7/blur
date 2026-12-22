// SPDX-License-Identifier: GPL-2.0-or-later
//! Each live filter owns a single atomic word in a local, session-scoped page.
//! The word contains deciseconds, state, rate, two flags, and a coarse peak.
//! Never put audio, source names, keystrokes or account details in this page.
use std::sync::atomic::AtomicU64;

pub const SLOTS: usize = 32;
type Page = [AtomicU64; SLOTS];
const SIZE: usize = std::mem::size_of::<Page>();
pub const ACTIVE: u8 = 1;
pub const IDLE: u8 = 2;
pub const DISABLED: u8 = 3;
pub const MUTED: u8 = 4;
pub const FORMAT: u8 = 5;
pub const FAULT: u8 = 6;
pub const DETACHED: u8 = 7;

pub fn now() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
        / 100
}

// 35 bits of deciseconds since 1970, 19 bits of Hz, 3 status bits,
// 2 boolean flags and 5 bits of instantaneous level. One coherent read.
pub struct Status {
    pub state: u8,
    pub rate: u32,
    pub personal: bool,
    pub texture: bool,
    pub level: u8,
}
impl Status {
    pub fn encode(&self, time: u64) -> u64 {
        (time << 29)
            | (self.rate.min(524287) as u64) << 10
            | (self.state as u64 & 7) << 7
            | (self.personal as u64) << 6
            | (self.texture as u64) << 5
            | (self.level.min(31) as u64)
    }
    pub fn decode(word: u64, time: u64) -> Option<Self> {
        let age = time.wrapping_sub(word >> 29) & ((1 << 35) - 1);
        if word == 0 || age > 12 {
            return None;
        }
        Some(Self {
            rate: ((word >> 10) & 524287) as u32,
            state: ((word >> 7) & 7) as u8,
            personal: word & 64 != 0,
            texture: word & 32 != 0,
            level: (word & 31) as u8,
        })
    }
}

pub struct Channel(*mut Page, #[cfg(windows)] *mut std::ffi::c_void);
impl Channel {
    pub fn page(&self) -> &Page {
        // Native APIs return a page-aligned mapping of at least SIZE bytes.
        // The reference is borrowed from the mapping, which outlives the load.
        unsafe { &*self.0 }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::{
        ffi::{c_void, CString},
        fs::File,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::fs::MetadataExt,
        },
    };
    extern "C" {
        fn geteuid() -> u32;
        fn shm_open(name: *const i8, flags: i32, ...) -> i32;
        fn mmap(
            addr: *mut c_void,
            size: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: i64,
        ) -> *mut c_void;
        fn munmap(addr: *mut c_void, size: usize) -> i32;
    }
    impl Channel {
        pub fn open(writer: bool) -> Option<Self> {
            const O_RDWR: i32 = 2;
            const O_CREAT: i32 = 0x200;
            const O_EXCL: i32 = 0x800;
            const MAP_SHARED: i32 = 1;
            let uid = unsafe { geteuid() };
            let name = CString::new(format!("/kv-live-v1-{uid}")).ok()?;
            // Only the creator sizes the object. POSIX SHM on Darwin forbids
            // re-sizing an existing object. The OS clears the page on reboot.
            let mut fd = if writer {
                unsafe { shm_open(name.as_ptr(), O_RDWR | O_CREAT | O_EXCL, 0o600i32) }
            } else {
                -1
            };
            let created = fd >= 0;
            if !created {
                fd = unsafe { shm_open(name.as_ptr(), if writer { O_RDWR } else { 0 }, 0i32) };
            }
            if fd < 0 {
                return None;
            }
            let file = unsafe { File::from_raw_fd(fd) };
            if created {
                file.set_len(SIZE as u64).ok()?;
            }
            let meta = file.metadata().ok()?;
            if meta.uid() != uid || meta.mode() & 0o077 != 0 || meta.len() < SIZE as u64 {
                return None;
            }
            let ptr = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    SIZE,
                    if writer { 3 } else { 1 },
                    MAP_SHARED,
                    file.as_raw_fd(),
                    0,
                )
            };
            if ptr.is_null() || ptr as isize == -1 {
                return None;
            }
            Some(Self(ptr.cast()))
        }
    }
    impl Drop for Channel {
        fn drop(&mut self) {
            unsafe {
                munmap(self.0.cast(), SIZE);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingW(
            file: Handle,
            attrs: Handle,
            prot: u32,
            hi: u32,
            lo: u32,
            name: *const u16,
        ) -> Handle;
        fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn MapViewOfFile(
            mapping: Handle,
            access: u32,
            hi: u32,
            lo: u32,
            bytes: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(base: *mut c_void) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    impl Channel {
        pub fn open(writer: bool) -> Option<Self> {
            // Local is this Windows logon session. Use the process default
            // DACL and a pagefile-backed section. No disk path is created.
            const PAGE_READWRITE: u32 = 4;
            const FILE_MAP_READ: u32 = 4;
            const FILE_MAP_WRITE: u32 = 2;
            let name: Vec<u16> = "Local\\Keyveil-live-v1\0".encode_utf16().collect();
            let access = if writer {
                FILE_MAP_WRITE
            } else {
                FILE_MAP_READ
            };
            let h = unsafe {
                if writer {
                    CreateFileMappingW(
                        (-1isize) as Handle,
                        std::ptr::null_mut(),
                        PAGE_READWRITE,
                        0,
                        SIZE as u32,
                        name.as_ptr(),
                    )
                } else {
                    OpenFileMappingW(access, 0, name.as_ptr())
                }
            };
            if h.is_null() {
                return None;
            }
            let ptr = unsafe { MapViewOfFile(h, access, 0, 0, SIZE) };
            if ptr.is_null() {
                unsafe {
                    CloseHandle(h);
                }
                return None;
            }
            Some(Self(ptr.cast(), h))
        }
    }
    impl Drop for Channel {
        fn drop(&mut self) {
            unsafe {
                UnmapViewOfFile(self.0.cast());
                CloseHandle(self.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_expires_and_rejects_future_timestamps() {
        let before = Status {
            state: MUTED,
            rate: 44100,
            personal: true,
            texture: false,
            level: 23,
        };
        let word = before.encode(18000000000);
        let x = Status::decode(word, 18000000001).unwrap();
        assert_eq!((x.rate, x.state, x.level), (44100, MUTED, 23));
        assert!(x.personal && !x.texture);
        assert!(Status::decode(word, 18000000013).is_none());
        assert!(Status::decode(word, 17999999999).is_none());
        assert!(Status::decode(0, 0).is_none());
    }
}
