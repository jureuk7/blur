//! Short, local audio comparisons and processed video previews. The webview provides indices, never paths.
use super::{binaries, history, Answer, Session};
use std::sync::Arc;
use tauri::{ipc::Response, AppHandle, Manager};

#[tauri::command]
pub(super) async fn compare_clip(
    app: AppHandle,
    start: f64,
    mic: usize,
    extras: Vec<usize>,
    texture: bool,
    history_id: Option<String>,
    include_removed: Option<bool>,
) -> Answer<Response> {
    monitor(
        app,
        start,
        mic,
        extras,
        texture,
        Preview::Audio(history_id, include_removed.unwrap_or(false)),
    )
    .await
}

#[tauri::command]
pub(super) async fn video_preview(
    app: AppHandle,
    start: f64,
    seconds: f64,
    mic: usize,
    extras: Vec<usize>,
    texture: bool,
) -> Answer<Response> {
    monitor(app, start, mic, extras, texture, Preview::Video(seconds)).await
}

enum Preview {
    Audio(Option<String>, bool),
    Video(f64),
}

async fn monitor(
    app: AppHandle,
    start: f64,
    mic: usize,
    extras: Vec<usize>,
    texture: bool,
    preview: Preview,
) -> Answer<Response> {
    let session = Arc::clone(&*app.state::<Arc<Session>>());
    let source = session
        .selected
        .lock()
        .map_err(|_| "파일을 다시 선택해 주세요.")?
        .clone()
        .ok_or("비교할 파일을 먼저 열어 주세요.")?;
    if !history::valid_tracks(mic, &extras, source.tracks) {
        return Err("마이크와 함께 들을 트랙을 다시 확인해 주세요.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        // Bound simultaneous FFmpeg processes without blocking saves or selections.
        let _guard = session
            .comparing
            .lock()
            .map_err(|_| "잠시 후 다시 비교해 주세요.")?;
        let check = || -> Answer<()> {
            source.check_unchanged()?;
            if session
                .selected
                .lock()
                .map_err(|_| "파일을 다시 선택해 주세요.")?
                .as_ref()
                != Some(&source)
            {
                return Err("비교할 파일이 바뀌었어요.".into());
            }
            Ok(())
        };
        check()?;
        let (ffmpeg, ffprobe) = binaries()?;
        let data = match preview {
            Preview::Audio(history_id, include_removed) => {
                let output = history_id
                    .as_deref()
                    .map(|id| history::comparison_output(&app, id, &source, mic, &extras, texture))
                    .transpose()?;
                rg_media::compare_monitor(
                    &ffmpeg,
                    &ffprobe,
                    &source.path,
                    output.as_deref(),
                    start,
                    mic,
                    &extras,
                    texture,
                    include_removed,
                )?
            }
            Preview::Video(seconds) => {
                session.check_mix(&source, mic, &extras)?;
                rg_media::video_preview(
                    &ffmpeg,
                    &ffprobe,
                    &source.path,
                    start,
                    seconds,
                    mic,
                    &extras,
                    texture,
                )?
            }
        };
        check()?;
        Ok(Response::new(data))
    })
    .await
    .map_err(|_| "선택한 구간을 불러오지 못했어요.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Selection, TrackReview};
    use std::time::SystemTime;
    #[test]
    fn preview_and_export_never_mix_unreviewed_or_overlapping_stems() {
        let session = Session::default();
        let source = Selection {
            path: "fixture.mkv".into(),
            size: 10,
            modified: SystemTime::UNIX_EPOCH,
            tracks: 3,
        };
        assert!(session.check_mix(&source, 0, &[]).is_ok());
        assert!(session.check_mix(&source, 0, &[1]).is_err());
        *session.review.lock().unwrap() = Some(TrackReview {
            source: source.clone(),
            mic: 0,
            rows: vec![
                serde_json::json!({"index":1,"kind":"candidate"}),
                serde_json::json!({"index":2,"kind":"overlap"}),
            ],
        });
        assert!(session.check_mix(&source, 0, &[1]).is_ok());
        assert!(session.check_mix(&source, 0, &[0]).is_err());
        assert!(session.check_mix(&source, 0, &[1, 2]).is_err());
        assert!(session.check_mix(&source, 2, &[1]).is_err());
        let changed = Selection { size: 11, ..source };
        assert!(session.check_mix(&changed, 0, &[1]).is_err());
    }
}
