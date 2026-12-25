#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::SystemTime,
};
use tauri::{Emitter, Manager};
mod capture;
mod check;
mod compare;
mod history;
mod layout;
mod live;
#[cfg(any(windows, test))]
mod media_tools;
mod personal;
mod screen;
mod setup;
mod updates;
mod waveform;
type Answer<T> = Result<T, String>;

#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
struct Selection {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
    tracks: usize,
}
impl Selection {
    fn check_unchanged(&self) -> Answer<()> {
        let meta = self
            .path
            .metadata()
            .map_err(|_| "원본을 찾을 수 없어요. 파일을 다시 선택해 주세요.")?;
        if self.size != meta.len() || meta.modified().ok() != Some(self.modified) {
            return Err("원본이 변경됐어요. 파일을 다시 열고 트랙을 확인해 주세요.".into());
        }
        Ok(())
    }
}
// A review only applies to one source fingerprint and one microphone.
struct TrackReview {
    source: Selection,
    mic: usize,
    rows: Vec<Value>,
}
impl TrackReview {
    fn allows(&self, source: &Selection, mic: usize, extras: &[usize]) -> bool {
        self.source == *source
            && self.mic == mic
            && extras.iter().all(|i| {
                self.rows.iter().any(|row| {
                    row["index"].as_u64() == Some(*i as u64)
                        && matches!(
                            row["kind"].as_str(),
                            Some("candidate" | "unknown" | "quiet")
                        )
                })
            })
    }
}
#[derive(Default)]
struct Session {
    selected: Mutex<Option<Selection>>,
    last_export: Mutex<Option<history::SavedOutput>>,
    comparing: Mutex<()>,
    review: Mutex<Option<TrackReview>>,
    scan: Mutex<Option<(u32, Arc<AtomicBool>)>>,
    busy: AtomicBool,
    stop: AtomicBool,
}
impl Session {
    // Preview and export must make the same decision about unprocessed stems.
    fn check_mix(&self, source: &Selection, mic: usize, extras: &[usize]) -> Answer<()> {
        if !history::valid_tracks(mic, extras, source.tracks) {
            return Err("저장할 트랙을 다시 골라 주세요.".into());
        }
        if !extras.is_empty()
            && !self
                .review
                .lock()
                .map_err(|_| "트랙을 다시 확인해 주세요.")?
                .as_ref()
                .is_some_and(|r| r.allows(source, mic, extras))
        {
            return Err(
                "원래 마이크 소리가 섞일 수 있어요. 저장할 트랙을 다시 확인해 주세요.".into(),
            );
        }
        Ok(())
    }
}
struct Lease(Arc<Session>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}
fn acquire(app: &tauri::AppHandle) -> Answer<Lease> {
    let s = Arc::clone(&*app.state::<Arc<Session>>());
    s.busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .map_err(|_| "다른 작업이 끝나면 다시 시도해 주세요.")?;
    s.stop.store(false, Ordering::Relaxed);
    Ok(Lease(s))
}
fn root_dir() -> Answer<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or_else(|| "앱이 있는 폴더를 찾을 수 없어요.".into())
}
fn binaries() -> Answer<(PathBuf, PathBuf)> {
    #[cfg(windows)]
    {
        // The Windows installer replaces only its own app directory.
        // Media tools stay in the adjacent managed directory across upgrades.
        let root = root_dir()?;
        let base = root.parent()
            .filter(|p| (p.ends_with("blur") || p.ends_with("Keyveil")) && (root.ends_with("app") || root.ends_with("pending")))
            .unwrap_or(&root);
        let d = base.join("tools");
        let paths = (d.join("ffmpeg.exe"), d.join("ffprobe.exe"));
        if media_tools::verified(&d) {
            return Ok(paths);
        }
        Err(
            "파일 편집 도구가 없어요. Windows 설치 파일을 다시 실행해 주세요."
                .into(),
        )
    }
    #[cfg(not(windows))]
    {
        let dir = root_dir()?;
        let mut dirs = Vec::new();
        if dir.ends_with("Contents/MacOS") {
            let resources = dir.parent().unwrap().join("Resources");
            dirs.push(resources.join("tools"));
            dirs.push(resources);
        }
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        for d in dirs {
            let paths = (d.join("ffmpeg"), d.join("ffprobe"));
            if paths.0.is_file() && paths.1.is_file() {
                return Ok(paths);
            }
        }
        Err("FFmpeg나 ffprobe를 찾을 수 없어요. 터미널에서 Homebrew로 ‘brew install ffmpeg’를 실행하고 파일을 다시 열어 주세요.".into())
    }
}

// Called from the blocking worker. AppKit must resolve its window handle
// and present its modal panel on the main thread.
fn show_dialog(
    window: &tauri::WebviewWindow,
    dialog: rfd::FileDialog,
    present: fn(rfd::FileDialog) -> Option<PathBuf>,
) -> Answer<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        let parent = window.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        window
            .run_on_main_thread(move || {
                let _ = tx.send(present(dialog.set_parent(&parent)));
            })
            .map_err(|_| "파일 선택 창을 열 수 없어요.")?;
        rx.recv().map_err(|_| "파일 선택이 중단됐어요.".into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(present(dialog.set_parent(window)))
    }
}
fn select(s: &Session, p: PathBuf) -> Answer<Option<Value>> {
    select_checked(s, p, None)
}
fn select_checked(s: &Session, p: PathBuf, expected: Option<&Selection>) -> Answer<Option<Value>> {
    if !p.is_absolute() {
        return Err("이 컴퓨터에 있는 파일을 선택해 주세요.".into());
    }
    if let Some(saved) = expected {
        saved.check_unchanged()?;
    }
    let (_, probe) = binaries()?;
    let info = rg_media::inspect(&probe, &p)?;
    let meta = p.metadata().map_err(|_| "파일을 열 수 없어요.")?;
    let name = p
        .file_name()
        .ok_or("파일 이름을 확인해 주세요.")?
        .to_string_lossy()
        .to_string();
    let sel = Selection {
        path: p,
        tracks: info.tracks.len(),
        size: meta.len(),
        modified: meta.modified().map_err(|_| "파일 정보를 읽을 수 없어요.")?,
    };
    // Finish all restore checks before replacing the editor's current source.
    if expected.is_some_and(|saved| saved != &sel) {
        return Err("원본이 변경됐어요. 파일을 다시 열고 트랙을 확인해 주세요.".into());
    }
    *s.selected.lock().map_err(|_| "앱을 다시 시작해 주세요.")? = Some(sel);
    Ok(Some(
        json!({"name":name,"size":meta.len(),"tracks":info.tracks,"duration":info.duration,"video":info.video}),
    ))
}

#[tauri::command]
async fn pick(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Answer<Option<Value>> {
    let lease = acquire(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        binaries()?;
        let Some(p) = show_dialog(
            &window,
            rfd::FileDialog::new()
                .set_title("녹화 파일 열기")
                .add_filter(
                    "영상 및 오디오",
                    &[
                        "mkv", "mp4", "mov", "webm", "m4a", "wav", "aac", "mp3", "flac", "ogg",
                    ],
                ),
            rfd::FileDialog::pick_file,
        )?
        else {
            return Ok(None);
        };
        select(&lease.0, p)
    })
    .await
    .map_err(|_| "파일을 선택하지 못했어요.")?
}
#[tauri::command]
async fn open_drop(app: tauri::AppHandle, path: String) -> Answer<Option<Value>> {
    let lease = acquire(&app)?;
    tauri::async_runtime::spawn_blocking(move || select(&lease.0, path.into()))
        .await
        .map_err(|_| "파일을 열지 못했어요.")?
}
async fn read_track_window<T: Send + 'static>(
    app: tauri::AppHandle,
    mic: usize,
    decode: impl FnOnce(&Path, &Path, usize) -> Answer<T> + Send + 'static,
) -> Answer<T> {
    let session = Arc::clone(&*app.state::<Arc<Session>>());
    let source = session
        .selected
        .lock()
        .map_err(|_| "파일을 다시 선택해 주세요.")?
        .clone()
        .ok_or("먼저 파일을 열어 주세요.")?;
    if mic >= source.tracks {
        return Err("마이크 트랙을 다시 선택해 주세요.".into());
    }
    // Never hold the conversion lease or the selection lock while decoding.
    tauri::async_runtime::spawn_blocking(move || {
        // Share the short-decode guard with A/B comparisons to bound FFmpeg jobs.
        let _guard = session
            .comparing
            .lock()
            .map_err(|_| "잠시 후 다시 시도해 주세요.")?;
        let check = || -> Answer<()> {
            source.check_unchanged()?;
            if session
                .selected
                .lock()
                .map_err(|_| "파일을 다시 선택해 주세요.")?
                .as_ref()
                != Some(&source)
            {
                return Err("선택한 파일이 바뀌었어요.".into());
            }
            Ok(())
        };
        check()?;
        let (ffmpeg, _) = binaries()?;
        let result = decode(&ffmpeg, &source.path, mic)?;
        check()?;
        Ok(result)
    })
    .await
    .map_err(|_| "선택한 트랙을 불러오지 못했어요.")?
}

#[tauri::command]
async fn waveform(app: tauri::AppHandle, mic: usize, start: Option<f64>) -> Answer<Value> {
    let (peaks, seconds) = read_track_window(app, mic, move |ff, path, index| match start {
        None => waveform::read(ff, path, index),
        Some(at) => waveform::read_at(ff, path, index, at),
    })
    .await?;
    Ok(json!({"peaks": peaks, "seconds": seconds}))
}

#[tauri::command]
async fn track_preview(
    app: tauri::AppHandle,
    mic: usize,
    start: Option<f64>,
) -> Answer<tauri::ipc::Response> {
    read_track_window(app, mic, move |ff, path, index| match start {
        None => waveform::preview(ff, path, index),
        Some(at) => waveform::preview_at(ff, path, index, at),
    })
    .await
    .map(tauri::ipc::Response::new)
}

#[tauri::command]
fn cancel_review(app: tauri::AppHandle, id: u32) {
    if let Ok(slot) = app.state::<Arc<Session>>().scan.lock() {
        if let Some((_, flag)) = slot.as_ref().filter(|(current, _)| *current == id) {
            flag.store(true, Ordering::Release);
        }
    }
}

#[tauri::command]
async fn review_tracks(app: tauri::AppHandle, mic: usize, id: u32) -> Answer<Vec<Value>> {
    let session = Arc::clone(&*app.state::<Arc<Session>>());
    let source = session
        .selected
        .lock()
        .map_err(|_| "파일을 다시 열어 주세요.")?
        .clone()
        .ok_or("먼저 파일을 열어 주세요.")?;
    if mic >= source.tracks {
        return Err("마이크 트랙을 다시 골라 주세요.".into());
    }
    // Independent of the file export cancel token. A late dismissal can only
    // cancel its own scan, never an export or a subsequent microphone review.
    let stop = Arc::new(AtomicBool::new(false));
    if let Some((_, previous)) = session
        .scan
        .lock()
        .map_err(|_| "트랙을 다시 확인해 주세요.")?
        .replace((id, stop.clone()))
    {
        previous.store(true, Ordering::Release);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut review = session
            .review
            .lock()
            .map_err(|_| "트랙 확인을 다시 시도해 주세요.")?;
        let check = || -> Answer<()> {
            if stop.load(Ordering::Acquire) {
                return Err("트랙 확인을 취소했어요.".into());
            }
            source.check_unchanged()?;
            if session
                .selected
                .lock()
                .map_err(|_| "파일을 다시 열어 주세요.")?
                .as_ref()
                != Some(&source)
            {
                return Err("파일이 바뀌었어요. 트랙을 다시 확인해 주세요.".into());
            }
            Ok(())
        };
        check()?;
        if let Some(r) = review
            .as_ref()
            .filter(|r| r.mic == mic && r.source == source)
        {
            return Ok(r.rows.clone());
        }
        let (ffmpeg, probe) = binaries()?;
        let info = rg_media::inspect(&probe, &source.path)?;
        let mut rows = screen::review_with_progress(
            &ffmpeg,
            &source.path,
            mic,
            source.tracks,
            info.duration,
            &stop,
            |value| {
                let _ = app.emit("review-progress", json!({"id":id, "value":value}));
            },
        )?;
        // The scanner compares at most the first two channels independently.
        // Do not give a multichannel downmix the same verdict as a stereo pair.
        for row in &mut rows {
            let index = row["index"].as_u64().unwrap_or(u64::MAX) as usize;
            if row["kind"] != "overlap"
                && (info.tracks[mic].channels > 2
                    || info.tracks.get(index).is_none_or(|t| t.channels > 2))
            {
                row["kind"] = json!("unknown");
            }
        }
        check()?;
        if rows.len() + 1 != source.tracks
            || rows
                .iter()
                .any(|row| row["index"].as_u64() == Some(mic as u64))
        {
            return Err("일부 트랙을 확인하지 못했어요.".into());
        }
        *review = Some(TrackReview {
            source,
            mic,
            rows: rows.clone(),
        });
        Ok(rows)
    })
    .await
    .map_err(|_| "트랙을 확인하지 못했어요.")?
}

#[tauri::command]
async fn render_file(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    mic: usize,
    extras: Vec<usize>,
    texture: bool,
    format: String,
    keep_separate: Option<bool>,
    project_title: Option<String>,
) -> Answer<Option<String>> {
    let project_title = history::clean_title(project_title.as_deref())?.map(str::to_owned);
    let lease = acquire(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let s = &lease.0;
        let source = s
            .selected
            .lock()
            .map_err(|_| "파일을 다시 선택해 주세요.")?
            .clone()
            .ok_or("먼저 파일을 열어 주세요.")?;
        let (ffmpeg, ffprobe) = binaries()?;
        if rg_media::ExportFormat::from_extension(&format).is_none() {
            return Err("저장 유형과 파일 형식을 다시 확인해 주세요.".into());
        }
        source.check_unchanged()?;
        s.check_mix(&source, mic, &extras)?;
        let p = &source.path;
        let stem = p
            .file_stem()
            .ok_or("원본 파일 이름을 확인해 주세요.")?
            .to_string_lossy();
        let Some(mut output) = show_dialog(
            &window,
            rfd::FileDialog::new()
                .set_title("새 파일로 저장")
                .set_directory(p.parent().ok_or("원본이 있는 폴더를 열 수 없어요.")?)
                .set_file_name(format!("{stem}-blur.{format}"))
                .add_filter(format.to_uppercase(), &[&format]),
            rfd::FileDialog::save_file,
        )?
        else {
            return Ok(None);
        };
        if output.extension().is_none() {
            output.set_extension(&format);
        }
        if !output
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|v| v.eq_ignore_ascii_case(&format))
        {
            return Err(format!(".{format} 확장자로 저장해 주세요."));
        }
        source.check_unchanged()?;
        let stems = keep_separate == Some(true) && format == "mkv" && !extras.is_empty();
        rg_media::export_tracks(
            &ffmpeg,
            &ffprobe,
            p,
            &output,
            mic,
            &extras,
            stems,
            texture,
            &s.stop,
            |v| {
                let _ = window.emit("progress", v);
            },
        )?;
        if let Ok(mut slot) = s.last_export.lock() {
            *slot = history::SavedOutput::new(&output).ok();
        }
        if let Err(message) = history::record(
            &app,
            source,
            &output,
            mic,
            extras,
            texture,
            format,
            project_title,
        ) {
            let _ = window.emit("history-error", message);
        }
        Ok(Some(output.to_string_lossy().to_string()))
    })
    .await
    .map_err(|_| "저장이 중단됐어요.")?
}
#[tauri::command]
fn cancel(app: tauri::AppHandle) {
    app.state::<Arc<Session>>()
        .stop
        .store(true, Ordering::Release);
}

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--self-test")
    {
        std::process::exit(check::run());
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(capture::Recorder::default())
        .manage(personal::Calibration::default())
        .manage(layout::Layout::default())
        .manage(Arc::new(Session::default()))
        .invoke_handler(tauri::generate_handler![
            capture::personal_inputs,
            capture::microphone_access,
            capture::personal_input_settings,
            capture::personal_record_start,
            capture::personal_record_poll,
            capture::personal_record_stop,
            capture::personal_record_accept,
            capture::personal_record_cancel,
            capture::personal_clear,
            personal::personal_status,
            personal::personal_listen,
            personal::personal_preview,
            personal::personal_train,
            personal::personal_enable,
            personal::personal_delete,
            #[cfg(windows)]
            layout::set_caption_color,
            layout::present_window,
            layout::preview_welcome,
            setup::typing_example,
            setup::setup_status,
            setup::obs_running,
            live::live_status,
            setup::install_obs,
            pick,
            open_drop,
            waveform,
            track_preview,
            review_tracks,
            cancel_review,
            compare::compare_clip,
            compare::video_preview,
            render_file,
            history::history_list,
            history::history_restore,
            history::history_rename,
            history::history_remove,
            history::history_clear,
            history::history_reveal,
            history::history_open,
            history::open_export,
            updates::check_update,
            updates::install_update,
            cancel
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let session = window.state::<Arc<Session>>();
                if session.busy.load(Ordering::Acquire) {
                    session.stop.store(true, Ordering::Release);
                    api.prevent_close();
                } else {
                    if let Ok(active) = session.scan.lock() {
                        if let Some((_, stop)) = active.as_ref() {
                            stop.store(true, Ordering::Release);
                        }
                    }
                    capture::clear(window.app_handle());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("blur failed to start");
}

#[cfg(test)]
mod review_tests {
    use super::*;
    #[test]
    fn export_cannot_bypass_the_reviewed_microphone_and_file() {
        let source = Selection {
            path: "clip.mkv".into(),
            size: 200,
            modified: SystemTime::UNIX_EPOCH,
            tracks: 4,
        };
        let s = Session::default();
        assert!(s.check_mix(&source, 0, &[]).is_ok());
        assert!(s.check_mix(&source, 0, &[2]).is_err());
        *s.review.lock().unwrap() = Some(TrackReview {
            source: source.clone(),
            mic: 0,
            rows: vec![
                json!({"index":1,"kind":"overlap"}),
                json!({"index":2,"kind":"candidate"}),
            ],
        });
        assert!(s.check_mix(&source, 0, &[1]).is_err());
        assert!(s.check_mix(&source, 0, &[2]).is_ok());
        assert!(s.check_mix(&source, 0, &[1, 2]).is_err());
        assert!(s.check_mix(&source, 0, &[3]).is_err());
        assert!(s.check_mix(&source, 1, &[2]).is_err());
        assert!(s
            .check_mix(
                &Selection {
                    size: 201,
                    ..source
                },
                0,
                &[2]
            )
            .is_err());
    }
}
