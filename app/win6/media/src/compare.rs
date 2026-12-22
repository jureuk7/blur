//! Windowed A/B monitor. Seek on input, bound every decoded pipe and avoid
//! writing intermediate audio to disk. Return two or three mono s16le planes.
use super::{
    ff, fingerprint, inspect, layout_matches, local_input, local_path, mix_graph, probe, pump,
    validate_tracks, Job, ALIGN, SR,
};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    thread,
};

pub(super) mod video;

// The default float downmix sums L and R at -3 dB each, boosting centered
// sources by 3 dB and creating monitor-only clipping after the export limiter.
const MONITOR_MONO: &str = "pan=mono|c0=0.5*c0+0.5*c1";
const BAD_TIME: &str = "파일 길이 안에서 시작 시간을 골라 주세요.";
const BAD_AUDIO: &str = "이 구간의 소리를 불러올 수 없어요.";
const BAD_EXPORT: &str = "저장한 파일이 없거나 내용이 바뀌어서 비교할 수 없어요.";

struct Window {
    seek: u64,
    skip: usize,
    frames: usize,
    span: usize,
}

impl Window {
    fn new(start: f64, duration: f64) -> Result<Self, String> {
        Self::with_seconds(start, duration, 10.)
    }

    fn with_seconds(start: f64, duration: f64, seconds: f64) -> Result<Self, String> {
        if !(0.0..duration).contains(&start) || !duration.is_finite() || duration >= 1e8 {
            return Err(BAD_TIME.into());
        }
        // Keep DSP hops aligned to the original 48 kHz stream by seeking to
        // a whole second with 1–2 s of context and 125 ms of lookahead.
        let first = (start * SR as f64).round() as u64;
        let total = (duration * SR as f64).round() as u64;
        if first >= total {
            return Err(BAD_TIME.into());
        }
        let seek = (first / SR as u64).saturating_sub(1);
        let skip = (first - seek * SR as u64) as usize;
        let frames = (total - first).min((seconds * SR as f64).round() as u64) as usize;
        let span = (total - seek * SR as u64).min((skip + frames + SR / 8) as u64) as usize;
        Ok(Self {
            seek,
            skip,
            frames,
            span,
        })
    }

    fn input(&self, cmd: &mut Command, path: &Path) {
        if self.seek > 0 {
            cmd.arg("-ss").arg(self.seek.to_string());
        }
        // Leave enough margin for the final compressed packet and resampler.
        cmd.arg("-t").arg((self.span.div_ceil(SR) + 1).to_string());
        local_input(cmd, path);
    }

    fn decode(
        &self,
        ffmpeg: &Path,
        path: &Path,
        track: usize,
        stereo_output: bool,
    ) -> Result<Vec<u8>, String> {
        let mut cmd = ff(ffmpeg)?;
        self.input(&mut cmd, path);
        let mut filter = format!("{ALIGN},atrim=end_sample={}", self.span);
        if stereo_output {
            filter.push(',');
            filter.push_str(MONITOR_MONO);
        }
        cmd.args([
            "-map",
            &format!("0:a:{track}"),
            "-af",
            &filter,
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "f32le",
            "pipe:1",
        ]);
        read_pipe(&mut cmd, None, self.span)
    }

    fn mix(
        &self,
        ffmpeg: &Path,
        source: &Path,
        extras: &[usize],
        pcm: &[u8],
    ) -> Result<Vec<u8>, String> {
        let mut cmd = ff(ffmpeg)?;
        if !extras.is_empty() {
            self.input(&mut cmd, source);
        }
        let mut graph = mix_graph(
            usize::from(!extras.is_empty()),
            extras,
            self.span as u64,
            false,
        );
        let output = if !extras.is_empty() {
            graph.push_str(&format!(";[out]{MONITOR_MONO}[mono]"));
            "[mono]"
        } else {
            "[out]"
        };
        cmd.args([
            "-protocol_whitelist",
            "pipe",
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "1",
            "-i",
            "pipe:0",
            "-filter_complex",
            &graph,
            "-map",
            output,
            "-t",
            &format!("{:.9}", self.span as f64 / SR as f64),
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "f32le",
            "pipe:1",
        ]);
        read_pipe(&mut cmd, Some(pcm), self.span)
    }

    fn pack(&self, a: &[u8], b: &[u8]) -> Result<Vec<u8>, String> {
        self.pack_planes(&[a, b])
    }

    fn pack_planes(&self, planes: &[&[u8]]) -> Result<Vec<u8>, String> {
        let end =
            (self.skip + self.frames).min(planes.iter().map(|p| p.len() / 4).min().unwrap_or(0));
        if end <= self.skip {
            return Err(BAD_AUDIO.into());
        }
        let mut out = Vec::with_capacity((end - self.skip) * planes.len() * 2);
        for samples in planes {
            for raw in samples[self.skip * 4..end * 4].chunks_exact(4) {
                let v = f32::from_le_bytes(raw.try_into().unwrap());
                let pcm = if v.is_finite() {
                    (v * 32768.0).round() as i16
                } else {
                    0
                };
                out.extend_from_slice(&pcm.to_le_bytes());
            }
        }
        Ok(out)
    }
}

fn read_pipe(cmd: &mut Command, input: Option<&[u8]>, frames: usize) -> Result<Vec<u8>, String> {
    let data = read_bytes(cmd, input, frames * 4, BAD_AUDIO)?;
    if data.is_empty() || data.len() % 4 != 0 {
        return Err(BAD_AUDIO.into());
    }
    Ok(data)
}

fn read_bytes(
    cmd: &mut Command,
    input: Option<&[u8]>,
    limit: usize,
    reason: &str,
) -> Result<Vec<u8>, String> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut job = Job::start(cmd.stdout(Stdio::piped()))?;
    let stdout = job.0.stdout.take().ok_or(reason)?;
    let mut data = Vec::with_capacity(limit + 1);
    thread::scope(|scope| -> Result<(), String> {
        let writer = if let Some(bytes) = input {
            let mut stdin = job.0.stdin.take().ok_or(reason)?;
            Some(scope.spawn(move || stdin.write_all(bytes)))
        } else {
            None
        };
        let read = stdout.take(limit as u64 + 1).read_to_end(&mut data);
        if read.is_err() || data.len() > limit {
            job.abort();
            return Err(reason.into());
        }
        if let Some(writer) = writer {
            writer.join().map_err(|_| reason)?.map_err(|_| reason)?;
        }
        Ok(())
    })?;
    job.finish(&AtomicBool::new(false), reason)?;
    Ok(data)
}

fn process_mic(raw: &[u8], texture: bool) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::with_capacity(raw.len());
    pump(raw, &mut buffer, texture, &AtomicBool::new(false), |_| {})?;
    Ok(buffer)
}

#[allow(clippy::too_many_arguments)]
pub fn compare_clip(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    saved: Option<&Path>,
    start: f64,
    mic: usize,
    game: Option<usize>,
    texture: bool,
) -> Result<Vec<u8>, String> {
    compare_tracks(
        ffmpeg,
        ffprobe,
        input,
        saved,
        start,
        mic,
        game.as_slice(),
        texture,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compare_tracks(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    saved: Option<&Path>,
    start: f64,
    mic: usize,
    extras: &[usize],
    texture: bool,
) -> Result<Vec<u8>, String> {
    compare_monitor(
        ffmpeg, ffprobe, input, saved, start, mic, extras, texture, false,
    )
}

// Only live comparisons can expose a third plane. Never infer it from an
// encoded export, a limited playback mix or a second randomized DSP pass.
#[allow(clippy::too_many_arguments)]
pub fn compare_monitor(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    saved: Option<&Path>,
    start: f64,
    mic: usize,
    extras: &[usize],
    texture: bool,
    monitor: bool,
) -> Result<Vec<u8>, String> {
    let input = local_path(input)?;
    let info = inspect(ffprobe, &input)?;
    validate_tracks(info.tracks.len(), mic, extras)?;
    let window = Window::new(start, info.duration)?;
    let raw = window.decode(ffmpeg, &input, mic, false)?;
    let mut removed = Vec::new();
    let processed = if let Some(path) = saved {
        let path = local_path(path)?;
        let before = fingerprint(&path).map_err(|_| BAD_EXPORT)?;
        let result = probe(ffprobe, &path).map_err(|_| BAD_EXPORT)?;
        let format = path
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| super::ExportFormat::from_extension(&ext.to_ascii_lowercase()))
            .ok_or(BAD_EXPORT)?;
        // A single playback mix may contain any number of approved extras.
        // Infer the saved layout from the streams, not from the number mixed.
        // layout_matches still checks every stem in old and editable MKVs.
        let stems = format == super::ExportFormat::Mkv
            && !extras.is_empty()
            && result.info.tracks.len() > 1;
        if !layout_matches(&result, &info, mic, extras, format, stems) {
            return Err(BAD_EXPORT.into());
        }
        // The output is already mixed and limited. Never reprocess this side.
        let data = window.decode(ffmpeg, &path, 0, !extras.is_empty())?;
        if fingerprint(&path).map_err(|_| BAD_EXPORT)? != before {
            return Err(BAD_EXPORT.into());
        }
        data
    } else {
        let buffer = if monitor {
            let (wet, residual) = split_mic(&raw, texture)?;
            removed = residual;
            wet
        } else {
            process_mic(&raw, texture)?
        };
        window.mix(ffmpeg, &input, extras, &buffer)?
    };
    // Without an added track the reference really is the unmodified mic.
    let reference = if !extras.is_empty() {
        window.mix(ffmpeg, &input, extras, &raw)?
    } else {
        raw
    };
    if removed.is_empty() {
        window.pack(&reference, &processed)
    } else {
        window.pack_planes(&[&reference, &processed, &removed])
    }
}

fn split_mic(raw: &[u8], texture: bool) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut wet = Vec::with_capacity(raw.len());
    let mut residual = Vec::with_capacity(raw.len());
    let mut source = raw.chunks_exact(4);
    super::pump_monitored(
        raw,
        &mut wet,
        texture,
        &AtomicBool::new(false),
        |_| {},
        |retained| {
            if let Some(bytes) = source.next() {
                let original = f32::from_le_bytes(bytes.try_into().unwrap());
                residual.extend_from_slice(&(original - retained).to_le_bytes());
            }
        },
    )?;
    if residual.len() != raw.len() || wet.len() != raw.len() {
        return Err(BAD_AUDIO.into());
    }
    Ok((wet, residual))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tool(name: &str) -> PathBuf {
        std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|p| p.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
            .find(|p| p.is_file())
            .expect("FFmpeg and ffprobe required")
    }

    #[test]
    fn window_rejects_invalid_times_and_bounds_memory() {
        for start in [-1., f64::NAN, f64::INFINITY, 12., 200.] {
            assert!(Window::new(start, 12.).is_err());
        }
        let w = Window::new(99999.875, 123456.).unwrap();
        assert_eq!(w.seek, 99998);
        assert_eq!(w.frames, 10 * SR);
        assert!(w.span < 13 * SR && w.span > w.skip + w.frames);
        assert_eq!(Window::new(2.25, 2.5).unwrap().frames, SR / 4);
    }

    #[test]
    fn removed_is_aligned_without_synthetic_taps_even_at_the_tail() {
        use keyboard_mask::hybrid::{Processor, DELAY};
        let samples: Vec<f32> = (0..48137)
            .map(|i| {
                if i % 3407 == 0 || i == 48136 {
                    0.6
                } else {
                    (i as f32 * 0.083).sin() * 0.04
                }
            })
            .collect();
        let raw: Vec<_> = samples.iter().flat_map(|x| x.to_le_bytes()).collect();
        let (_, removed) = split_mic(&raw, true).unwrap();
        assert_eq!(removed.len(), raw.len());
        assert_eq!(removed, split_mic(&raw, false).unwrap().1);
        let mut engine = Processor::with_active_profile(false).unwrap();
        let mut peak_error = 0.0f32;
        for (i, x) in samples
            .iter()
            .copied()
            .chain(std::iter::repeat_n(0., DELAY))
            .enumerate()
        {
            let (_, retained) = engine.process_split(x);
            if i >= DELAY {
                let j = i - DELAY;
                let diff = f32::from_le_bytes(removed[j * 4..j * 4 + 4].try_into().unwrap());
                assert!(diff.is_finite());
                peak_error = peak_error.max((retained + diff - samples[j]).abs());
            }
        }
        eprintln!("reconstruction peak error {peak_error:e}");
        assert!(peak_error < 1e-6);
    }

    #[test]
    fn packing_preserves_timing_saturation_and_channel_order() {
        let f = |x: f32| x.to_le_bytes();
        let w = Window::new(1. / SR as f64, 1.).unwrap();
        let a = [f(0.1), f(0.5), f(-1.5), f(f32::NAN), f(0.5)].concat();
        let b = [f(0.2), f(-0.25), f(2.0), f(0.0)].concat();
        let values = w
            .pack(&a, &b)
            .unwrap()
            .chunks_exact(2)
            .map(|v| i16::from_le_bytes(v.try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(values, [16384, i16::MIN, 0, -8192, i16::MAX, 0]);
        assert!(w.pack(&[], &b).is_err());
    }

    #[test]
    fn real_clip_seeks_mixes_and_uses_saved_audio_instead_of_preview() {
        let ff = tool("ffmpeg");
        let fp = tool("ffprobe");
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("비교 테스트.mkv");
        let output = dir.path().join("비교 저장.m4a");
        let status = Command::new(&ff)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=mono:d=14",
                "-f",
                "lavfi",
                "-i",
                "sine=f=700:r=48000:d=14",
                "-map",
                "0:a",
                "-map",
                "1:a",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&source)
            .status()
            .unwrap();
        assert!(status.success());
        let plain = compare_clip(&ff, &fp, &source, None, 3.25, 0, None, false).unwrap();
        assert_eq!(plain.len(), 10 * SR * 4);
        assert!(plain.iter().all(|s| *s == 0));
        let mixed = compare_clip(&ff, &fp, &source, None, 3.25, 0, Some(1), false).unwrap();
        let (a, b) = mixed.split_at(mixed.len() / 2);
        assert_eq!(a.len(), 10 * SR * 2);
        assert_eq!(a, b);
        assert!(a.iter().any(|s| *s != 0));
        let planes = compare_monitor(&ff, &fp, &source, None, 3.25, 0, &[1], false, true).unwrap();
        assert_eq!(planes.len(), 10 * SR * 6);
        assert_eq!(&planes[..mixed.len()], mixed.as_slice());
        assert!(planes[mixed.len()..].iter().all(|&v| v == 0));
        // Synthetic alternate export verifies that B actually reads the requested file.
        let status = Command::new(&ff)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=f=220:r=48000:d=14",
                "-c:a",
                "aac",
            ])
            .arg(&output)
            .status()
            .unwrap();
        assert!(status.success());
        let saved = compare_clip(&ff, &fp, &source, Some(&output), 13.5, 0, None, false).unwrap();
        assert_eq!(
            compare_monitor(&ff, &fp, &source, Some(&output), 13.5, 0, &[], false, true).unwrap(),
            saved
        );
        // Matroska rounds packet timestamps to milliseconds. Return just the
        // common decoded span rather than inventing any missing final samples.
        assert!(saved.len().abs_diff(SR * 2) <= SR * 4 / 1000);
        let (a, b) = saved.split_at(saved.len() / 2);
        assert!(a.iter().all(|s| *s == 0));
        assert!(b.iter().any(|s| *s != 0));
        assert!(compare_clip(&ff, &fp, &source, Some(&output), 1., 0, Some(1), false).is_err());
        assert!(compare_clip(&ff, &fp, &source, None, 1., 1, Some(1), false).is_err());
    }
}
