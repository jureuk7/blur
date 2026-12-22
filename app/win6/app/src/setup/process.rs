//! Read-only OBS process detection. Return only a tri-state result to the UI.
//! No process handles are opened for termination, and no names are logged.

#[cfg(target_os = "macos")]
pub(super) fn running() -> Option<bool> {
    use std::ffi::c_void;

    extern "C" {
        fn sysctl(
            mib: *mut i32,
            count: u32,
            out: *mut c_void,
            bytes: *mut usize,
            new: *mut c_void,
            new_bytes: usize,
        ) -> i32;
    }
    // Darwin's 64-bit sysctl KERN_PROC_ALL ABI (sys/sysctl.h, sys/proc.h).
    // The single kernel snapshot also includes protected processes for which
    // proc_name(pid) can return EPERM. Ignore zombies awaiting collection.
    const RECORD: usize = 648;
    const PID: usize = 40;
    const NAME: usize = 243;
    const STATUS: usize = 36;
    const SZOMB: u8 = 5;
    let mut mib = [1, 14, 0, 0]; // CTL_KERN, KERN_PROC, KERN_PROC_ALL, 0
    for _ in 0..3 {
        let mut n = 0;
        // SAFETY: the MIB has four entries. A null output requests its size.
        if unsafe {
            sysctl(
                mib.as_mut_ptr(),
                4,
                std::ptr::null_mut(),
                &mut n,
                std::ptr::null_mut(),
                0,
            )
        } != 0
            || n == 0
            || n > 64 * 1024 * 1024
        {
            return None;
        }
        let mut data = vec![0u8; n + 128 * RECORD];
        n = data.len();
        // SAFETY: the size passed to sysctl exactly matches the byte buffer.
        if unsafe {
            sysctl(
                mib.as_mut_ptr(),
                4,
                data.as_mut_ptr().cast(),
                &mut n,
                std::ptr::null_mut(),
                0,
            )
        } != 0
        {
            // Processes may start between the size query and the snapshot.
            if std::io::Error::last_os_error().raw_os_error() == Some(12) {
                continue;
            }
            return None;
        }
        let records = data.get(..n)?.chunks_exact(RECORD);
        if !records.remainder().is_empty() {
            return None;
        }
        let mut self_seen = false;
        for row in records {
            let pid = u32::from_ne_bytes(row[PID..PID + 4].try_into().ok()?);
            self_seen |= pid == std::process::id();
            if row[STATUS] != SZOMB && &row[NAME..NAME + 4] == b"OBS\0" {
                return Some(true);
            }
        }
        // Unexpected ABI / filtered snapshot must never permit installation.
        return self_seen.then_some(false);
    }
    None
}

#[cfg(windows)]
pub(super) fn running() -> Option<bool> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[repr(C)]
    struct ProcessEntry32W {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        name: [u16; 260],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetLastError() -> u32;
    }
    const TH32CS_SNAPPROCESS: u32 = 2;
    const ERROR_NO_MORE_FILES: u32 = 18;
    // SAFETY: PROCESSENTRY32W contains only integers, initialized with dwSize.
    // The valid snapshot is closed exactly once, regardless of enumeration result.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return None;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut seen = false;
        let result = loop {
            if more == 0 {
                break (GetLastError() == ERROR_NO_MORE_FILES && seen).then_some(false);
            }
            seen |= entry.pid == std::process::id();
            let length = entry
                .name
                .iter()
                .position(|x| *x == 0)
                .unwrap_or(entry.name.len());
            if windows_obs(&entry.name[..length]) {
                break Some(true);
            }
            more = Process32NextW(snapshot, &mut entry);
        };
        CloseHandle(snapshot);
        result
    }
}

#[cfg(any(test, windows))]
fn windows_obs(name: &[u16]) -> bool {
    ["obs64.exe", "obs32.exe", "obs.exe"]
        .iter()
        .any(|expected| {
            name.len() == expected.len()
                && name
                    .iter()
                    .zip(expected.bytes())
                    .all(|(&c, b)| c <= 127 && (c as u8).eq_ignore_ascii_case(&b))
        })
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn running() -> Option<bool> {
    None
}

#[test]
fn exact_windows_executable_names() {
    for name in ["OBS64.EXE", "obs32.exe", "obs.exe"] {
        assert!(windows_obs(&name.encode_utf16().collect::<Vec<_>>()));
    }
    for name in [
        "obs-browser-page.exe",
        "obs-ffmpeg-mux.exe",
        "myobs64.exe",
        "obs64.exe.bak",
    ] {
        assert!(!windows_obs(&name.encode_utf16().collect::<Vec<_>>()));
    }
}
