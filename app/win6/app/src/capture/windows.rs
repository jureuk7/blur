use super::{Answer, InputDevice, Take, DEVICE, MISSING};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

const RATE: u32 = 48_000;
const COUNT: usize = 8;
const BLOCK: usize = RATE as usize / 25; // 40 ms
const HEADER: u32 = size_of::<WaveHeader>() as u32;
const WHDR_DONE: u32 = 1;
type Handle = *mut c_void;

// mmddk.h and mmeapi.h. Querying the mapper or a numeric ID via
// waveInMessage does not open the device or require an input stream.
const WAVE_MAPPER: u32 = u32::MAX;
const DRVM_MAPPER_PREFERRED_GET: u32 = 0x2000 + 21;
const DRV_QUERYFUNCTIONINSTANCEID: u32 = 0x0800 + 17;
const DRV_QUERYFUNCTIONINSTANCEIDSIZE: u32 = 0x0800 + 18;
const DRV_QUERYDEVICEINTERFACE: u32 = 0x0800 + 12;
const DRV_QUERYDEVICEINTERFACESIZE: u32 = 0x0800 + 13;

#[derive(Default)]
#[repr(C)]
struct WaveInCapsW {
    manufacturer: u16,
    product: u16,
    version: u32,
    name: [u16; 32],
    formats: u32,
    channels: u16,
    reserved: u16,
}
const _: () = assert!(size_of::<WaveInCapsW>() == 80);

#[repr(C, packed)]
struct WaveFormat {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    alignment: u16,
    bits: u16,
    extra: u16,
}

#[repr(C)]
struct WaveHeader {
    data: *mut i16,
    capacity: u32,
    recorded: u32,
    user: usize,
    flags: AtomicU32,
    loops: u32,
    next: *mut WaveHeader,
    reserved: usize,
}

struct Buffer {
    header: WaveHeader,
    pcm: [i16; BLOCK],
}

#[link(name = "winmm")]
extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveInGetDevCapsW(id: usize, caps: *mut WaveInCapsW, bytes: u32) -> u32;
    fn waveInGetID(device: Handle, id: *mut u32) -> u32;
    fn waveInMessage(device: Handle, message: u32, first: usize, second: usize) -> u32;
    fn waveInOpen(
        out: *mut Handle,
        id: u32,
        format: *const WaveFormat,
        callback: usize,
        user: usize,
        flags: u32,
    ) -> u32;
    fn waveInPrepareHeader(device: Handle, hdr: *mut WaveHeader, size: u32) -> u32;
    fn waveInAddBuffer(device: Handle, hdr: *mut WaveHeader, size: u32) -> u32;
    fn waveInStart(device: Handle) -> u32;
    fn waveInReset(device: Handle) -> u32;
    fn waveInUnprepareHeader(device: Handle, hdr: *mut WaveHeader, size: u32) -> u32;
    fn waveInClose(device: Handle) -> u32;
}

fn preferred() -> Option<u32> {
    let mut id = WAVE_MAPPER;
    let mut flags = 0_u32;
    let status = unsafe {
        waveInMessage(
            WAVE_MAPPER as Handle,
            DRVM_MAPPER_PREFERRED_GET,
            ptr::addr_of_mut!(id) as usize,
            ptr::addr_of_mut!(flags) as usize,
        )
    };
    (status == 0 && id != WAVE_MAPPER).then_some(id)
}

// WinMM's numeric indexes can be reassigned after an unplug or a change
// to the system default. Only an opaque endpoint identity may cross IPC.
fn query_id(index: u32, size_msg: u32, id_msg: u32) -> Option<String> {
    let mut bytes = 0_u32;
    let dev = index as Handle;
    if unsafe { waveInMessage(dev, size_msg, ptr::addr_of_mut!(bytes) as usize, 0) } != 0
        || !(4..=65536).contains(&bytes)
        || bytes % 2 != 0
    {
        return None;
    }
    let mut data = vec![0_u16; bytes as usize / 2];
    if unsafe { waveInMessage(dev, id_msg, data.as_mut_ptr() as usize, bytes as usize) } != 0 {
        return None;
    }
    let end = data.iter().position(|&ch| ch == 0)?;
    if end == 0 {
        return None;
    }
    String::from_utf16(&data[..end]).ok()
}

fn endpoint(index: u32) -> Option<String> {
    query_id(
        index,
        DRV_QUERYFUNCTIONINSTANCEIDSIZE,
        DRV_QUERYFUNCTIONINSTANCEID,
    )
    .map(|id| format!("win:{id}"))
    .or_else(|| {
        query_id(
            index,
            DRV_QUERYDEVICEINTERFACESIZE,
            DRV_QUERYDEVICEINTERFACE,
        )
        .map(|id| format!("interface:{id}"))
    })
}

pub(super) fn inputs() -> Answer<Vec<InputDevice>> {
    let count = unsafe { waveInGetNumDevs() };
    let default = preferred();
    let mut list: Vec<InputDevice> = Vec::new();
    for index in 0..count {
        let Some(id) = endpoint(index) else { continue };
        let mut caps = WaveInCapsW::default();
        let status = unsafe {
            waveInGetDevCapsW(index as usize, &mut caps, size_of::<WaveInCapsW>() as u32)
        };
        if status != 0 || caps.channels == 0 || endpoint(index).as_ref() != Some(&id) {
            continue;
        }
        let end = caps
            .name
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(caps.name.len());
        let name = String::from_utf16_lossy(&caps.name[..end])
            .trim()
            .to_owned();
        if name.is_empty() || list.iter().any(|d| d.id == id) {
            continue;
        }
        list.push(InputDevice {
            id,
            name,
            is_default: default == Some(index),
        });
    }
    if count != 0 && list.is_empty() {
        return Err(DEVICE.into());
    }
    distinguish_names(&mut list);
    Ok(list)
}

// WAVEINCAPSW truncates names to 31 UTF-16 code units, even for distinct
// microphones. Keep the suffix stable when Windows reorders the inputs.
fn distinguish_names(list: &mut [InputDevice]) {
    let mut names = std::collections::HashMap::<String, Vec<&mut InputDevice>>::new();
    for d in list {
        names.entry(d.name.clone()).or_default().push(d);
    }
    for group in names.values_mut().filter(|group| group.len() > 1) {
        group.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        for (i, d) in group.iter_mut().enumerate() {
            d.name.push_str(&format!(" ({})", i + 1));
        }
    }
}

struct Device {
    handle: Handle,
    buffers: Vec<*mut Buffer>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // CALLBACK_NULL: no callback can outlive this worker. Reset returns
        // queued headers, including any partial one, before unpreparing.
        unsafe {
            waveInReset(self.handle);
            for p in self.buffers.drain(..) {
                let header = ptr::addr_of_mut!((*p).header);
                if waveInUnprepareHeader(self.handle, header, HEADER) == 0 {
                    drop(Box::from_raw(p));
                }
                // A faulty driver may retain a header. Never free memory
                // while it still belongs to the driver.
            }
            waveInClose(self.handle);
        }
    }
}

pub(super) fn run(take: &Take, selected: &InputDevice) -> Answer<()> {
    if take.stopped() {
        return Ok(());
    }
    let format = WaveFormat {
        tag: 1,
        channels: 1,
        rate: RATE,
        bytes_per_second: RATE * 2,
        alignment: 2,
        bits: 16,
        extra: 0,
    };
    let mut handle = ptr::null_mut();
    let buffers = Vec::with_capacity(COUNT);
    let index = (0..unsafe { waveInGetNumDevs() })
        .find(|&i| endpoint(i).as_ref() == Some(&selected.id))
        .ok_or(MISSING)?;
    // Open exactly the selected device. Leave WAVE_FORMAT_DIRECT unset so
    // Windows can convert its native mix format to 48 kHz mono PCM.
    if unsafe { waveInOpen(&mut handle, index, &format, 0, 0, 0) } != 0 {
        return Err(DEVICE.into());
    }
    let mut device = Device { handle, buffers };
    // Close without starting if re-enumeration raced the open.
    let mut actual = WAVE_MAPPER;
    if unsafe { waveInGetID(handle, &mut actual) } != 0
        || actual == WAVE_MAPPER
        || endpoint(actual).as_ref() != Some(&selected.id)
    {
        return Err(MISSING.into());
    }
    for _ in 0..COUNT {
        let p = Box::into_raw(Box::new(Buffer {
            header: WaveHeader {
                data: ptr::null_mut(),
                capacity: (BLOCK * 2) as u32,
                recorded: 0,
                user: 0,
                flags: AtomicU32::new(0),
                loops: 0,
                next: ptr::null_mut(),
                reserved: 0,
            },
            pcm: [0; BLOCK],
        }));
        // Both the header and its PCM storage remain at stable addresses
        // until WinMM relinquishes them, including on partial setup failure.
        unsafe {
            let header = ptr::addr_of_mut!((*p).header);
            (*header).data = ptr::addr_of_mut!((*p).pcm).cast::<i16>();
            if waveInPrepareHeader(handle, header, HEADER) != 0 {
                drop(Box::from_raw(p));
                return Err(DEVICE.into());
            }
            device.buffers.push(p);
            if waveInAddBuffer(handle, header, HEADER) != 0 {
                return Err(DEVICE.into());
            }
        }
    }
    if take.stopped() {
        return Ok(());
    }
    take.check_client()?;
    if unsafe { waveInStart(handle) } != 0 {
        return Err(DEVICE.into());
    }
    let started = Instant::now();
    let mut i = 0;
    while !take.stopped() {
        take.check(started)?;
        // WinMM sets WHDR_DONE on buffer return. Inspect PCM only after
        // that transition and release the slice before requeueing it.
        unsafe {
            let header = ptr::addr_of_mut!((*device.buffers[i]).header);
            if (*header).flags.load(Ordering::Acquire) & WHDR_DONE == 0 {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let bytes = (*header).recorded as usize;
            if bytes > BLOCK * 2 || bytes % 2 != 0 {
                return Err(DEVICE.into());
            }
            if !take.push(std::slice::from_raw_parts((*header).data, bytes / 2)) {
                break;
            }
            (*header).recorded = 0;
            if waveInAddBuffer(handle, header, HEADER) != 0 {
                return Err(DEVICE.into());
            }
        }
        i = (i + 1) % COUNT;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_names_use_identity_order_without_reordering_the_list() {
        let input = |id: &str, name: &str, is_default| InputDevice {
            id: id.into(),
            name: name.into(),
            is_default,
        };
        let mut devices = [
            input("z", "마이크", true),
            input("headset", "Headset", false),
            input("a", "마이크", false),
        ];
        distinguish_names(&mut devices);
        assert!(devices[0].is_default);
        assert_eq!(devices[0].name, "마이크 (2)");
        assert_eq!(devices[1].name, "Headset");
        assert_eq!(devices[2].name, "마이크 (1)");
    }
}
