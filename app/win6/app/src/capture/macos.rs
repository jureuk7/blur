// Enumerating Core Audio inputs never starts I/O or requests permission.
// A user-initiated level check or recording binds to the selected UID.
use super::*;
use objc2::{
    class, msg_send,
    runtime::{AnyObject, Bool},
};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
    time::Duration,
};
type Queue = *mut c_void;
#[derive(Default)]
#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_packet: u32,
    frames_packet: u32,
    bytes_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}
#[repr(C)]
// Prefix of AudioQueueBuffer. The remaining fields belong to AudioToolbox.
struct Buffer {
    capacity: u32,
    data: *const i16,
    len: u32,
}
// AudioToolbox's 64-bit AudioStreamBasicDescription and AudioQueueBuffer prefix.
const _: () = {
    assert!(size_of::<Format>() == 40);
    assert!(std::mem::offset_of!(Buffer, data) == 8);
    assert!(std::mem::offset_of!(Buffer, len) == 16);
};
type Callback =
    unsafe extern "C" fn(*mut c_void, Queue, *mut Buffer, *const c_void, u32, *const c_void);
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioQueueNewInput(
        format: *const Format,
        callback: Callback,
        user: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, capacity: u32, buffer: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut Buffer,
        packets: u32,
        descriptions: *const c_void,
    ) -> i32;
    fn AudioQueueSetProperty(queue: Queue, key: u32, value: *const c_void, size: u32) -> i32;
    fn AudioQueueGetProperty(queue: Queue, key: u32, value: *mut c_void, size: *mut u32) -> i32;
    fn AudioQueueStart(queue: Queue, time: *const c_void) -> i32;
    fn AudioQueueDispose(queue: Queue, immediate: u8) -> i32;
}
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeAudio: *const AnyObject;
}

const SYSTEM: u32 = 1;
const GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const INPUT: u32 = u32::from_be_bytes(*b"inpt");
const CURRENT_DEVICE: u32 = u32::from_be_bytes(*b"aqcd");
type CFStringRef = *const c_void;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: &Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: &mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: &Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: &mut u32,
        dest: *mut c_void,
    ) -> i32;
}

#[repr(C)]
struct Range {
    start: isize,
    len: isize,
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringGetLength(value: CFStringRef) -> isize;
    fn CFStringGetCharacters(value: CFStringRef, range: Range, buffer: *mut u16);
    fn CFEqual(a: CFStringRef, b: CFStringRef) -> u8;
    fn CFRelease(value: CFStringRef);
}

// AudioHardwareBase.h transfers ownership of kAudioObjectPropertyName
// and kAudioDevicePropertyDeviceUID to the caller (including skipped devices).
struct OwnedString(CFStringRef);
impl Drop for OwnedString {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}
impl OwnedString {
    fn text(&self) -> Option<String> {
        let len = unsafe { CFStringGetLength(self.0) };
        if !(1..=65536).contains(&len) {
            return None;
        }
        let mut chars = vec![0u16; len as usize];
        unsafe { CFStringGetCharacters(self.0, Range { start: 0, len }, chars.as_mut_ptr()) };
        String::from_utf16(&chars).ok()
    }
}

// Only used below for known scalar, pointer and ASBD properties.
unsafe fn scalar<T: Default>(object: u32, key: &[u8; 4]) -> Option<T> {
    let address = Address {
        selector: u32::from_be_bytes(*key),
        scope: GLOBAL,
        element: 0,
    };
    let mut result = T::default();
    let mut size = size_of::<T>() as u32;
    let status = AudioObjectGetPropertyData(
        object,
        &address,
        0,
        null(),
        &mut size,
        (&raw mut result).cast(),
    );
    (status == 0 && size as usize == size_of::<T>()).then_some(result)
}
fn string_property(object: u32, key: &[u8; 4]) -> Option<OwnedString> {
    // Reject an unrelated property before interpreting the result as CFStringRef.
    if !matches!(key, b"uid " | b"lnam") {
        return None;
    }
    let value: CFStringRef = unsafe { scalar(object, key)? };
    if value.is_null() {
        None
    } else {
        Some(OwnedString(value))
    }
}
fn objects(object: u32, key: &[u8; 4], scope: u32) -> Option<Vec<u32>> {
    let address = Address {
        selector: u32::from_be_bytes(*key),
        scope,
        element: 0,
    };
    // A headset may disconnect between the size query and the copy.
    for _ in 0..3 {
        let mut size = 0;
        if unsafe { AudioObjectGetPropertyDataSize(object, &address, 0, null(), &mut size) } != 0
            || size > 1024 * 1024
            || size % 4 != 0
        {
            return None;
        }
        if size == 0 {
            return Some(Vec::new());
        }
        let mut ids = vec![0u32; (size / 4) as usize];
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                &address,
                0,
                null(),
                &mut size,
                ids.as_mut_ptr().cast(),
            )
        };
        if status == 0 && size % 4 == 0 && (size / 4) as usize <= ids.len() {
            ids.truncate((size / 4) as usize);
            return Some(ids);
        }
    }
    None
}
fn alive(object: u32) -> bool {
    unsafe { scalar::<u32>(object, b"livn") == Some(1) }
}
fn can_record(object: u32) -> bool {
    alive(object)
        && objects(object, b"stm#", INPUT).is_some_and(|streams| {
            streams.into_iter().any(|stream| {
                unsafe { scalar::<Format>(stream, b"sfmt") }.is_some_and(|f| f.channels > 0)
            })
        })
}

pub(super) fn inputs() -> Answer<Vec<InputDevice>> {
    let default = unsafe { scalar::<u32>(SYSTEM, b"dIn ") };
    let devices: Vec<_> = objects(SYSTEM, b"dev#", GLOBAL)
        .ok_or(DEVICE)?
        .into_iter()
        .filter(|&id| can_record(id))
        .filter_map(|object| {
            Some(InputDevice {
                id: string_property(object, b"uid ")?.text()?,
                name: string_property(object, b"lnam")?.text()?,
                is_default: Some(object) == default,
            })
        })
        .collect();
    Ok(order_devices(devices))
}

// Disambiguate duplicate hardware names by UID before putting the default
// first. A change to the system default must not swap two display labels.
fn order_devices(mut devices: Vec<InputDevice>) -> Vec<InputDevice> {
    devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    for group in devices.chunk_by_mut(|a, b| a.name == b.name) {
        if group.len() > 1 {
            for (i, device) in group.iter_mut().enumerate() {
                device.name.push_str(&format!(" ({})", i + 1));
            }
        }
    }
    devices.sort_by_key(|dev| !dev.is_default);
    devices
}

// Resolve the UID afresh after the permission dialog. Never fall back to
// another input, even when it shares the same human-readable name.
fn selected(id: &str) -> Answer<(u32, OwnedString)> {
    objects(SYSTEM, b"dev#", GLOBAL)
        .ok_or(DEVICE)?
        .into_iter()
        .find_map(|object| {
            let uid = string_property(object, b"uid ")?;
            (uid.text().as_deref() == Some(id) && can_record(object)).then_some((object, uid))
        })
        .ok_or_else(|| MISSING.into())
}

fn verify(q: Queue, uid: &OwnedString) -> Answer<()> {
    let mut current: CFStringRef = null();
    let mut size = size_of::<CFStringRef>() as u32;
    let status =
        unsafe { AudioQueueGetProperty(q, CURRENT_DEVICE, (&raw mut current).cast(), &mut size) };
    if status != 0 || size as usize != size_of::<CFStringRef>() || current.is_null() {
        return Err(MISSING.into());
    }
    // AudioQueue supplies a new CFString for each successful aqcd read.
    let current = OwnedString(current);
    if unsafe { CFEqual(current.0, uid.0) } == 0 {
        return Err(MISSING.into());
    }
    Ok(())
}

pub(super) fn access() -> &'static str {
    let status: isize = unsafe {
        msg_send![class!(AVCaptureDevice),authorizationStatusForMediaType:AVMediaTypeAudio]
    };
    match status {
        3 => "granted",
        0 => "unknown",
        _ => "denied",
    }
}
pub(super) fn authorized(take: Option<&Take>) -> Answer<()> {
    match access() {
        "granted" => return Ok(()),
        "unknown" => {}
        _ => return Err(DENIED.into()),
    }
    let class = class!(AVCaptureDevice);
    let (tx, rx) = std::sync::mpsc::channel();
    let handler = block2::RcBlock::new(move |granted: Bool| {
        let _ = tx.send(granted.as_bool());
    });
    unsafe {
        let _: () =
            msg_send![class,requestAccessForMediaType:AVMediaTypeAudio,completionHandler:&*handler];
    }
    let start = Instant::now();
    while start.elapsed().as_secs() < 120 {
        if let Some(take) = take {
            if take.stopped() { break; }
            take.check_client()?;
        }
        match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(true) => return Ok(()),
            Ok(false) => return Err(DENIED.into()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {}
        }
    }
    Err(STALE.into())
}

// A weak callback context keeps the buffer independent of teardown.
// Even a failed device disposal cannot pin the audio or expose a freed Take.
unsafe extern "C" fn input(
    user: *mut c_void,
    queue: Queue,
    buffer: *mut Buffer,
    _time: *const c_void,
    _n: u32,
    _desc: *const c_void,
) {
    let Some(take) = (*user.cast::<std::sync::Weak<Take>>()).upgrade() else {
        return;
    };
    if take.stopped() {
        return;
    }
    let b = &*buffer;
    if b.data.is_null() || b.len > b.capacity || b.len % 2 != 0 {
        take.failed.store(true, Ordering::Release);
        return;
    }
    let pcm = std::slice::from_raw_parts(b.data, (b.len / 2) as usize);
    if take.push(pcm) && AudioQueueEnqueueBuffer(queue, buffer, 0, null()) != 0 {
        take.failed.store(true, Ordering::Release);
    }
}
struct Input(Queue, *mut std::sync::Weak<Take>);
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            // Only successful synchronous disposal guarantees no future
            // callbacks. On failure leave the weak context valid.
            if AudioQueueDispose(self.0, 1) == 0 {
                drop(Box::from_raw(self.1));
            } else if let Some(take) = (*self.1).upgrade() {
                take.failed.store(true, Ordering::Release);
            }
        }
    }
}
pub(super) fn run(take: &Arc<Take>, device: &InputDevice) -> Answer<()> {
    if take.stopped() {
        return Ok(());
    }
    authorized(Some(take))?;
    take.check_client()?;
    if take.stopped() {
        return Ok(());
    }
    let (object, uid) = selected(&device.id)?;
    // Core Audio converts the selected input to packed mono linear PCM.
    let format = Format {
        rate: 48000.,
        id: u32::from_be_bytes(*b"lpcm"),
        flags: 4 | 8,
        bytes_packet: 2,
        frames_packet: 1,
        bytes_frame: 2,
        channels: 1,
        bits: 16,
        reserved: 0,
    };
    let mut q = null_mut();
    unsafe {
        let ctx = Box::into_raw(Box::new(Arc::downgrade(take)));
        if AudioQueueNewInput(&format, input, ctx.cast(), null(), null(), 0, &mut q) != 0
            || q.is_null()
        {
            drop(Box::from_raw(ctx));
            return Err(DEVICE.into());
        }
        let _queue = Input(q, ctx);
        if AudioQueueSetProperty(
            q,
            CURRENT_DEVICE,
            (&raw const uid.0).cast(),
            size_of::<CFStringRef>() as u32,
        ) != 0
        {
            return Err(if alive(object) { DEVICE } else { MISSING }.into());
        }
        verify(q, &uid)?;
        for _ in 0..5 {
            let mut buffer = null_mut();
            if AudioQueueAllocateBuffer(q, 3840, &mut buffer) != 0
                || AudioQueueEnqueueBuffer(q, buffer, 0, null()) != 0
            {
                return Err(DEVICE.into());
            }
        }
        if take.stopped() {
            return Ok(());
        }
        take.check_client()?;
        if AudioQueueStart(q, null()) != 0 {
            return Err(DEVICE.into());
        }
        let start = Instant::now();
        let mut last_check = start;
        while !take.stopped() {
            if last_check.elapsed() >= Duration::from_millis(300) {
                if !alive(object) {
                    return Err(MISSING.into());
                }
                last_check = Instant::now();
            }
            take.check(start)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        if !alive(object) {
            return Err(MISSING.into());
        }
        verify(q, &uid)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_labels_do_not_follow_the_system_default() {
        for preferred in ["a", "b"] {
            let devices = ["b", "a"]
                .into_iter()
                .map(|id| InputDevice {
                    id: id.into(),
                    name: "USB 마이크".into(),
                    is_default: id == preferred,
                })
                .collect();
            let ordered = order_devices(devices);
            assert_eq!(ordered[0].id, preferred);
            for d in ordered {
                assert_eq!(
                    d.name,
                    if d.id == "a" {
                        "USB 마이크 (1)"
                    } else {
                        "USB 마이크 (2)"
                    }
                );
            }
        }
    }
}
