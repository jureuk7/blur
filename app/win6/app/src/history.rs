//! Per-machine export history. Sidebar titles are labels, never media paths.
use super::{acquire, select_checked, Answer, Selection, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const MAX_ENTRIES: usize = 50;
const READ_ERROR: &str = "기록을 불러올 수 없어요. 기록을 비우고 다시 시도해 주세요.";
const WRITE_ERROR: &str = "이 컴퓨터에 기록을 저장할 수 없어요.";
const MISSING: &str = "이 기록은 목록에 없어요.";
const REVEAL_ERROR: &str =
    "저장한 파일을 찾을 수 없어요. 파일을 옮겼거나 이름을 바꿨는지 확인해 주세요.";

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_title: Option<String>,
    saved_at: u64,
    source: Selection,
    output: PathBuf,
    #[serde(default)]
    output_stamp: Option<(u64, SystemTime)>,
    mic: usize,
    // The absence of extras identifies releases that wrote a single mixed track.
    // Keep this distinction across history rewrites, even for mic-only exports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extras: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game: Option<usize>,
    texture: bool,
    format: String,
}

// Keep the original filename as the fallback. Count Unicode scalars, not UTF-8
// bytes, and reject directional overrides that can disguise filenames.
pub(super) fn clean_title(raw: Option<&str>) -> Answer<Option<&str>> {
    let raw = raw.unwrap_or_default();
    let title = raw.trim();
    if title.chars().count() > 80
        || raw.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}')
        })
    {
        return Err("프로젝트 제목은 줄 바꿈 없이 80자 이내로 입력해 주세요.".into());
    }
    Ok((!title.is_empty()).then_some(title))
}

pub(super) fn valid_tracks(mic: usize, extras: &[usize], count: usize) -> bool {
    mic < count
        && extras.iter().all(|&index| index < count && index != mic)
        && extras.is_sorted_by(|a, b| a < b)
}

fn history_dir(app: &tauri::AppHandle) -> Answer<PathBuf> {
    app.path()
        .app_local_data_dir()
        .map_err(|_| "기록을 보관하는 폴더를 찾을 수 없어요.".into())
}

fn local_file_path(path: &Path) -> bool {
    if !path.is_absolute() || path.file_name().is_none() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path.components().any(|c| {
                matches!(c, Component::Normal(n)
                if n.to_string_lossy().contains([':', '"']))
            })
        {
            return false;
        }
    }
    true
}

impl Entry {
    fn extra_tracks(&self) -> &[usize] {
        self.extras.as_deref().unwrap_or(self.game.as_slice())
    }

    fn validate(&self) -> Answer<()> {
        if self.id.is_empty()
            || clean_title(self.project_title.as_deref()).map_err(|_| READ_ERROR)?
                != self.project_title.as_deref()
            || !local_file_path(&self.source.path)
            || !local_file_path(&self.output)
            || rg_media::ExportFormat::from_extension(&self.format).is_none()
            || !self
                .output
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(&self.format))
            || (self.extras.is_some() && self.game.is_some())
            || !valid_tracks(self.mic, self.extra_tracks(), self.source.tracks)
        {
            return Err(READ_ERROR.into());
        }
        Ok(())
    }

    fn summary(&self) -> Value {
        json!({
            "id":self.id,
            "projectTitle":self.project_title,
            "savedAt":self.saved_at,
            "name":self.source.path.file_name().unwrap_or_default().to_string_lossy(),
            "output":self.output.file_name().unwrap_or_default().to_string_lossy(),
            "mic":self.mic, "extras":self.extra_tracks(), "legacy":self.extras.is_none(),
            "texture":self.texture, "format":self.format,
        })
    }

    fn restore(self, session: &Session) -> Answer<Option<Value>> {
        self.validate()?;
        select_checked(session, self.source.path.clone(), Some(&self.source))
    }

    fn reveal(self) -> Answer<()> {
        self.validate()?;
        if !self.output.is_file() {
            return Err(REVEAL_ERROR.into());
        }
        reveal_file(&self.output)
    }
}

fn read(dir: &Path) -> Answer<Vec<Entry>> {
    let f = match File::open(dir.join("history.json")) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(READ_ERROR.into()),
    };
    let meta = f.metadata().map_err(|_| READ_ERROR)?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err(READ_ERROR.into());
    }
    let entries: Vec<Entry> =
        serde_json::from_reader(std::io::BufReader::new(f)).map_err(|_| READ_ERROR)?;
    if entries.len() > MAX_ENTRIES {
        return Err(READ_ERROR.into());
    }
    for entry in &entries {
        entry.validate()?;
    }
    Ok(entries)
}

fn find(dir: &Path, id: &str) -> Answer<Entry> {
    read(dir)?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| MISSING.into())
}

/// A successful export is usable even if writing the history file failed.
/// The renderer does not get a general-purpose "open path" command.
#[derive(Clone)]
pub(super) struct SavedOutput {
    path: PathBuf,
    stamp: (u64, SystemTime),
}

impl SavedOutput {
    pub(super) fn new(path: &Path) -> Answer<Self> {
        let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
        if !local_file_path(path) || rg_media::ExportFormat::from_extension(&ext).is_none()
            || !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
            return Err(REVEAL_ERROR.into());
        }
        Ok(Self { path: path.to_owned(), stamp: output_stamp(path)? })
    }

    fn open(&self, folder: bool) -> Answer<()> {
        if Self::new(&self.path)?.stamp != self.stamp {
            return Err("저장한 뒤 파일이 바뀌었어요. 폴더에서 파일을 확인해 주세요.".into());
        }
        if folder {
            return reveal_file(&self.path);
        }
        tauri_plugin_opener::open_path(&self.path, None::<&str>)
            .map_err(|_| "파일을 열지 못했어요. 이 형식을 재생할 앱이 있는지 확인해 주세요.".into())
    }
}

#[tauri::command]
pub(super) async fn open_export(app: AppHandle, folder: bool) -> Answer<()> {
    let saved = app.state::<std::sync::Arc<Session>>().last_export.lock()
        .map_err(|_| REVEAL_ERROR)?.clone().ok_or(REVEAL_ERROR)?;
    tauri::async_runtime::spawn_blocking(move || saved.open(folder)).await.map_err(|_| REVEAL_ERROR)?
}

#[tauri::command]
pub(super) async fn history_open(app: AppHandle, id: String) -> Answer<()> {
    with_history(app, move |dir| {
        let entry = find(dir, &id)?;
        entry.validate()?;
        let output = SavedOutput::new(&entry.output)?;
        if Some(output.stamp) != entry.output_stamp {
            return Err("저장했을 때와 같은 파일인지 확인할 수 없어요. 폴더에서 직접 열어 주세요.".into());
        }
        output.open(false)
    }).await
}

#[cfg(test)]
mod saved_output_tests {
    use super::*;

    #[test]
    fn only_an_unchanged_media_export_can_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("내 영상 & clip.MP4");
        fs::write(&file, "media").unwrap();
        let saved = SavedOutput::new(&file).unwrap();
        fs::write(&file, "replacement").unwrap();
        assert!(saved.open(false).is_err());
        fs::remove_file(&file).unwrap();
        assert!(saved.open(true).is_err());
        for name in ["test", "movie.mp4.exe", "music.m4a.url"] {
            let file = dir.path().join(name);
            fs::write(&file, []).unwrap();
            assert!(SavedOutput::new(&file).is_err());
        }
        assert!(SavedOutput::new(Path::new("relative.mp4")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("test"), &file).unwrap();
            assert!(SavedOutput::new(&file).is_err());
        }
    }
}

fn output_stamp(path: &Path) -> Answer<(u64, SystemTime)> {
    let meta = path.metadata().map_err(|_| REVEAL_ERROR)?;
    if !meta.is_file() {
        return Err(REVEAL_ERROR.into());
    }
    Ok((meta.len(), meta.modified().map_err(|_| REVEAL_ERROR)?))
}

impl Entry {
    fn matching_output(
        self,
        source: &Selection,
        mic: usize,
        extras: &[usize],
        texture: bool,
    ) -> Answer<PathBuf> {
        self.validate()?;
        if self.source != *source
            || self.mic != mic
            || self.extra_tracks() != extras
            || self.texture != texture
        {
            return Err("파일이나 설정이 저장할 때와 달라요. 기록에서 다시 열어 주세요.".into());
        }
        let stamp = output_stamp(&self.output)?;
        // Older releases recorded only the save time. Allow filesystem timestamp
        // rounding in those entries and validate the stream layout on decode.
        let changed = match self.output_stamp {
            Some(expected) => stamp != expected,
            None => stamp
                .1
                .duration_since(UNIX_EPOCH)
                .is_ok_and(|t| t.as_millis() > self.saved_at as u128 + 2_000),
        };
        if changed {
            return Err("저장한 파일이 바뀌어서 원본과 비교할 수 없어요.".into());
        }
        Ok(self.output)
    }
}

pub(super) fn comparison_output(
    app: &AppHandle,
    id: &str,
    source: &Selection,
    mic: usize,
    extras: &[usize],
    texture: bool,
) -> Answer<PathBuf> {
    find(&history_dir(app)?, id)?.matching_output(source, mic, extras, texture)
}

fn summaries(entries: &[Entry]) -> Value {
    Value::Array(entries.iter().map(Entry::summary).collect())
}

enum Change<'a> {
    Add(Entry),
    Rename(&'a str, Option<&'a str>),
    Remove(&'a str),
    Clear,
}

fn update(dir: &Path, change: Change<'_>) -> Answer<Vec<Entry>> {
    fs::create_dir_all(dir).map_err(|_| WRITE_ERROR)?;
    // A separate lock is stable across atomic replacements, including a second app instance.
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("history.lock"))
        .map_err(|_| WRITE_ERROR)?;
    lock.lock().map_err(|_| WRITE_ERROR)?;
    let entries = match change {
        Change::Clear => Vec::new(), // also allows reset after a corrupt file
        Change::Rename(id, title) => {
            let mut entries = read(dir)?;
            let item = entries.iter_mut().find(|e| e.id == id).ok_or(MISSING)?;
            item.project_title = clean_title(title)?.map(str::to_owned);
            entries
        }
        Change::Remove(id) => {
            let mut entries = read(dir)?;
            entries.retain(|e| e.id != id);
            entries
        }
        Change::Add(entry) => {
            entry.validate()?;
            let mut entries = read(dir)?;
            entries.insert(0, entry);
            entries.truncate(MAX_ENTRIES);
            entries
        }
    };
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| WRITE_ERROR)?;
    serde_json::to_writer(file.as_file_mut(), &entries).map_err(|_| WRITE_ERROR)?;
    file.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
    file.persist(dir.join("history.json"))
        .map_err(|_| WRITE_ERROR)?;
    Ok(entries)
}

pub(super) fn record(
    app: &AppHandle,
    source: Selection,
    output: &Path,
    mic: usize,
    extras: Vec<usize>,
    texture: bool,
    format: String,
    project_title: Option<String>,
) -> Answer<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| WRITE_ERROR)?;
    let entry = Entry {
        id: format!("{:x}-{:x}", now.as_nanos(), std::process::id()),
        project_title,
        saved_at: now.as_millis() as u64,
        source,
        output: output.to_owned(),
        output_stamp: Some(output_stamp(output)?),
        mic,
        extras: Some(extras),
        game: None,
        texture,
        format,
    };
    update(&history_dir(app)?, Change::Add(entry)).map(|_| ())
}

async fn with_history<T: Send + 'static>(
    app: AppHandle,
    operation: impl FnOnce(&Path) -> Answer<T> + Send + 'static,
) -> Answer<T> {
    tauri::async_runtime::spawn_blocking(move || operation(&history_dir(&app)?))
        .await
        .map_err(|_| "기록을 불러오거나 저장하지 못했어요.")?
}

#[tauri::command]
pub(super) async fn history_list(app: AppHandle) -> Answer<Value> {
    with_history(app, |dir| Ok(summaries(&read(dir)?))).await
}

#[tauri::command]
pub(super) async fn history_restore(app: AppHandle, id: String) -> Answer<Option<Value>> {
    let lease = acquire(&app)?;
    with_history(app, move |dir| find(dir, &id)?.restore(&lease.0)).await
}

#[tauri::command]
pub(super) async fn history_rename(
    app: AppHandle,
    id: String,
    project_title: Option<String>,
) -> Answer<Value> {
    with_history(app, move |dir| {
        let entries = update(dir, Change::Rename(&id, project_title.as_deref()))?;
        Ok(summaries(&entries))
    })
    .await
}

#[tauri::command]
pub(super) async fn history_remove(app: AppHandle, id: String) -> Answer<Value> {
    with_history(app, move |dir| {
        Ok(summaries(&update(dir, Change::Remove(&id))?))
    })
    .await
}

#[tauri::command]
pub(super) async fn history_clear(app: AppHandle) -> Answer<Value> {
    with_history(app, |dir| Ok(summaries(&update(dir, Change::Clear)?))).await
}

#[tauri::command]
pub(super) async fn history_reveal(app: AppHandle, id: String) -> Answer<()> {
    with_history(app, move |dir| find(dir, &id)?.reveal()).await
}

#[cfg(target_os = "macos")]
fn reveal_file(path: &Path) -> Answer<()> {
    let ok = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(REVEAL_ERROR.into())
    }
}

#[cfg(windows)]
fn reveal_file(path: &Path) -> Answer<()> {
    // Select the fully qualified item directly in Explorer, without opening
    // the media file or putting its name into a command interpreter.
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ILCreateFromPathW(path: *const u16) -> *mut c_void;
        fn ILFree(pidl: *mut c_void);
        fn SHOpenFolderAndSelectItems(
            pidl: *const c_void,
            count: u32,
            children: *const *const c_void,
            flags: u32,
        ) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: wide is NUL-terminated and live through the call. With count=0 the
    // first PIDL is the file to select. Release the PIDL and the COM reference here.
    let ok = unsafe {
        if CoInitializeEx(ptr::null_mut(), 2) < 0 {
            return Err(REVEAL_ERROR.into());
        }
        let pidl = ILCreateFromPathW(wide.as_ptr());
        let selected = !pidl.is_null() && SHOpenFolderAndSelectItems(pidl, 0, ptr::null(), 0) >= 0;
        if !pidl.is_null() {
            ILFree(pidl);
        }
        CoUninitialize();
        selected
    };
    if ok {
        Ok(())
    } else {
        Err(REVEAL_ERROR.into())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn reveal_file(_: &Path) -> Answer<()> {
    Err("이 컴퓨터에선 저장 폴더를 열 수 없어요.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(dir: &Path, i: u64) -> Entry {
        Entry {
            id: i.to_string(),
            project_title: None,
            saved_at: i,
            source: Selection {
                path: dir.join("원본 녹화.mkv"),
                size: 12,
                modified: UNIX_EPOCH,
                tracks: 3,
            },
            output: dir.join(format!("영상 {i}.mkv")),
            output_stamp: None,
            mic: 1,
            extras: Some(vec![0, 2]),
            game: None,
            texture: true,
            format: "mkv".into(),
        }
    }

    #[test]
    fn all_export_formats_restore_with_matching_extensions_only() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for (i, ext) in ["mkv", "mp4", "mov", "m4a", "mp3", "wav", "flac"]
            .into_iter()
            .enumerate()
        {
            let mut item = entry(dir, i as u64);
            item.format = ext.into();
            item.output.set_extension(ext.to_ascii_uppercase());
            fs::write(&item.output, b"synthetic export").unwrap();
            item.output_stamp = Some(output_stamp(&item.output).unwrap());
            let (id, source, output) = (item.id.clone(), item.source.clone(), item.output.clone());
            update(dir, Change::Add(item)).unwrap();
            let restored = find(dir, &id).unwrap();
            assert_eq!(restored.summary()["format"], ext);
            assert_eq!(
                restored.matching_output(&source, 1, &[0, 2], true).unwrap(),
                output
            );
            let mut invalid = find(dir, &id).unwrap();
            invalid.output.set_extension("invalid");
            assert!(invalid.validate().is_err());
            invalid.format = "invalid".into();
            assert!(invalid.validate().is_err());
        }
    }

    #[test]
    fn titles_round_trip_and_rename_only_the_selected_entry() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let first = entry(dir, 1);
        fs::write(&first.source.path, b"original").unwrap();
        fs::write(&first.output, b"export").unwrap();
        update(dir, Change::Add(first)).unwrap();
        // Records from older releases have no project title field.
        let raw = fs::read_to_string(dir.join("history.json")).unwrap();
        assert!(!raw.contains("project_title"));
        assert!(find(dir, "1").unwrap().summary()["projectTitle"].is_null());
        let mut second = entry(dir, 2);
        second.project_title = Some("두 번째".to_string());
        update(dir, Change::Add(second)).unwrap();
        let updated = update(dir, Change::Rename("1", Some("  합방 / 1부 🎧  "))).unwrap();
        assert_eq!(summaries(&updated), summaries(&read(dir).unwrap()));
        assert_eq!(updated[0].summary()["projectTitle"], "두 번째");
        let renamed = updated[1].summary();
        assert_eq!(renamed["projectTitle"], "합방 / 1부 🎧");
        assert_eq!(renamed["savedAt"], 1);
        assert_eq!(renamed["name"], "원본 녹화.mkv");
        assert_eq!(renamed["output"], "영상 1.mkv");
        assert_eq!(fs::read(dir.join("원본 녹화.mkv")).unwrap(), b"original");
        assert_eq!(fs::read(dir.join("영상 1.mkv")).unwrap(), b"export");
        update(dir, Change::Rename("1", Some("   "))).unwrap();
        update(dir, Change::Rename("2", None)).unwrap();
        assert!(read(dir).unwrap().iter().all(|e| e.project_title.is_none()));
    }

    #[test]
    fn invalid_titles_and_missing_records_leave_history_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let title = "🎙한".repeat(40);
        update(dir, Change::Add(entry(dir, 1))).unwrap();
        update(dir, Change::Rename("1", Some(&title))).unwrap();
        let file = dir.join("history.json");
        let before = fs::read(&file).unwrap();
        for invalid in [
            "a\0",
            "b\n",
            "\u{202e}txt",
            "c\u{2066}",
            "\u{061c}",
            &"한".repeat(81),
        ] {
            assert!(update(dir, Change::Rename("1", Some(invalid))).is_err());
        }
        assert_eq!(
            update(dir, Change::Rename("missing", None)).err().unwrap(),
            MISSING
        );
        assert_eq!(fs::read(file).unwrap(), before);
        assert_eq!(find(dir, "1").unwrap().summary()["projectTitle"], title);
    }

    #[test]
    fn rename_and_export_are_serialized_and_removal_cannot_be_undone() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        update(dir, Change::Add(entry(dir, 1))).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| update(dir, Change::Rename("1", Some("방송"))).unwrap());
            scope.spawn(|| update(dir, Change::Add(entry(dir, 2))).unwrap());
        });
        assert_eq!(read(dir).unwrap().len(), 2);
        assert_eq!(find(dir, "1").unwrap().summary()["projectTitle"], "방송");
        update(dir, Change::Remove("1")).unwrap();
        assert!(update(dir, Change::Rename("1", Some("늦은 변경"))).is_err());
        assert_eq!(read(dir).unwrap().len(), 1);
    }

    #[test]
    fn newest_fifty_survive_reload_without_exposing_paths() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(read(dir).unwrap().is_empty());
        for i in 0..53 {
            update(dir, Change::Add(entry(dir, i))).unwrap();
        }
        let entries = read(dir).unwrap();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries.last().unwrap().id, "3");
        assert_eq!(
            entries[0].summary(),
            json!({
                "id":"52", "projectTitle":null, "savedAt":52, "name":"원본 녹화.mkv", "output":"영상 52.mkv",
                "mic":1, "extras":[0,2], "legacy":false, "texture":true, "format":"mkv"
            })
        );
        assert!(!summaries(&entries).to_string().contains("source"));
    }

    #[test]
    fn legacy_mix_and_mic_only_stay_comparable_after_new_saves() {
        for (format, game) in [
            ("mkv", Some(2)),
            ("m4a", Some(2)),
            ("mkv", None),
            ("m4a", None),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path();
            let mut old = entry(dir, 1);
            old.format = format.to_owned();
            old.output.set_extension(format);
            fs::write(&old.output, b"legacy single track").unwrap();
            old.output_stamp = Some(output_stamp(&old.output).unwrap());
            let mut original = serde_json::to_value(&old).unwrap();
            original.as_object_mut().unwrap().remove("extras");
            original["game"] = json!(game);
            fs::write(dir.join("history.json"), json!([original]).to_string()).unwrap();
            let mut new = entry(dir, 2);
            new.extras = Some(vec![]);
            update(dir, Change::Add(new)).unwrap();
            let current = find(dir, "2").unwrap().summary();
            assert_eq!(current["legacy"], false);
            assert_eq!(current["extras"], json!([]));
            let restored = find(dir, "1").unwrap();
            let summary = restored.summary();
            assert_eq!(summary["legacy"], true);
            assert_eq!(summary["extras"], json!(game.as_slice()));
            assert!(summary.get("game").is_none());
            assert_eq!(
                restored
                    .matching_output(&old.source, 1, game.as_slice(), true)
                    .unwrap(),
                old.output
            );
        }
    }

    #[test]
    fn invalid_extra_tracks_never_reach_history_or_comparison() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(valid_tracks(1, &[], 3));
        assert!(valid_tracks(1, &[0, 2], 3));
        assert!(!valid_tracks(3, &[], 3));
        for extras in [vec![1], vec![3], vec![2, 2], vec![2, 0], vec![0, 1, 2]] {
            assert!(!valid_tracks(1, &extras, 3));
            let mut invalid = entry(dir, 1);
            invalid.extras = Some(extras);
            assert!(update(dir, Change::Add(invalid)).is_err());
        }
        let mut ambiguous = entry(dir, 1);
        ambiguous.game = Some(2);
        assert!(ambiguous.validate().is_err());
        assert!(read(dir).unwrap().is_empty());
    }

    #[test]
    fn changes_only_affect_history_not_media() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let first = entry(dir, 1);
        fs::write(&first.source.path, b"original").unwrap();
        fs::write(&first.output, b"export").unwrap();
        update(dir, Change::Add(first)).unwrap();
        update(dir, Change::Add(entry(dir, 2))).unwrap();
        update(dir, Change::Remove("1")).unwrap();
        assert!(find(dir, "1").is_err());
        assert_eq!(find(dir, "2").unwrap().saved_at, 2);
        update(dir, Change::Clear).unwrap();
        assert!(read(dir).unwrap().is_empty());
        assert_eq!(fs::read(dir.join("원본 녹화.mkv")).unwrap(), b"original");
        assert_eq!(fs::read(dir.join("영상 1.mkv")).unwrap(), b"export");
    }

    #[test]
    fn stale_restore_preserves_the_active_file() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let session = Session::default();
        let mut saved = entry(dir, 3);
        let p = saved.source.path.clone();
        fs::write(&p, b"original").unwrap();
        let meta = p.metadata().unwrap();
        saved.source.size = meta.len();
        saved.source.modified = meta.modified().unwrap();
        let mut active = saved.source.clone();
        active.path = dir.join("다른 파일.mkv");
        *session.selected.lock().unwrap() = Some(active.clone());
        update(dir, Change::Add(saved)).unwrap();
        find(dir, "3").unwrap().source.check_unchanged().unwrap();
        fs::write(&p, b"file changed").unwrap();
        assert!(find(dir, "3")
            .unwrap()
            .restore(&session)
            .unwrap_err()
            .contains("변경"));
        fs::remove_file(p).unwrap();
        assert!(find(dir, "3").unwrap().restore(&session).is_err());
        assert!(session.selected.lock().unwrap().as_ref() == Some(&active));
        assert!(find(dir, "3").unwrap().reveal().is_err());
    }

    #[test]
    fn untrusted_or_corrupt_entries_can_be_cleared() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut invalid = entry(dir, 1);
        invalid.output = dir.join("not-a-video.exe");
        assert!(update(dir, Change::Add(invalid)).is_err());
        let mut invalid = entry(dir, 2);
        invalid.source.path = "relative.mkv".into();
        assert!(update(dir, Change::Add(invalid)).is_err());
        let mut invalid = entry(dir, 3);
        invalid.extras = None;
        invalid.game = Some(invalid.mic);
        assert!(update(dir, Change::Add(invalid)).is_err());
        fs::write(dir.join("history.json"), b"not valid json").unwrap();
        assert!(read(dir).is_err());
        update(dir, Change::Clear).unwrap();
        assert!(read(dir).unwrap().is_empty());
    }

    #[test]
    fn comparison_requires_the_same_source_settings_and_unchanged_export() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut saved = entry(dir, 1);
        fs::write(&saved.output, b"export").unwrap();
        saved.output_stamp = Some(output_stamp(&saved.output).unwrap());
        let source = saved.source.clone();
        let out = saved.output.clone();
        update(dir, Change::Add(saved)).unwrap();
        let lookup = || find(dir, "1").unwrap();
        assert_eq!(
            lookup().matching_output(&source, 1, &[0, 2], true).unwrap(),
            out
        );
        let mut different = source.clone();
        different.size += 1;
        assert!(lookup()
            .matching_output(&different, 1, &[0, 2], true)
            .is_err());
        assert!(lookup().matching_output(&source, 0, &[0, 2], true).is_err());
        assert!(lookup().matching_output(&source, 1, &[], true).is_err());
        assert!(lookup().matching_output(&source, 1, &[2], true).is_err());
        assert!(lookup()
            .matching_output(&source, 1, &[0, 2], false)
            .is_err());
        fs::write(&out, b"changed export").unwrap();
        assert!(lookup().matching_output(&source, 1, &[0, 2], true).is_err());
        fs::remove_file(&out).unwrap();
        assert!(lookup().matching_output(&source, 1, &[0, 2], true).is_err());
    }

    #[test]
    fn concurrent_exports_do_not_drop_previous_writes() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        std::thread::scope(|scope| {
            for i in 0..8 {
                scope.spawn(move || update(dir, Change::Add(entry(dir, i))).unwrap());
            }
        });
        let mut ids: Vec<_> = read(dir).unwrap().into_iter().map(|e| e.id).collect();
        ids.sort();
        assert_eq!(ids, ["0", "1", "2", "3", "4", "5", "6", "7"]);
    }
}
