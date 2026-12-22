//! Two training clips and an optional, independent audition take stay in RAM.
//! Saving recombined key fragments requires explicit opt-in.
use super::{acquire, Answer, Session};
use keyboard_mask::{
    hybrid::{Processor, DELAY},
    personal::{train, PersonalModel},
    profile,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{ipc::Response, AppHandle, Manager};

const HZ: usize = 48_000;
const MAX_FILE: usize = keyboard_mask::profile::MAX_FILE;
const READ_ERROR: &str = "개인 모델을 읽지 못했어요. 모델을 다시 만들어 주세요.";
const WRITE_ERROR: &str = "이 컴퓨터에 개인 모델을 저장할 수 없어요.";
const RETRY: &str = "잠시 후 다시 시도해 주세요.";
const INVALID: &str = "녹음한 소리를 불러올 수 없어요. 다시 녹음해 주세요.";
const MISSING: &str = "목소리와 키보드 소리를 각각 녹음해 주세요.";
const NO_MIX: &str = "말하면서 키보드를 치는 소리를 녹음해 주세요.";
const OTHER_DEVICE: &str = "목소리와 키보드 소리를 다른 마이크로 녹음했어요.";
const MIX_DEVICE: &str = "목소리를 녹음한 마이크로 다시 녹음해 주세요.";
const STALE: &str = "녹음 구간이 바뀌었어요. 다시 시도해 주세요.";

// Each accepted take owns a fresh allocation, even if it sounds identical to
// the previous take. A worker can compare identities without copying audio.
type Clip = Arc<Vec<u8>>;

struct Recording {
    candidate: Option<Arc<PersonalModel>>,
    clip: Clip,
    device: String,
}
type Slots = [Option<Recording>; 3];

#[derive(Default)]
pub(super) struct Calibration(Mutex<Slots>);

fn index(kind: &str) -> Answer<usize> {
    match kind {
        "voice" => Ok(0),
        "typing" => Ok(1),
        "mixed" => Ok(2),
        _ => Err(INVALID.into()),
    }
}

impl Calibration {
    pub(super) fn clear(&self) {
        if let Ok(mut slots) = self.0.lock() {
            *slots = Default::default();
        }
    }

    pub(super) fn recorded(&self, kind: &str, pcm: Vec<u8>, info: Value) -> Answer<Value> {
        let slot = index(kind)?;
        // These bounds apply to the retained training audio, not elapsed time.
        if pcm.len() < 6 * HZ * 2 {
            return Err("6초 이상 녹음해 주세요.".into());
        }
        if pcm.len() > 15 * HZ * 2 || pcm.len() % 2 != 0 {
            return Err(INVALID.into());
        }
        let device = info["deviceId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(INVALID)?;
        let mut slots = self.0.lock().map_err(|_| RETRY)?;
        if slot != 2 {
            // A successful retake invalidates the previous comparison. A
            // cancelled or failed recording does not replace any of the takes.
            slots[2] = None;
            if let Some(keys) = &mut slots[1] {
                keys.candidate = None;
            }
        }
        slots[slot] = Some(Recording {
            candidate: None,
            clip: Arc::new(pcm),
            device: device.to_owned(),
        });
        Ok(info)
    }

    fn get(&self, kind: &str) -> Answer<Clip> {
        self.0.lock().map_err(|_| RETRY)?[index(kind)?]
            .as_ref()
            .map(|r| r.clip.clone())
            .ok_or_else(|| if kind == "mixed" { NO_MIX } else { MISSING }.into())
    }

    fn training_pair(slots: &Slots) -> Answer<(&Recording, &Recording)> {
        let [Some(voice), Some(typing), _] = slots else {
            return Err(MISSING.into());
        };
        if voice.device != typing.device {
            return Err(OTHER_DEVICE.into());
        }
        Ok((voice, typing))
    }

    fn pair(&self) -> Answer<[Clip; 2]> {
        let slots = self.0.lock().map_err(|_| RETRY)?;
        let (voice, typing) = Self::training_pair(&slots)?;
        Ok([voice.clip.clone(), typing.clip.clone()])
    }

    fn preview_clips(&self) -> Answer<[Clip; 3]> {
        let slots = self.0.lock().map_err(|_| RETRY)?;
        let (voice, typing) = Self::training_pair(&slots)?;
        let mixed = slots[2].as_ref().ok_or(NO_MIX)?;
        if mixed.device != voice.device {
            return Err(MIX_DEVICE.into());
        }
        Ok([voice.clip.clone(), typing.clip.clone(), mixed.clip.clone()])
    }

    fn check_current(slots: &Slots, clips: &[Clip]) -> Answer<()> {
        for (slot, clip) in slots.iter().zip(clips) {
            if !slot.as_ref().is_some_and(|r| Arc::ptr_eq(&r.clip, clip)) {
                return Err(STALE.into());
            }
        }
        Ok(())
    }

    // Randomize the playback rhythm, not the bank between preview and save.
    // Retaking either training clip invalidates the bank. Never cache test audio.
    fn candidate(&self, pair: &[Clip; 2], taps: bool) -> Answer<PersonalModel> {
        let cached = {
            let slots = self.0.lock().map_err(|_| RETRY)?;
            Self::check_current(&slots, pair)?;
            slots[1].as_ref().and_then(|r| r.candidate.clone())
        };
        if let Some(model) = cached.filter(|m| m.has_taps() == taps) {
            return Ok((*model).clone());
        }
        let model = calibrate(&pair[0], &pair[1], taps)?;
        let mut slots = self.0.lock().map_err(|_| RETRY)?;
        Self::check_current(&slots, pair)?;
        slots[1].as_mut().ok_or(STALE)?.candidate = Some(Arc::new(model.clone()));
        Ok(model)
    }

    fn render_preview(&self, clips: &[Clip; 3], mode: &str, taps: bool) -> Answer<Vec<u8>> {
        let check = || {
            let slots = self.0.lock().map_err(|_| RETRY)?;
            Self::check_current(&slots, clips)
        };
        check()?;
        let [voice, typing, mixed] = clips;
        // Never consult or replace the persistent profile while auditioning.
        let model = match mode {
            "personal" => Some(self.candidate(&[voice.clone(), typing.clone()], taps)?),
            "default" => None,
            _ => return Err(INVALID.into()),
        };
        check()?;
        let mut processor = Processor::with_model(true, model)?;
        let pcm = processed_audio(mixed, &mut processor);
        processor.check()?;
        // Use the original monitor gain for all three variants. Never raise
        // a suppressed passage to match its original RMS or clip a new peak.
        let peak = pcm
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        let gain = monitor_gain(mixed)
            .min(32767. / f64::from(peak.max(1)))
            .max(1.);
        let bytes = wav_with_gain(&pcm, gain);
        check()?;
        Ok(bytes)
    }

    fn save_current(&self, pair: &[Clip; 2], path: &Path, bytes: &[u8]) -> Answer<Value> {
        // Retakes and cancellation can happen while training is off-thread.
        // Check and publish under one lock so stale audio never replaces a model.
        let mut slots = self.0.lock().map_err(|_| RETRY)?;
        Self::check_current(&slots, pair)?;
        let saved = save(path, bytes)?;
        *slots = Default::default();
        Ok(saved)
    }
}

fn processed_audio(pcm: &[u8], processor: &mut Processor) -> Vec<u8> {
    // Flush exactly the algorithmic delay and trim the leading silence, just
    // like file export. This also preserves partial final 10 ms blocks.
    samples(pcm)
        .into_iter()
        .chain(std::iter::repeat_n(0., DELAY))
        .map(|x| processor.process_sample(x))
        .skip(DELAY)
        .flat_map(|x| ((x * 32768.).round() as i16).to_le_bytes())
        .collect()
}

fn monitor_gain(pcm: &[u8]) -> f64 {
    // Quiet mics can be close to inaudible. Apply one bounded gain to
    // audition playback only. Training always uses the original level.
    let mut peak = 0.0_f64;
    let mut energy = 0.0_f64;
    for b in pcm.chunks_exact(2) {
        let x = f64::from(i16::from_le_bytes([b[0], b[1]]));
        peak = peak.max(x.abs());
        energy += x * x;
    }
    let rms = (energy / (pcm.len() / 2).max(1) as f64).sqrt();
    (2000.0 / rms.max(1.))
        .min(24000. / peak.max(1.))
        .clamp(1., 80.)
}

fn wav(pcm: &[u8]) -> Vec<u8> {
    wav_with_gain(pcm, monitor_gain(pcm))
}

fn wav_with_gain(pcm: &[u8], gain: f64) -> Vec<u8> {
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend_from_slice(&(HZ as u32).to_le_bytes());
    w.extend_from_slice(&(HZ as u32 * 2).to_le_bytes());
    w.extend_from_slice(b"\x02\0\x10\0data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    if gain == 1. {
        w.extend_from_slice(pcm);
    } else {
        for b in pcm.chunks_exact(2) {
            let x = f64::from(i16::from_le_bytes([b[0], b[1]]));
            w.extend_from_slice(&((x * gain).round() as i16).to_le_bytes());
        }
    }
    w
}

#[tauri::command]
pub(super) async fn personal_listen(app: AppHandle, kind: String) -> Answer<Response> {
    let session = Arc::clone(&*app.state::<Arc<Session>>());
    let clip = app.state::<Calibration>().get(&kind)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = session.comparing.lock().map_err(|_| RETRY)?;
        let audio = wav(&clip);
        if !Arc::ptr_eq(&clip, &app.state::<Calibration>().get(&kind)?) {
            return Err(STALE.into());
        }
        Ok(Response::new(audio))
    })
    .await
    .map_err(|_| "녹음 구간을 재생하지 못했어요.")?
}

#[tauri::command]
pub(super) async fn personal_preview(
    app: AppHandle,
    mode: String,
    taps: Option<bool>,
) -> Answer<Response> {
    let session = Arc::clone(&*app.state::<Arc<Session>>());
    let clips = app.state::<Calibration>().preview_clips()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = session.comparing.lock().map_err(|_| RETRY)?;
        app.state::<Calibration>()
            .render_preview(&clips, &mode, taps.unwrap_or(false))
            .map(Response::new)
    })
    .await
    .map_err(|_| "녹음 구간을 재생하지 못했어요.")?
}

fn samples(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.)
        .collect()
}

fn calibrate(voice: &[u8], typing: &[u8], taps: bool) -> Answer<PersonalModel> {
    let keys = samples(typing);
    let model = train(&samples(voice), &keys)?;
    if taps {
        model.with_taps(&keys)
    } else {
        Ok(model)
    }
}

fn check_name(name: &str) -> Answer<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
        return Err("모델 이름은 1~32자로 입력해 주세요.".into());
    }
    Ok(name)
}

fn envelope(name: &str, model: &PersonalModel) -> Answer<Vec<u8>> {
    let name = check_name(name)?;
    let mut bytes = b"KVP1".to_vec();
    bytes.extend_from_slice(&[1, name.len() as u8]);
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&model.encode());
    Ok(bytes)
}

fn empty() -> Value {
    json!({"exists":false,"enabled":false,"name":""})
}

fn status(data: &[u8]) -> Answer<Value> {
    if data.len() < 7 || data.len() > MAX_FILE || &data[..4] != b"KVP1" || data[4] > 1 {
        return Err(READ_ERROR.into());
    }
    let end = 6 + data[5] as usize;
    let name = std::str::from_utf8(data.get(6..end).ok_or(READ_ERROR)?).map_err(|_| READ_ERROR)?;
    let name = check_name(name).map_err(|_| READ_ERROR)?;
    PersonalModel::decode(&data[end..]).map_err(|_| READ_ERROR)?;
    Ok(json!({"exists":true,"enabled":data[4] == 1,"name":name}))
}

fn read(path: &Path) -> Answer<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(READ_ERROR.into()),
    };
    if !file.metadata().map_err(|_| READ_ERROR)?.is_file() {
        return Err(READ_ERROR.into());
    }
    let mut data = Vec::new();
    file.take(MAX_FILE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| READ_ERROR)?;
    Ok(Some(data))
}

fn save(path: &Path, data: &[u8]) -> Answer<Value> {
    // Validate the complete new envelope before replacing a working model.
    let summary = status(data)?;
    let parent = path.parent().ok_or(WRITE_ERROR)?;
    fs::create_dir_all(parent).map_err(|_| WRITE_ERROR)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| WRITE_ERROR)?;
    tmp.write_all(data).map_err(|_| WRITE_ERROR)?;
    tmp.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
    tmp.persist(path).map_err(|_| WRITE_ERROR)?;
    Ok(summary)
}

#[tauri::command]
pub(super) async fn personal_status() -> Answer<Value> {
    match read(&profile::path()?)? {
        Some(data) => status(&data),
        None => Ok(empty()),
    }
}

#[tauri::command]
pub(super) async fn personal_train(
    app: AppHandle,
    name: String,
    taps: Option<bool>,
) -> Answer<Value> {
    let lease = acquire(&app)?;
    check_name(&name)?;
    let pair = app.state::<Calibration>().pair()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lease.0.comparing.lock().map_err(|_| RETRY)?;
        let model = app
            .state::<Calibration>()
            .candidate(&pair, taps.unwrap_or(false))?;
        app.state::<Calibration>()
            .save_current(&pair, &profile::path()?, &envelope(&name, &model)?)
    })
    .await
    .map_err(|_| "개인 모델을 만들지 못했어요. 다시 시도해 주세요.")?
}

#[tauri::command]
pub(super) async fn personal_enable(app: AppHandle, enabled: bool) -> Answer<Value> {
    let _lease = acquire(&app)?;
    let path = profile::path()?;
    let mut data = read(&path)?.ok_or("먼저 개인 모델을 만들어 주세요.")?;
    status(&data)?;
    data[4] = u8::from(enabled);
    save(&path, &data)
}

#[tauri::command]
pub(super) async fn personal_delete(app: AppHandle) -> Answer<Value> {
    let _lease = acquire(&app)?;
    match fs::remove_file(profile::path()?) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(_) => return Err("개인 모델을 삭제하지 못했어요.".into()),
    }
    *app.state::<Calibration>().0.lock().map_err(|_| RETRY)? = Default::default();
    Ok(empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_preserves_exact_audio_length_including_partial_seconds() {
        for frames in [6 * HZ, 8 * HZ + 71, 15 * HZ] {
            let mut raw = vec![0u8; frames * 2];
            raw[..4].copy_from_slice(&[0, 128, 0, 64]);
            let file = wav(&raw);
            assert_eq!(&file[..4], b"RIFF");
            assert_eq!(&file[8..16], b"WAVEfmt ");
            assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 48000);
            assert_eq!(
                u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize,
                36 + raw.len()
            );
            assert_eq!(
                u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize,
                raw.len()
            );
            assert_eq!(&file[44..], raw);
            assert_eq!(&samples(&raw)[..2], &[-1., 0.5]);
        }
        let quiet = [10, 0, 20, 0];
        let boosted = wav(&quiet);
        assert_eq!(&boosted[44..], &[32, 3, 64, 6]);
        assert_eq!(samples(&quiet), [10. / 32768., 20. / 32768.]);
    }

    #[test]
    fn invalid_retakes_preserve_previous_recordings() {
        let state = Calibration::default();
        let data = vec![8; 2 * (HZ * 9 + 37)];
        let info = json!({"recorded":true, "duration":9.0007708333, "deviceId":"A"});
        assert_eq!(state.recorded("voice", data, info.clone()).unwrap(), info);
        let first = state.get("voice").unwrap();
        assert!(state.get("typing").is_err());
        assert!(state.pair().is_err());
        assert!(state
            .recorded("monitor", (*first).clone(), Value::Null)
            .is_err());
        for len in [0, 6 * HZ * 2 - 2, 6 * HZ * 2 + 1, 15 * HZ * 2 + 2] {
            assert!(state.recorded("voice", vec![0; len], Value::Null).is_err());
            assert!(Arc::ptr_eq(&first, &state.get("voice").unwrap()));
        }
    }

    #[test]
    fn mixed_duration_training_only_publishes_current_recordings() {
        let state = Calibration::default();
        for (kind, freq, seconds) in [("voice", 210_f32, 6), ("typing", 2650., 15)] {
            let data = (0..seconds * HZ)
                .flat_map(|n| {
                    ((1500. * (n as f32 * std::f32::consts::TAU * freq / HZ as f32).sin()) as i16)
                        .to_le_bytes()
                })
                .collect();
            state
                .recorded(kind, data, json!({"duration":seconds, "deviceId":"A"}))
                .unwrap();
        }
        let pair = state.pair().unwrap();
        let model = train(&samples(&pair[0]), &samples(&pair[1])).unwrap();
        let bytes = envelope("내 마이크", &model).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model");
        state
            .recorded("typing", (*pair[1]).clone(), json!({"deviceId":"A"}))
            .unwrap();
        assert_eq!(state.save_current(&pair, &path, &bytes).unwrap_err(), STALE);
        assert!(!path.exists());
        let current = state.pair().unwrap();
        assert!(state.save_current(&current, &path, b"corrupt").is_err());
        assert!(state.pair().is_ok());
        assert_eq!(
            state.save_current(&current, &path, &bytes).unwrap()["enabled"],
            true
        );
        assert!(state.get("voice").is_err());
        assert!(state.get("typing").is_err());

        for (kind, data) in [("voice", &pair[0]), ("typing", &pair[1])] {
            state
                .recorded(kind, (**data).clone(), json!({"deviceId":"A"}))
                .unwrap();
        }
        let cancelled = state.pair().unwrap();
        state.clear();
        let other = envelope("다른 마이크", &model).unwrap();
        assert_eq!(
            state.save_current(&cancelled, &path, &other).unwrap_err(),
            STALE
        );
        assert_eq!(read(&path).unwrap().unwrap(), bytes);
    }

    #[test]
    fn audition_uses_the_same_held_out_take_and_only_explicit_save_publishes() {
        let state = Calibration::default();
        let n = HZ * 6 + 157;
        let tone =
            |i: usize, hz: f32| 2000. * (i as f32 * std::f32::consts::TAU * hz / HZ as f32).sin();
        let record = |kind: &str, f: &dyn Fn(usize) -> f32| {
            let pcm: Vec<u8> = (0..n).flat_map(|i| (f(i) as i16).to_le_bytes()).collect();
            state
                .recorded(kind, pcm, json!({"deviceId":"fixture"}))
                .unwrap();
        };
        record("voice", &|i| tone(i, 210.));
        record("typing", &|i| tone(i, 2650.));
        let pair = state.pair().unwrap();
        assert_eq!(state.preview_clips().err().as_deref(), Some(NO_MIX));
        record("mixed", &|i| {
            tone(i, 210.) + tone(i, 2650.) * if i % 12000 < 1400 { 1. } else { 0. }
        });
        let clips = state.preview_clips().unwrap();
        assert!(Arc::ptr_eq(&pair[0], &clips[0]) && Arc::ptr_eq(&pair[1], &clips[1]));
        assert!(state.render_preview(&clips, "invalid", false).is_err());
        let raw = wav(&clips[2]);
        let base = state.render_preview(&clips, "default", false).unwrap();
        let local = state.render_preview(&clips, "personal", false).unwrap();
        for data in [&base, &local] {
            assert_eq!(&data[..44], &raw[..44]);
            assert_eq!(data.len(), 44 + 2 * n);
            assert!(data[44..].iter().any(|byte| *byte != 0));
            assert!(*data != raw);
        }
        assert!(base != local);
        let sampled = state.render_preview(&clips, "personal", true).unwrap();
        assert_eq!(sampled.len(), raw.len());
        let preview_bank = state.candidate(&pair, true).unwrap();
        assert!(preview_bank.has_taps());
        assert_eq!(
            preview_bank.encode(),
            state.candidate(&pair, true).unwrap().encode()
        );
        assert!(!state.candidate(&pair, false).unwrap().has_taps());
        // Deliberately change the test take. Both old workers are now stale,
        // but the optional audition must never become training data.
        record("mixed", &|i| tone(i, 450.));
        assert_eq!(
            state
                .render_preview(&clips, "personal", false)
                .err()
                .as_deref(),
            Some(STALE)
        );
        let training = state.pair().unwrap();
        assert!(Arc::ptr_eq(&pair[0], &training[0]) && Arc::ptr_eq(&pair[1], &training[1]));
        let before_save = state.preview_clips().unwrap();
        let model = train(&samples(&pair[0]), &samples(&pair[1])).unwrap();
        let bytes = envelope("test", &model).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model");
        state.save_current(&pair, &path, &bytes).unwrap();
        assert_eq!(read(&path).unwrap().unwrap(), bytes);
        assert!(state.get("mixed").is_err());
        assert_eq!(
            state
                .render_preview(&before_save, "default", false)
                .err()
                .as_deref(),
            Some(STALE)
        );
    }

    #[test]
    fn recordings_from_different_devices_never_train_or_replace_the_model() {
        let state = Calibration::default();
        let record = |kind: &str, device: &str| {
            state
                .recorded(kind, vec![5; HZ * 2 * 6], json!({"deviceId":device}))
                .unwrap();
        };
        record("voice", "a");
        record("typing", "b");
        assert_eq!(state.pair().err().as_deref(), Some(OTHER_DEVICE));
        assert_eq!(state.preview_clips().err().as_deref(), Some(OTHER_DEVICE));
        record("typing", "a");
        record("mixed", "b");
        assert!(state.pair().is_ok());
        assert_eq!(state.preview_clips().err().as_deref(), Some(MIX_DEVICE));
        record("mixed", "a");
        let old = state.preview_clips().unwrap();
        record("voice", "a");
        assert!(state.get("mixed").is_err());
        assert_eq!(
            state
                .render_preview(&old, "default", false)
                .err()
                .as_deref(),
            Some(STALE)
        );
        record("mixed", "a");
        let held = state.preview_clips().unwrap();
        state.clear();
        assert_eq!(
            state
                .render_preview(&held, "personal", false)
                .err()
                .as_deref(),
            Some(STALE)
        );
    }

    #[test]
    fn preview_compensates_processing_delay_even_on_partial_blocks() {
        let pcm: Vec<u8> = (0..HZ + 83)
            .flat_map(|n| ((2000. * (n as f32 * 0.1).sin()) as i16).to_le_bytes())
            .collect();
        let mut direct = Processor::with_model(false, None).unwrap();
        let mut delayed = samples(&pcm);
        delayed.resize(delayed.len() + DELAY, 0.);
        let reference: Vec<_> = delayed
            .into_iter()
            .map(|x| direct.process_sample(x))
            .collect();
        let out = processed_audio(&pcm, &mut Processor::with_model(false, None).unwrap());
        assert_eq!(out.len(), pcm.len());
        assert!(samples(&out)
            .into_iter()
            .zip(&reference[DELAY..])
            .all(|(a, b)| (a - b).abs() <= 1. / 32768.));
    }

    #[test]
    fn model_file_roundtrip_and_invalid_replacement() {
        let tone = |hz: f32| {
            (0..8 * HZ)
                .map(|i| 0.05 * (i as f32 * std::f32::consts::TAU * hz / HZ as f32).sin())
                .collect::<Vec<_>>()
        };
        let model = train(&tone(210.), &tone(2650.)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("subdir/model");
        assert!(read(&path).unwrap().is_none());
        assert!(envelope(&"가".repeat(33), &model).is_err());
        assert!(envelope("  ", &model).is_err());
        let mut original = envelope(" 내 마이크 ", &model).unwrap();
        assert!(original.len() < 32768);
        assert_eq!(
            save(&path, &original).unwrap(),
            json!({"name":"내 마이크","exists":true,"enabled":true})
        );
        original[4] = 0;
        assert_eq!(save(&path, &original).unwrap()["enabled"], false);
        assert!(save(&path, &original[..original.len() - 1]).is_err());
        assert_eq!(read(&path).unwrap().unwrap(), original);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        assert!(status(b"KVP1\x01\xffx").is_err());
        assert!(status(b"KVP1\x02\x01x").is_err());
    }
}
