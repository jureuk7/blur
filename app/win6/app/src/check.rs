//! Exercise the actual processing path on generated tones. No user media.
use super::*;
use std::io::Write;
use std::process::{Command, Stdio};
fn test() -> Answer<String> {
    let (ff, fp) = binaries()?;
    let sandbox = tempfile::Builder::new()
        .prefix("rg-selftest-")
        .tempdir()
        .map_err(|_| "Cannot create test folder")?;
    let input = sandbox.path().join("테스트 원본.mkv");
    let mut cmd = Command::new(&ff);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let status = cmd
        .args([
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=12:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=325:sample_rate=48000:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=150:sample_rate=44100:duration=3",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&input)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "FFmpeg did not start")?;
    if !status.success() {
        return Err("Could not generate the local test video".into());
    }
    let original = rg_media::inspect(&fp, &input)?;
    if original.tracks.len() != 2 || !original.video {
        return Err("Test source probe failed".into());
    }
    let flag = AtomicBool::new(false);
    let start = std::time::Instant::now();
    for (name, extras, video, count) in [
        ("음성.m4a", &[][..], false, 1),
        ("마이크.mkv", &[], true, 1),
        ("새 영상.mkv", &[1], true, 3),
    ] {
        let output = sandbox.path().join(name);
        rg_media::convert_tracks(&ff, &fp, &input, &output, 0, extras, true, &flag, |_| {})?;
        let out = rg_media::inspect(&fp, &output)?;
        if out.video != video || out.tracks.len() != count || (out.duration - 3.).abs() > 0.15 {
            return Err("Incorrect test duration or track count".into());
        }
        if !extras.is_empty() {
            if out.tracks[2].codec != original.tracks[1].codec
                || out.tracks[1].channels != 1
                || out.tracks[0].channels != 2
            {
                return Err("Wrong audio stream order".into());
            }
            rg_media::compare_tracks(&ff, &fp, &input, Some(&output), 0., 0, extras, true)?;
        }
        if rg_media::convert_tracks(&ff, &fp, &input, &output, 0, &[], true, &flag, |_| {}).is_ok()
        {
            return Err("Overwrite protection failed".into());
        }
    }
    Ok(format!("PASS\r\nSynthetic two-track MKV -> M4A, mic-only MKV, and MKV with default mix, edited mic and copied audio.\r\nVideo present only in MKV. Overwrite refused. {:.2}s elapsed.\r\nOBS and GUI require a separate manual check.",start.elapsed().as_secs_f64()))
}
pub(super) fn run() -> i32 {
    let result = test();
    let code = if result.is_ok() { 0 } else { 1 };
    let report = result.unwrap_or_else(|e| format!("FAIL\r\n{e}"));
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let Ok(dir) = root_dir() else { return 2 };
    let Ok(mut f) = std::fs::File::create_new(dir.join(format!("SelfTest-{stamp}.txt"))) else {
        return 2;
    };
    if writeln!(
        f,
        "\u{feff}Keyveil {} preview\r\n{report}\r",
        env!("CARGO_PKG_VERSION")
    )
    .is_err()
    {
        return 2;
    }
    code
}
