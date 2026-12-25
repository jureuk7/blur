//! Enumerating inputs never opens a microphone. The level test is opt-in and
//! retains no samples. Recording continues until explicit stop or cancellation.
//! The best contiguous training window is selected with bounded memory.
//! Device ownership ends even if the webview stops polling.
use super::{personal::Calibration, Answer};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};
use tauri::{AppHandle, Manager};

const RATE: usize = 48_000;
const MIN_FRAMES: usize = 6 * RATE;
const WINDOW: usize = 15 * RATE;
const STALL_MS: u64 = 5_000;
const SHORT: &str = "6초 이상 녹음해 주세요.";
const TEST_FRAMES: usize = 10 * RATE;
const COUNTDOWN: usize = 3 * RATE;
#[cfg(not(windows))]
const DEVICE: &str =
    "마이크에서 소리를 받지 못했어요. 연결 상태를 확인하거나 다른 마이크를 골라 주세요.";
#[cfg(windows)]
const DEVICE: &str = "마이크를 사용할 수 없어요. 연결 상태와 Windows 설정의 데스크톱 앱 마이크 접근 권한을 확인해 주세요.";
const MISSING: &str = "마이크 연결이 끊겼어요. 다시 연결하거나 다른 마이크를 골라 주세요.";
#[cfg(target_os = "macos")]
const DENIED: &str = "시스템 설정 → 개인정보 보호 및 보안 → 마이크에서 blur의 마이크 접근을 허용해 주세요.";

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct InputDevice {
    id: String,
    name: String,
    is_default: bool,
}
fn select_device(devices: Vec<InputDevice>, id: &str) -> Answer<InputDevice> {
    devices
        .into_iter()
        .find(|d| !id.is_empty() && d.id == id)
        .ok_or_else(|| MISSING.to_owned())
}

const STALE: &str = "종료된 녹음이에요. 다시 녹음해 주세요.";

// The best and current windows often overlap. Keep their common tail in
// the ring, copying just a single expired sample as it leaves. Each fresh
// best starts with an empty prefix. The callback never allocates or copies
// an entire window; storage is bounded regardless of the recording length.
struct TrainingWindow {
    ring: Vec<i16>,
    expired: Vec<i16>,
    first: usize,
    score: u64,
    best: u64,
}
impl TrainingWindow {
    fn new() -> Self {
        Self {
            ring: Vec::with_capacity(WINDOW),
            expired: Vec::with_capacity(WINDOW),
            first: 0,
            score: 0,
            best: 0,
        }
    }
    fn activity(sample: i16) -> u64 {
        // Ignore near-zero dither and cap peaks so one loud click cannot
        // outweigh sustained quieter activity.
        u64::from(sample.unsigned_abs().saturating_sub(8).min(512))
    }
    fn push(&mut self, samples: &[i16]) {
        for &sample in samples {
            if self.ring.len() < WINDOW {
                self.ring.push(sample);
            } else {
                let old = std::mem::replace(&mut self.ring[self.first], sample);
                self.first = (self.first + 1) % WINDOW;
                if self.expired.len() < WINDOW {
                    self.expired.push(old);
                }
                self.score -= Self::activity(old);
            }
            self.score += Self::activity(sample);
            if self.score > self.best {
                self.best = self.score;
                self.expired.clear();
            }
        }
    }
    fn selected(&self) -> impl Iterator<Item = i16> + '_ {
        self.expired
            .iter()
            .chain(&self.ring[self.first..])
            .chain(&self.ring[..self.first])
            .take(self.ring.len())
            .copied()
    }
    fn into_pcm(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.ring.len() * 2);
        for sample in self.selected() {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }
}

struct Take {
    kind: String,
    device: InputDevice,
    countdown: AtomicU32,
    received: AtomicBool,
    signal_samples: AtomicU32,
    audio: Mutex<Option<TrainingWindow>>,
    frames: AtomicU64,
    stop_requested: AtomicBool,
    created: Instant,
    last_poll_ms: AtomicU64,
    last_audio_ms: AtomicU64,
    level: AtomicU32,
    cancel: AtomicBool,
    failed: AtomicBool,
    result: Mutex<Option<Answer<()>>>,
}

impl Take {
    fn new(kind: String, device: InputDevice) -> Answer<Self> {
        if !matches!(kind.as_str(), "voice" | "typing" | "mixed" | "monitor") {
            return Err(STALE.into());
        }
        let monitor = kind == "monitor";
        Ok(Self {
            kind,
            device,
            received: AtomicBool::new(false),
            signal_samples: AtomicU32::new(0),
            countdown: AtomicU32::new(if monitor { 0 } else { COUNTDOWN as u32 }),
            audio: Mutex::new((!monitor).then(TrainingWindow::new)),
            frames: AtomicU64::new(0),
            stop_requested: AtomicBool::new(false),
            created: Instant::now(),
            last_poll_ms: AtomicU64::new(0),
            last_audio_ms: AtomicU64::new(0),
            level: AtomicU32::new(0),
            cancel: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            result: Mutex::default(),
        })
    }
    fn monitor(&self) -> bool {
        self.kind == "monitor"
    }
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
            || self.failed.load(Ordering::Acquire)
            || self.stop_requested.load(Ordering::Acquire)
            || (self.monitor() && self.frames.load(Ordering::Acquire) >= TEST_FRAMES as u64)
    }
    fn elapsed_ms(&self) -> u64 {
        self.created.elapsed().as_millis() as u64
    }
    fn check_client(&self) -> Answer<()> {
        let last = self.last_poll_ms.load(Ordering::Acquire);
        if self.elapsed_ms().saturating_sub(last) >= STALL_MS {
            return Err(STALE.into());
        }
        Ok(())
    }
    fn check(&self, started: Instant) -> Answer<()> {
        self.check_client()?;
        // Starting the driver and waiting for permission need not deliver
        // audio. Only apply the audio timeout after the device starts.
        let last = self.last_audio_ms.load(Ordering::Acquire);
        if started.elapsed().as_millis() >= u128::from(STALL_MS)
            && self.elapsed_ms().saturating_sub(last) >= STALL_MS
        {
            return Err(DEVICE.into());
        }
        Ok(())
    }
    // Both host APIs deliver 48k mono signed PCM16. Memory was reserved
    // before the device opened, and the UI only reads atomic counters.
    fn push(&self, samples: &[i16]) -> bool {
        if self.stopped() {
            return false;
        }
        // The host feeds a single serial stream. Use sample counts for both
        // the countdown and monitor timeout, independent of permission/UI latency.
        if samples.is_empty() {
            return true;
        }
        self.last_audio_ms
            .store(self.elapsed_ms(), Ordering::Release);
        let remaining = self.countdown.load(Ordering::Relaxed) as usize;
        let skip = remaining.min(samples.len());
        self.countdown
            .store((remaining - skip) as u32, Ordering::Release);
        self.received.store(true, Ordering::Release);
        let count = self.frames.load(Ordering::Relaxed);
        let chunk = &samples[skip..];
        let chunk = if self.monitor() {
            &chunk[..chunk.len().min(TEST_FRAMES - count as usize)]
        } else {
            chunk
        };
        if chunk.is_empty() {
            return true;
        }
        let peak = chunk.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        self.level.fetch_max(peak.into(), Ordering::Relaxed);
        if self.monitor() {
            // A single transient or non-zero background dither is not a
            // successful signal test. Count non-trivial samples across packets.
            let active = chunk.iter().filter(|s| s.unsigned_abs() >= 100).count();
            self.signal_samples
                .fetch_add(active as u32, Ordering::Relaxed);
        } else {
            let Ok(mut audio) = self.audio.lock() else {
                self.failed.store(true, Ordering::Release);
                return false;
            };
            let Some(window) = audio.as_mut() else {
                self.failed.store(true, Ordering::Release);
                return false;
            };
            window.push(chunk);
        }
        self.frames
            .store(count + chunk.len() as u64, Ordering::Release);
        !self.stopped()
    }
    fn finish(&self, result: Answer<()>) {
        if let Ok(mut slot) = self.result.lock() {
            let outcome = result.and_then(|_| {
                let frames = self.frames.load(Ordering::Acquire);
                if self.cancel.load(Ordering::Acquire) {
                    return Err(STALE.into());
                }
                if self.failed.load(Ordering::Acquire) {
                    return Err(DEVICE.into());
                }
                if self.monitor() {
                    return if frames == TEST_FRAMES as u64 {
                        Ok(())
                    } else {
                        Err(DEVICE.into())
                    };
                }
                if !self.stop_requested.load(Ordering::Acquire) || frames < MIN_FRAMES as u64 {
                    return Err(DEVICE.into());
                }
                let audio = self.audio.lock().map_err(|_| DEVICE)?;
                let data = audio.as_ref().ok_or(STALE)?;
                if !data.selected().any(|s| s.unsigned_abs() > 2) {
                    return Err(
                        "녹음에 소리가 없어요. 마이크의 음소거와 입력 음량을 확인해 주세요.".into(),
                    );
                }
                Ok(())
            });
            if outcome.is_err() {
                // A stalled webview may never poll for its error.
                if let Ok(mut audio) = self.audio.lock() {
                    *audio = None;
                }
            }
            *slot = Some(outcome);
        }
    }
    fn done(&self) -> Answer<bool> {
        match self.result.lock().map_err(|_| DEVICE)?.as_ref() {
            None => Ok(false),
            Some(Ok(())) => Ok(true),
            Some(Err(e)) => Err(e.clone()),
        }
    }
    fn info(&self) -> Value {
        let name = match self.kind.as_str() {
            "voice" => "목소리 녹음",
            "mixed" => "비교용 녹음",
            _ => "키보드 녹음",
        };
        let frames = self.frames.load(Ordering::Acquire);
        let total = frames as f64 / RATE as f64;
        let duration = frames.min(WINDOW as u64) as f64 / RATE as f64;
        json!({"name":name,"duration":duration,"totalDuration":total,"recorded":true,"deviceId":self.device.id,
            "tracks":[{"index":0,"title":self.device.name,"channels":1,"codec":"PCM"}]})
    }
    fn accept(&self, slots: &Calibration) -> Answer<Value> {
        if self.monitor() || !self.done()? || self.cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        let window = self.audio.lock().map_err(|_| DEVICE)?.take().ok_or(STALE)?;
        slots.recorded(&self.kind, window.into_pcm(), self.info())
    }
}

struct Job {
    id: u32,
    take: Arc<Take>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.take.cancel.store(true, Ordering::Release);
    }
}
#[derive(Default)]
pub(super) struct Recorder {
    next: AtomicU32,
    job: Mutex<Option<Job>>,
    hardware: Arc<Mutex<()>>,
}
impl Recorder {
    pub(super) fn is_active(&self) -> bool {
        self.job.lock().map_or(true, |job| job.is_some())
    }

    fn start(&self, kind: String, device: InputDevice) -> Answer<u32> {
        let mut job = self.job.lock().map_err(|_| DEVICE)?;
        // A reloaded webview cannot poll an abandoned session. Failed jobs
        // already released their input and hold no committable audio.
        if job.as_ref().is_some_and(|j| j.take.done().is_ok()) {
            return Err("진행 중인 녹음을 먼저 마쳐 주세요.".into());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let take = Arc::new(Take::new(kind, device)?);
        let worker = take.clone();
        let hardware = self.hardware.clone();
        std::thread::Builder::new()
            .name("keyveil-calibration".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    // A cancelled test may still be disposing its audio queue.
                    let _owner = hardware.lock().map_err(|_| DEVICE)?;
                    worker.check_client()?;
                    native::run(&worker, &worker.device)
                })
                .unwrap_or_else(|_| Err(DEVICE.into()));
                worker.finish(result);
            })
            .map_err(|_| DEVICE)?;
        *job = Some(Job { id, take });
        Ok(id)
    }
    fn poll(&self, id: u32) -> Answer<Value> {
        let mut job = self.job.lock().map_err(|_| DEVICE)?;
        let take = &job.as_ref().filter(|j| j.id == id).ok_or(STALE)?.take;
        let done = match take.done() {
            Ok(done) => done,
            Err(e) => {
                *job = None;
                return Err(e);
            }
        };
        if !done {
            if let Err(error) = take.check_client() {
                *job = None;
                return Err(error);
            }
            take.last_poll_ms
                .store(take.elapsed_ms(), Ordering::Release);
        }
        let seconds = take.frames.load(Ordering::Acquire) as f64 / RATE as f64;
        let level = (f64::from(take.level.swap(0, Ordering::Relaxed)) / 32768.).sqrt();
        let ready = take.received.load(Ordering::Acquire);
        let countdown = take.countdown.load(Ordering::Acquire).div_ceil(RATE as u32);
        let signal = take.signal_samples.load(Ordering::Acquire) >= 480;
        let test = take.monitor();
        let state = json!({"seconds":seconds, "level":level, "signal":signal,
            "ready":ready, "countdown":countdown, "done":done,
            "file":(done && !test).then(||take.info())});
        if done && test {
            *job = None;
        }
        Ok(state)
    }
    fn stop(&self, id: u32) -> Answer<()> {
        let job = self.job.lock().map_err(|_| DEVICE)?;
        let take = &job.as_ref().filter(|j| j.id == id).ok_or(STALE)?.take;
        if take.monitor() {
            return Err(STALE.into());
        }
        take.check_client()?;
        if take.frames.load(Ordering::Acquire) < MIN_FRAMES as u64 {
            return Err(SHORT.into());
        }
        // Only the worker sets done after the device has been released.
        take.stop_requested.store(true, Ordering::Release);
        Ok(())
    }
    fn accept(&self, id: u32, slots: &Calibration) -> Answer<Value> {
        let mut job = self.job.lock().map_err(|_| DEVICE)?;
        let take = &job.as_ref().filter(|j| j.id == id).ok_or(STALE)?.take;
        let summary = take.accept(slots)?;
        *job = None;
        Ok(summary)
    }
    fn cancel(&self, id: Option<u32>) {
        if let Ok(mut job) = self.job.lock() {
            if id.is_none() || job.as_ref().is_some_and(|j| Some(j.id) == id) {
                *job = None;
            }
        }
    }
}

// Querying status never starts recording. Only an explicit click requests access.
#[tauri::command]
pub(super) async fn microphone_access(request: bool) -> Answer<String> {
    #[cfg(target_os = "macos")]
    return tauri::async_runtime::spawn_blocking(move || {
        if request && native::access() == "unknown" {
            native::authorized(None)?;
        }
        Ok(native::access().to_owned())
    }).await.map_err(|_| DEVICE)?;
    #[cfg(not(target_os = "macos"))]
    {
        if request { personal_input_settings().await?; }
        Ok("unknown".into())
    }
}

// Link only to the OS microphone page. This never modifies a permission.
#[tauri::command]
pub(super) async fn personal_input_settings() -> Answer<()> {
    #[cfg(target_os = "macos")]
    let (opener, location) = (
        "/usr/bin/open",
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
    );
    #[cfg(windows)]
    let (opener, location) = ("explorer.exe", "ms-settings:privacy-microphone");
    #[cfg(any(windows, target_os = "macos"))]
    return tauri::async_runtime::spawn_blocking(move || {
        std::process::Command::new(opener)
            .arg(location)
            .status()
            .map(|_| ())
            .map_err(|_| DEVICE.to_owned())
    })
    .await
    .map_err(|_| DEVICE)?;
    #[cfg(not(any(windows, target_os = "macos")))]
    Err(DEVICE.into())
}

#[tauri::command]
pub(super) async fn personal_inputs() -> Answer<Value> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "macos")]
        let access = native::access();
        #[cfg(not(target_os = "macos"))]
        let access = "unknown";
        Ok(json!({"devices":native::inputs()?, "access":access}))
    })
    .await
    .map_err(|_| DEVICE)?
}

#[tauri::command]
pub(super) async fn personal_record_start(
    app: AppHandle,
    kind: String,
    device_id: String,
) -> Answer<u32> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = super::acquire(&app)?;
        let device = select_device(native::inputs()?, &device_id)?;
        app.state::<Recorder>().start(kind, device)
    })
    .await
    .map_err(|_| DEVICE)?
}
#[tauri::command]
pub(super) fn personal_record_poll(app: AppHandle, id: u32) -> Answer<Value> {
    app.state::<Recorder>().poll(id)
}
#[tauri::command]
pub(super) fn personal_record_stop(app: AppHandle, id: u32) -> Answer<()> {
    app.state::<Recorder>().stop(id)
}
#[tauri::command]
pub(super) fn personal_record_accept(app: AppHandle, id: u32) -> Answer<Value> {
    app.state::<Recorder>()
        .accept(id, &app.state::<Calibration>())
}
#[tauri::command]
pub(super) fn personal_record_cancel(app: AppHandle, id: u32) {
    app.state::<Recorder>().cancel(Some(id));
}
pub(super) fn clear(app: &AppHandle) {
    app.state::<Recorder>().cancel(None);
    app.state::<Calibration>().clear();
}
#[tauri::command]
pub(super) fn personal_clear(app: AppHandle) {
    clear(&app);
}

#[cfg(target_os = "macos")]
#[path = "capture/macos.rs"]
mod native;
#[cfg(windows)]
#[path = "capture/windows.rs"]
mod native;
#[cfg(not(any(windows, target_os = "macos")))]
mod native {
    use super::*;
    pub(super) fn inputs() -> Answer<Vec<InputDevice>> {
        Ok(Vec::new())
    }
    pub(super) fn run(_: &Take, _: &InputDevice) -> Answer<()> {
        Err(DEVICE.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Never open an actual microphone in a test. Feed arbitrary packet sizes
    // across the same boundary used by the platform callbacks.
    fn device() -> InputDevice {
        InputDevice {
            id: "usb-2".into(),
            name: "USB Mic".into(),
            is_default: false,
        }
    }
    fn fake(kind: &str, id: u32) -> (Recorder, Arc<Take>) {
        let take = Arc::new(Take::new(kind.into(), device()).unwrap());
        let recorder = Recorder::default();
        *recorder.job.lock().unwrap() = Some(Job {
            id,
            take: take.clone(),
        });
        (recorder, take)
    }
    #[test]
    fn manual_stop_waits_for_release_and_explicit_accept() {
        let (recorder, take) = fake("voice", 3);
        let slots = Calibration::default();
        assert!(take.push(&vec![190; COUNTDOWN]));
        assert!(take.push(&vec![120; 4800]));
        let p = recorder.poll(3).unwrap();
        assert_eq!(p["seconds"], 0.1);
        assert!(p["level"].as_f64().unwrap() > 0.);
        assert_eq!(p["done"], false);
        assert!(recorder.accept(3, &slots).is_err());
        assert_eq!(recorder.stop(3).unwrap_err(), SHORT);
        assert!(take.push(&vec![500; MIN_FRAMES - 4801]));
        assert_eq!(recorder.stop(3).unwrap_err(), SHORT);
        assert!(take.push(&[500]));
        assert_eq!(recorder.stop(4).unwrap_err(), STALE);
        assert!(!take.stopped());
        recorder.stop(3).unwrap();
        assert!(recorder.accept(3, &slots).is_err());
        assert!(!take.push(&[500; 2003]));
        assert_eq!(recorder.poll(3).unwrap()["done"], false);
        take.finish(Ok(()));
        let complete = recorder.poll(3).unwrap();
        assert_eq!(complete["done"], true);
        assert_eq!(complete["seconds"], 6.);
        assert_eq!(complete["file"]["duration"], 6.);
        assert_eq!(complete["file"]["totalDuration"], 6.);
        assert_eq!(complete["file"]["recorded"], true);
        assert_eq!(recorder.accept(3, &slots).unwrap(), complete["file"]);
        assert!(recorder.accept(3, &slots).is_err());
        assert!(take.audio.lock().unwrap().is_none());
    }
    #[test]
    fn mixed_capture_uses_the_same_countdown_and_explicit_accept() {
        let (recorder, take) = fake("mixed", 6);
        assert!(!take.monitor());
        let slots = Calibration::default();
        assert!(take.push(&vec![430; COUNTDOWN + MIN_FRAMES - 1]));
        assert_eq!(recorder.stop(6).unwrap_err(), SHORT);
        assert!(take.push(&[600; 12]));
        recorder.stop(6).unwrap();
        assert!(recorder.accept(6, &slots).is_err());
        take.finish(Ok(()));
        let info = recorder.accept(6, &slots).unwrap();
        assert_eq!(info["name"], "비교용 녹음");
        assert_eq!(info["deviceId"], device().id);
        assert_eq!(info["duration"], (MIN_FRAMES + 11) as f64 / RATE as f64);
        assert!(recorder.accept(6, &slots).is_err());
    }
    #[test]
    fn stale_ids_and_cancel_cannot_publish_audio() {
        let (recorder, take) = fake("typing", 88);
        recorder.cancel(Some(77));
        assert!(recorder.poll(77).is_err());
        assert!(take.push(&[900; 512]));
        recorder.cancel(Some(88));
        assert!(!take.push(&[900; 512]));
        take.finish(Ok(()));
        assert!(recorder.accept(88, &Calibration::default()).is_err());
        assert!(recorder.poll(88).is_err());
        let (r, t) = fake("typing", 89);
        assert!(t.push(&vec![900; COUNTDOWN + MIN_FRAMES]));
        r.stop(89).unwrap();
        t.finish(Ok(()));
        assert_eq!(r.poll(89).unwrap()["done"], true);
        r.cancel(None);
        assert!(r.accept(89, &Calibration::default()).is_err());
    }
    #[test]
    fn no_input_and_device_errors_release_the_slot() {
        let (r, t) = fake("voice", 2);
        assert!(t.push(&vec![0; COUNTDOWN + MIN_FRAMES]));
        r.stop(2).unwrap();
        t.finish(Ok(()));
        assert!(r.poll(2).is_err());
        assert!(r.job.lock().unwrap().is_none());
        let (r, t) = fake("typing", 3);
        t.finish(Err(DEVICE.into()));
        assert!(t.audio.lock().unwrap().is_none());
        assert_eq!(r.poll(3).unwrap_err(), DEVICE);
        assert!(r.job.lock().unwrap().is_none());
        assert!(Take::new("invalid".into(), device()).is_err());
    }

    #[test]
    fn monitor_retains_no_audio_and_cannot_commit() {
        let (r, t) = fake("monitor", 1);
        assert!(t.push(&[0; 4800]));
        assert_eq!(r.poll(1).unwrap()["signal"], false);
        assert!(t.push(&[420; 1920]));
        assert_eq!(r.poll(1).unwrap()["signal"], true);
        assert_eq!(r.stop(1).unwrap_err(), STALE);
        while t.push(&[128; 1001]) {}
        t.finish(Ok(()));
        assert!(t.audio.lock().unwrap().is_none());
        assert!(r.accept(1, &Calibration::default()).is_err());
        let x = r.poll(1).unwrap();
        assert_eq!(x["done"], true);
        assert_eq!(x["seconds"], 10.0);
        assert!(x["file"].is_null());
        assert!(r.job.lock().unwrap().is_none());
    }
    #[test]
    fn countdown_drops_only_lead_in_even_for_straddling_packets() {
        let (r, t) = fake("voice", 1);
        assert!(t.push(&vec![456; RATE]));
        assert_eq!(r.poll(1).unwrap()["countdown"], 2);
        assert_eq!(
            t.audio.lock().unwrap().as_ref().unwrap().selected().count(),
            0
        );
        assert!(t.push(&vec![456; 2 * RATE - 7]));
        let mut packet = vec![456; 7];
        packet.extend([987; 32]);
        assert!(t.push(&packet));
        assert!(t
            .audio
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .selected()
            .eq([987; 32]));
        assert!(t.push(&vec![345; 10 * RATE + RATE / 4 - 32]));
        r.stop(1).unwrap();
        t.finish(Ok(()));
        let f = r.poll(1).unwrap();
        assert_eq!(f["file"]["tracks"][0]["title"], "USB Mic");
        assert_eq!(f["file"]["deviceId"], "usb-2");
        assert_eq!(f["seconds"], 10.25);
        assert_eq!(f["file"]["duration"], 10.25);
        assert_eq!(r.accept(1, &Calibration::default()).unwrap(), f["file"]);
    }
    #[test]
    fn long_take_keeps_best_contiguous_window_even_after_full_rollover() {
        let (r, t) = fake("typing", 5);
        let initial = {
            let audio = t.audio.lock().unwrap();
            let data = audio.as_ref().unwrap();
            (data.ring.capacity(), data.expired.capacity())
        };
        // A long quiet interval including an isolated peak, followed by
        // identifiable activity of exactly the requested length.
        assert!(t.push(&vec![i16::MAX; COUNTDOWN + 1]));
        assert!(t.push(&vec![0; WINDOW + 13]));
        let active: Vec<_> = (0..WINDOW).map(|i| (i % 97) as i16 - 170).collect();
        for packet in active.chunks(2003) {
            assert!(t.push(packet));
        }
        for silence in [121, WINDOW - 121, 2 * WINDOW] {
            assert!(t.push(&vec![0; silence]));
            let audio = t.audio.lock().unwrap();
            let data = audio.as_ref().unwrap();
            assert!(data.selected().eq(active.iter().copied()));
            assert_eq!(initial, (data.ring.capacity(), data.expired.capacity()));
        }
        let running = r.poll(5).unwrap();
        assert_eq!(running["done"], false);
        let elapsed = (5 * WINDOW + 14) as f64 / RATE as f64;
        assert_eq!(running["seconds"], elapsed);
        r.stop(5).unwrap();
        t.finish(Ok(()));
        let info = r.accept(5, &Calibration::default()).unwrap();
        assert_eq!(info["duration"], 15.);
        assert_eq!(info["totalDuration"], elapsed);
    }

    #[test]
    fn a_new_best_replaces_expired_audio_and_remains_in_sample_order() {
        let mut w = TrainingWindow::new();
        w.push(&vec![96; WINDOW]);
        w.push(&vec![0; WINDOW + 23]);
        assert!(w.selected().all(|sample| sample == 96));
        let active: Vec<_> = (0..WINDOW).map(|i| (i % 125) as i16 + 200).collect();
        w.push(&active);
        w.push(&[0; 19]);
        let bytes = w.into_pcm();
        assert!(bytes
            .into_iter()
            .eq(active.into_iter().flat_map(i16::to_le_bytes)));
    }

    #[test]
    fn watchdog_requires_recent_audio_and_webview_but_has_no_total_time_limit() {
        let mut take = Take::new("voice".into(), device()).unwrap();
        take.created = Instant::now() - std::time::Duration::from_secs(3600);
        let started = take.created;
        assert_eq!(take.check_client().unwrap_err(), STALE);
        take.last_poll_ms
            .store(take.elapsed_ms(), Ordering::Release);
        // Permission may have been pending for a while. No samples are
        // required until the device actually starts.
        assert!(take.check(Instant::now()).is_ok());
        assert_eq!(take.check(started).unwrap_err(), DEVICE);
        assert!(take.push(&[20; 1000]));
        assert!(take.check(started).is_ok());
        take.last_poll_ms.store(0, Ordering::Release);
        assert_eq!(take.check(started).unwrap_err(), STALE);
    }

    #[test]
    fn device_exit_without_user_stop_never_commits() {
        let (r, t) = fake("typing", 7);
        assert!(t.push(&vec![900; COUNTDOWN + 16 * RATE]));
        t.finish(Ok(()));
        assert!(r.accept(7, &Calibration::default()).is_err());
        assert_eq!(r.poll(7).unwrap_err(), DEVICE);
        assert!(r.job.lock().unwrap().is_none());
    }

    #[test]
    fn lost_input_never_falls_back_to_default() {
        let d = InputDevice {
            id: "default".into(),
            name: "USB Mic".into(),
            is_default: true,
        };
        assert_eq!(
            select_device(vec![d.clone()], "usb-2").unwrap_err(),
            MISSING
        );
        assert!(select_device(vec![d.clone()], "").is_err());
        assert!(
            !select_device(vec![d, device()], "usb-2")
                .unwrap()
                .is_default
        );
    }
}
