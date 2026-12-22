use rg_media::{convert, inspect};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

fn bin(name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|p| p.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .expect("ffmpeg / ffprobe required on PATH")
}
fn ff() -> PathBuf {
    bin("ffmpeg")
}
fn fp() -> PathBuf {
    bin("ffprobe")
}

fn directory() -> tempfile::TempDir {
    fs::create_dir_all("target").unwrap();
    tempfile::Builder::new()
        .prefix("테스트  & ")
        .tempdir_in("target")
        .unwrap()
}
fn run(c: &mut Command) -> Vec<u8> {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

fn fixture(dir: &Path, name: &str, offset: &str) -> PathBuf {
    let path = dir.join(name);
    let mut cmd = Command::new(ff());
    cmd.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=darkblue:s=64x48:d=2:r=20",
        "-itsoffset",
        "0.4",
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:r=48000:d=1.2",
        "-itsoffset",
        "0.75",
        "-f",
        "lavfi",
        "-i",
        "sine=f=900:r=44100:d=1.15",
        "-f",
        "lavfi",
        "-i",
        "sine=f=1900:r=48000:d=2",
        "-map",
        "0",
        "-map",
        "1",
        "-map",
        "2",
        "-map",
        "3",
    ]);
    if name.ends_with("mp4") {
        cmd.args(["-c:v", "mpeg4", "-c:a", "aac"]);
    } else {
        cmd.args(["-c:v", "ffv1", "-c:a", "pcm_s16le"]);
    }
    run(cmd
        .args([
            "-metadata:s:a:0",
            "title=마이크",
            "-metadata:s:a:1",
            "title=게임",
            "-metadata:s:a:2",
            "title=미사용",
            "-output_ts_offset",
            offset,
        ])
        .arg(&path));
    path
}
fn digest(path: &Path) -> Vec<u8> {
    run(Command::new(ff())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-c:v", "copy", "-f", "hash", "-"]))
}
fn audio(path: &Path) -> Vec<f32> {
    run(Command::new(ff())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:a:0", "-ar", "48000", "-ac", "1", "-f", "f32le", "-",
        ]))
    .chunks_exact(4)
    .map(|s| f32::from_le_bytes(s.try_into().unwrap()))
    .collect()
}
fn aligned_source(path: &Path, track: usize) -> Vec<f32> {
    run(Command::new(ff())
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            &format!("0:a:{track}"),
            "-af",
            "aresample=48000:async=1:first_pts=0",
            "-ar",
            "48000",
            "-ac",
            "1",
            "-f",
            "f32le",
            "-",
        ]))
    .chunks_exact(4)
    .map(|s| f32::from_le_bytes(s.try_into().unwrap()))
    .collect()
}
fn tone(x: &[f32], start: usize, hz: usize) -> f32 {
    let n = 4800;
    let mut a = 0.;
    let mut b = 0.;
    for (i, &s) in x[(48 * start)..(48 * start + n)].iter().enumerate() {
        let p = std::f64::consts::TAU * (i * hz) as f64 / 48000.;
        a += p.sin() * f64::from(s);
        b += p.cos() * f64::from(s);
    }
    (2. * a.hypot(b) / n as f64) as f32
}
fn clean(dir: &Path) {
    assert!(fs::read_dir(dir).unwrap().all(|p| !p
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".replayguard-")));
}

#[test]
fn export_formats_keep_sync_and_safe_mix_and_support_saved_ab() {
    use rg_media::{compare_tracks, convert_tracks};
    let dir = directory();
    let src = fixture(dir.path(), "여러 형식.mp4", "0.6");
    let source = inspect(&fp(), &src).unwrap();
    let reference = aligned_source(&src, 0);
    let onset = |x: &[f32]| x.iter().position(|s| s.abs() > 0.012).unwrap() as f32 / 48.;
    let cancel = AtomicBool::new(false);
    for (ext, codec, video, count) in [
        ("mkv", "aac", true, 3),
        ("mp4", "aac", true, 1),
        ("mov", "aac", true, 1),
        ("m4a", "aac", false, 1),
        ("mp3", "mp3", false, 1),
        ("WAV", "pcm_s24le", false, 1),
        ("flac", "flac", false, 1),
    ] {
        let out = dir.path().join(format!("내보내기.{ext}"));
        let save = || convert_tracks(&ff(), &fp(), &src, &out, 0, &[1], false, &cancel, |_| {});
        save().unwrap_or_else(|e| panic!("{ext}: {e}"));
        let result = inspect(&fp(), &out).unwrap();
        assert_eq!(result.video, video);
        assert_eq!(result.tracks.len(), count);
        assert_eq!(result.tracks[0].codec, codec);
        assert_eq!(result.tracks[0].channels, 2);
        assert!((result.duration - source.duration).abs() < 0.08);
        if video {
            assert_eq!(digest(&src), digest(&out), "{ext} changed video");
        }
        let x = audio(&out);
        let drift = onset(&x) - onset(&reference);
        let excluded = tone(&x, 950, 1900);
        println!(
            "{ext} {codec} {:.3}s, {count} audio track(s), mic onset delta {drift:.2}ms, excluded amplitude {excluded:.6}",
            result.duration,
        );
        assert!(drift.abs() < 3., "{ext} onset delta {drift}ms");
        assert!(tone(&x, 500, 440) > 0.02);
        assert!(tone(&x, 520, 900) < 0.001);
        assert!(tone(&x, 950, 900) > 0.02);
        assert!(excluded < 0.002);
        let ab = compare_tracks(&ff(), &fp(), &src, Some(&out), 0.2, 0, &[1], false).unwrap();
        assert!(ab.len() >= 48000 * 4);
        let original = fs::read(&out).unwrap();
        assert!(save().is_err());
        assert_eq!(fs::read(&out).unwrap(), original);
    }
    clean(dir.path());
}

#[test]
fn unsupported_stream_copy_and_non_video_sources_fail_before_writing() {
    let dir = directory();
    let src = fixture(dir.path(), "무손실.mkv", "0");
    let audio = dir.path().join("소리.wav");
    let cancel = AtomicBool::new(false);
    let save = |source: &Path, dest: &Path| {
        rg_media::convert_tracks(&ff(), &fp(), source, dest, 0, &[], true, &cancel, |_| {})
    };
    save(&src, &audio).unwrap();
    assert_eq!(inspect(&fp(), &audio).unwrap().tracks[0].channels, 1);
    for ext in ["mp4", "mov", "mkv", "xyz"] {
        let out = dir.path().join(format!("지원하지 않는 형식.{ext}"));
        assert!(save(&audio, &out).is_err());
        if ext != "mkv" {
            assert!(save(&src, &out).is_err());
        }
        assert!(!out.exists());
    }
    clean(dir.path());
}

#[test]
fn tracks_sync_unicode_stream_copy_and_game_selection() {
    let dir = directory();
    for (filename, offset) in [("-영상 파일 & 녹화.mkv", "1.1"), ("영상.mp4", "0.6")] {
        let src = fixture(dir.path(), filename, offset);
        let info = inspect(&fp(), &src).unwrap();
        assert!((info.duration - 2.).abs() < 0.03);
        assert!(info.video);
        assert_eq!(info.tracks.len(), 3);
        assert_eq!(info.tracks[1].index, 1);
        if filename.ends_with("mkv") {
            assert_eq!(info.tracks[1].title, "게임");
        }
        // The unused MP4 stream has an AAC priming packet before video.
        // Compare to the decoded input timeline, not the requested mux offset.
        let mic_in = aligned_source(&src, 0);
        let game_in = aligned_source(&src, 1);
        let onset_ref = mic_in.iter().position(|s| s.abs() > 0.012).unwrap() as f32 / 48.;
        let end_ref = game_in.iter().rposition(|s| s.abs() > 0.012).unwrap() as f32 / 48.;
        for (suffix, game) in [
            ("목소리.m4a", None),
            ("게임포함.mkv", Some(1)),
            ("게임목소리.m4a", Some(1)),
            ("목소리.mkv", None),
        ] {
            let out = dir.path().join(format!("{filename} {suffix}"));
            let progress = Cell::new(0.);
            convert(
                &ff(),
                &fp(),
                &src,
                &out,
                0,
                game,
                false,
                &AtomicBool::new(false),
                |f| {
                    assert!(f >= progress.get() && f <= 1.);
                    progress.set(f);
                },
            )
            .unwrap();
            assert_eq!(progress.get(), 1.);
            let result = inspect(&fp(), &out).unwrap();
            assert_eq!(result.video, suffix.ends_with("mkv"));
            assert_eq!(result.tracks.len(), 1);
            assert_eq!(result.tracks[0].codec, "aac");
            assert_eq!(
                result.tracks[0].channels,
                if game.is_some() { 2 } else { 1 }
            );
            assert!((result.duration - info.duration).abs() < 0.08);
            if result.video {
                assert_eq!(digest(&src), digest(&out));
            }
            let x = audio(&out);
            let mic = tone(&x, 500, 440);
            let other = tone(&x, 950, 900);
            let hidden = tone(&x, 950, 1900);
            let onset = x.iter().position(|s| s.abs() > 0.012).unwrap() as f32 / 48.;
            println!(
                "{filename} {suffix} {:.3}s, onset {:.2}ms, mic {:.4}, game {:.4}, excluded {:.6}",
                result.duration, onset, mic, other, hidden
            );
            assert!(mic > 0.02);
            assert!((onset - onset_ref).abs() < 3.);
            assert!(tone(&x, 200, 440) < 0.001);
            assert!(tone(&x, 520, 900) < 0.001);
            assert!(hidden < 0.002);
            assert_eq!(other > 0.02, game.is_some());
            assert!(tone(&x, 1800, 440) < 0.001);
            if game.is_some() {
                let end = x.iter().rposition(|s| s.abs() > 0.012).unwrap() as f32 / 48.;
                assert!((end - end_ref).abs() < 3., "{end} vs {end_ref}");
            }
        }
        clean(dir.path());
    }
}

#[test]
fn reject_overwrite_tracks_and_racing_destination() {
    let dir = directory();
    let src = fixture(dir.path(), "소리만.mkv", "0");
    let out = dir.path().join("기존 파일.m4a");
    let cancel = AtomicBool::new(false);
    let call = |mic, game| convert(&ff(), &fp(), &src, &out, mic, game, false, &cancel, |_| {});
    assert!(call(0, Some(0)).is_err());
    assert!(call(3, None).is_err());
    assert!(call(1, Some(100)).is_err());
    assert!(!out.exists());
    assert!(
        convert(&ff(), &fp(), &src, &out, 0, None, false, &cancel, |p| {
            if p == 0. {
                fs::write(&out, b"before output").unwrap();
            }
        })
        .is_err()
    );
    assert!(call(0, None).is_err());
    assert_eq!(fs::read(&out).unwrap(), b"before output");
    clean(dir.path());
}

#[test]
fn cancel_while_processing_and_reject_video_from_audio() {
    let dir = directory();
    let src = dir.path().join("반복 오디오.m4a");
    run(Command::new(ff())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=f=330:d=45:r=44100",
            "-c:a",
            "aac",
        ])
        .arg(&src));
    let cancel = AtomicBool::new(false);
    let out = dir.path().join("새 녹화.m4a");
    assert!(convert(
        &ff(),
        &fp(),
        &src,
        &out.with_extension("mkv"),
        0,
        None,
        false,
        &cancel,
        |_| {}
    )
    .is_err());
    let p = Cell::new(0.);
    let error = convert(&ff(), &fp(), &src, &out, 0, None, true, &cancel, |f| {
        if f > 0. {
            p.set(f);
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .unwrap_err();
    println!("cancelled at {:.2}% ({})", p.get() * 100., error);
    assert!(error.contains("취소") && p.get() > 0. && p.get() < 1.);
    assert!(!out.exists());
    assert!(convert(
        &ff(),
        &fp(),
        &src,
        &out,
        0,
        None,
        false,
        &cancel,
        |_| panic!()
    )
    .is_err());
    clean(dir.path());
}

#[test]
fn reject_protocols_and_manifests() {
    let dir = directory();
    let list = dir.path().join("list.m3u8");
    fs::write(
        &list,
        b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:5,\nmissing.ts\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    assert!(inspect(&fp(), &list).is_err());
    assert!(inspect(&fp(), Path::new("https://invalid.invalid/no.mkv")).is_err());
}

#[test]
fn video_preview_seeks_processed_mix_and_preserves_delayed_tracks() {
    let dir = directory();
    for name in ["오프셋.mkv", "오프셋.mp4"] {
        let src = fixture(dir.path(), name, "1.1");
        let onset = |pcm: &[f32]| pcm.iter().position(|x| x.abs() > 0.012).unwrap() as f64 / 48.;
        let expected = onset(&aligned_source(&src, 0)) - 250.;
        for extras in [&[1_usize][..], &[][..]] {
            let bytes =
                rg_media::video_preview(&ff(), &fp(), &src, 0.25, 1.5, 0, extras, false).unwrap();
            assert!(bytes.len() < 6 * 1024 * 1024);
            let output = dir.path().join("미리보기.mp4");
            fs::write(&output, bytes).unwrap();
            let preview = inspect(&fp(), &output).unwrap();
            assert!(preview.video);
            assert!((preview.duration - 1.5).abs() < 0.04);
            assert_eq!(preview.tracks.len(), 1);
            assert_eq!(preview.tracks[0].codec, "aac");
            assert_eq!(
                preview.tracks[0].channels,
                if extras.is_empty() { 1 } else { 2 }
            );
            let x = aligned_source(&output, 0);
            assert!((onset(&x) - expected).abs() < 4.);
            assert!(tone(&x, 280, 440) > 0.02);
            assert!(tone(&x, 280, 900) < 0.001);
            assert_eq!(tone(&x, 850, 900) > 0.02, !extras.is_empty());
            assert!(tone(&x, 850, 1900) < 0.001);
            let frame = run(Command::new(ff())
                .args(["-v", "error", "-i"])
                .arg(&output)
                .args([
                    "-map",
                    "0:v:0",
                    "-frames:v",
                    "1",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "gray",
                    "-",
                ]));
            assert_eq!(frame.len(), 64 * 48);
        }
        clean(dir.path());
    }
}

#[test]
fn video_preview_rejects_invalid_time_stems_and_audio_only() {
    let dir = directory();
    let src = fixture(dir.path(), "검증.mkv", "0");
    let clip = |path: &Path, start, seconds, extras: &[usize]| {
        rg_media::video_preview(&ff(), &fp(), path, start, seconds, 0, extras, true)
    };
    for seconds in [-1., 0., f64::INFINITY, f64::NAN, 10.001] {
        assert!(clip(&src, 0., seconds, &[]).is_err());
    }
    for start in [-1., f64::INFINITY, f64::NAN, 120.] {
        assert!(clip(&src, start, 1., &[]).is_err());
    }
    for stems in [vec![0], vec![1, 1], vec![99], vec![2, 1]] {
        assert!(clip(&src, 0., 1., &stems).is_err());
    }
    let audio = dir.path().join("audio.m4a");
    run(Command::new(ff())
        .args(["-v", "error", "-i"])
        .arg(&src)
        .args(["-map", "0:a:0", "-c:a", "aac"])
        .arg(&audio));
    assert!(clip(&audio, 0., 1., &[]).is_err());
}
