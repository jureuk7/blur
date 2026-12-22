use rg_media::{compare_tracks, convert, convert_tracks, export_tracks, inspect};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

fn tool(name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|p| p.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .expect("ffmpeg and ffprobe required")
}
fn run(cmd: &mut Command) -> Vec<u8> {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

// A fake source mix at index 0 and an unrelated, unapproved track at index
// 3 carry distinct tones so even a leak into the new playback mix is audible.
fn fixture(dir: &Path) -> PathBuf {
    let src = dir.join("마이크와 배경음.mkv");
    let sub = dir.join("caption.srt");
    std::fs::write(&sub, "1\n00:00:00,200 --> 00:00:01,000\nNOT FOR EXPORT\n").unwrap();
    run(Command::new(tool("ffmpeg"))
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=purple:d=3:r=15:s=96x64",
            "-f",
            "lavfi",
            "-i",
            "sine=f=1800:r=48000:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=f=540:r=48000:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=f=900:r=44100:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=f=2200:r=48000:d=3",
            "-itsoffset",
            "0.50",
            "-f",
            "lavfi",
            "-i",
            "sine=f=1100:r=48000:d=2.5",
            "-i",
        ])
        .arg(&sub)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-map",
            "3:a",
            "-map",
            "4:a",
            "-map",
            "5:a",
            "-map",
            "6:s",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            "-c:a:2",
            "aac",
            "-c:s",
            "srt",
            "-metadata",
            "title=PRIVATE TITLE",
            "-metadata:s:a:2",
            "title=PRIVATE EXTRA",
            "-disposition:a:2",
            "default",
            "-disposition:a:4",
            "default",
        ])
        .arg(&src));
    src
}

fn hash(file: &Path, stream: &str) -> String {
    let out = run(Command::new(tool("ffmpeg"))
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-map", stream, "-c", "copy", "-f", "hash", "-"]));
    String::from_utf8(out).unwrap().trim().to_owned()
}
fn tone(samples: &[u8], freq: f64, ms: usize) -> f64 {
    let mut s = 0.;
    let mut c = 0.;
    for (i, p) in samples[ms * 96..][..9600].chunks_exact(2).enumerate() {
        let x = i16::from_le_bytes(p.try_into().unwrap()) as f64 / 32768.;
        let phase = std::f64::consts::TAU * (i as f64) * freq / 48000.;
        s += x * phase.sin();
        c += x * phase.cos();
    }
    s.hypot(c) / 2400.
}

#[test]
fn public_mkv_has_only_the_playback_mix_and_saved_ab_uses_it() {
    let ff = tool("ffmpeg");
    let fp = tool("ffprobe");
    let tmp = tempfile::tempdir().unwrap();
    let src = fixture(tmp.path());
    let cancel = AtomicBool::new(false);
    let extras = [2, 4];
    let public = tmp.path().join("업로드.mkv");
    let edit = tmp.path().join("편집.mkv");
    for (path, keep_separate) in [(&public, false), (&edit, true)] {
        export_tracks(
            &ff,
            &fp,
            &src,
            path,
            1,
            &extras,
            keep_separate,
            false,
            &cancel,
            |_| {},
        )
        .unwrap();
        let info = inspect(&fp, path).unwrap();
        assert_eq!(info.tracks.len(), if keep_separate { 4 } else { 1 });
        assert_eq!(info.tracks[0].title, "전체 소리");
        assert_eq!(info.tracks[0].channels, 2);
        assert_eq!(hash(&src, "0:v:0"), hash(path, "0:v:0"));
        let ab = compare_tracks(&ff, &fp, &src, Some(path), 0., 1, &extras, false).unwrap();
        let saved = &ab[ab.len() / 2..];
        // Keep the processed mic and the two selected backgrounds, with the
        // original delay on track 5. Neither unapproved tone may be present.
        assert!(tone(saved, 540., 1000) > 0.01);
        assert!(tone(saved, 900., 1000) > 0.02);
        assert!(tone(saved, 1100., 200) < 0.002);
        assert!(tone(saved, 1100., 1000) > 0.02);
        assert!(tone(saved, 1800., 1000) < 0.002);
        assert!(tone(saved, 2200., 1000) < 0.002);
    }
    assert_eq!(hash(&public, "0:a:0"), hash(&edit, "0:a:0"));
    assert_eq!(hash(&src, "0:a:2"), hash(&edit, "0:a:2"));
    assert_eq!(hash(&src, "0:a:4"), hash(&edit, "0:a:3"));
    // A malformed file with an extra audio stream must not be accepted as
    // either a single mix or a complete set of editing tracks.
    let damaged = tmp.path().join("잘못된 트랙.mkv");
    run(Command::new(&ff)
        .args(["-v", "error", "-i"])
        .arg(&edit)
        .args([
            "-map", "0:v", "-map", "0:a:0", "-map", "0:a:2", "-c", "copy",
        ])
        .arg(&damaged));
    assert!(compare_tracks(&ff, &fp, &src, Some(&damaged), 0., 1, &extras, false).is_err());
}

#[test]
fn approved_tracks_are_individually_copied_and_rebuilt_mix_is_default() {
    let ff = tool("ffmpeg");
    let fp = tool("ffprobe");
    let tmp = tempfile::tempdir().unwrap();
    let src = fixture(tmp.path());
    let output = tmp.path().join("여러 트랙.mkv");
    let cancel = AtomicBool::new(false);
    let save = |name: &Path, extras: &[usize]| {
        convert_tracks(&ff, &fp, &src, name, 1, extras, false, &cancel, |_| {})
    };
    for extras in [&[1][..], &[2, 2], &[4, 2], &[5], &[usize::MAX]] {
        assert!(save(&output, extras).is_err());
        assert!(!output.exists());
        assert!(compare_tracks(&ff, &fp, &src, None, 0., 1, extras, false).is_err());
    }
    let extras = [2, 4];
    save(&output, &extras).unwrap();
    let info = inspect(&fp, &output).unwrap();
    assert_eq!(info.tracks.len(), 4);
    let tracks: Vec<_> = info
        .tracks
        .iter()
        .map(|t| (t.title.as_str(), t.codec.as_str(), t.channels))
        .collect();
    assert_eq!(
        tracks,
        [
            ("전체 소리", "aac", 2),
            ("편집한 마이크 · 트랙 2", "aac", 1),
            ("원본 트랙 3", "aac", 1),
            ("원본 트랙 5", "pcm_s16le", 1),
        ]
    );
    let raw = run(Command::new(&fp)
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(&output));
    assert!(!String::from_utf8_lossy(&raw).contains("PRIVATE"));
    let meta: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    let streams = meta["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 5);
    assert_eq!(streams[0]["codec_type"], "video");
    for (i, a) in streams[1..].iter().enumerate() {
        assert_eq!(a["disposition"]["default"], usize::from(i == 0));
    }
    for (a, b) in [("0:v:0", "0:v:0"), ("0:a:2", "0:a:2"), ("0:a:4", "0:a:3")] {
        let h = hash(&src, a);
        assert_eq!(h, hash(&output, b));
        println!("Identical encoded packets {a} -> {b} {h}");
    }
    let solo = tmp.path().join("편집 마이크.mkv");
    save(&solo, &[]).unwrap();
    assert_eq!(inspect(&fp, &solo).unwrap().tracks.len(), 1);
    assert_eq!(hash(&output, "0:a:1"), hash(&solo, "0:a:0"));
    let m4a = tmp.path().join("전체.m4a");
    save(&m4a, &extras).unwrap();
    assert_eq!(inspect(&fp, &m4a).unwrap().tracks.len(), 1);
    for saved in [None, Some(output.as_path()), Some(m4a.as_path())] {
        let ab = compare_tracks(&ff, &fp, &src, saved, 0., 1, &extras, false).unwrap();
        for side in ab.chunks_exact(ab.len() / 2) {
            assert!(tone(side, 540., 1000) > 0.01);
            assert!(tone(side, 900., 1000) > 0.02);
            assert!(tone(side, 1100., 200) < 0.002);
            assert!(tone(side, 1100., 1000) > 0.02);
            assert!(tone(side, 1800., 1000) < 0.002);
            assert!(tone(side, 2200., 1000) < 0.002);
        }
    }
    assert!(compare_tracks(&ff, &fp, &src, Some(&output), 0., 1, &[0, 4], false).is_err());
    let old = tmp.path().join("이전 버전.mkv");
    convert(&ff, &fp, &src, &old, 1, Some(2), false, &cancel, |_| {}).unwrap();
    assert!(compare_tracks(&ff, &fp, &src, Some(&old), 0., 1, &[2], false).is_ok());
    let interrupted = tmp.path().join("취소.mkv");
    assert!(convert_tracks(
        &ff,
        &fp,
        &src,
        &interrupted,
        1,
        &extras,
        false,
        &cancel,
        |progress| {
            if progress >= 0.995 {
                cancel.store(true, Ordering::Relaxed);
            }
        }
    )
    .unwrap_err()
    .contains("취소"));
    assert!(!interrupted.exists());
    assert!(std::fs::read_dir(tmp.path()).unwrap().all(|p| !p
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".replayguard-")));
}
