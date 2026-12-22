//! Waveforms and on-demand listening previews use the same ten-second
//! window of one source track, starting at the requested timeline position.
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

const HZ: usize = 48_000;
const BINS: usize = 220;
const SECONDS: usize = 10;
const MAX_BYTES: usize = HZ * SECONDS * 2;
const FORMATS: &str = "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,wav,flac,mp3,ogg,aac";
const FAILED: &str = "선택한 트랙의 파형을 불러올 수 없어요.";
const AUDIO_FAILED: &str = "선택한 트랙의 소리를 불러올 수 없어요.";

pub(super) fn read(ffmpeg: &Path, path: &Path, mic: usize) -> Result<(Vec<f32>, f64), String> {
    read_at(ffmpeg, path, mic, 0.)
}

pub(super) fn read_at(
    ffmpeg: &Path,
    path: &Path,
    mic: usize,
    start: f64,
) -> Result<(Vec<f32>, f64), String> {
    let pcm = preview_at(ffmpeg, path, mic, start).map_err(|_| FAILED)?;
    envelope(&pcm)
}

/// Raw mono signed 16-bit little-endian samples, with no padding on short tracks.
pub(super) fn preview(ffmpeg: &Path, path: &Path, mic: usize) -> Result<Vec<u8>, String> {
    preview_at(ffmpeg, path, mic, 0.)
}

pub(super) fn preview_at(
    ffmpeg: &Path,
    path: &Path,
    mic: usize,
    start: f64,
) -> Result<Vec<u8>, String> {
    if !(0.0..1e8).contains(&start) {
        return Err(AUDIO_FAILED.into());
    }
    // Seek on input, leaving 1–2 seconds to prime the decoder and resampler.
    // Count samples after resampling so adjacent windows meet at the exact cut.
    let first = (start * HZ as f64).round() as u64;
    let seek = (first / HZ as u64).saturating_sub(1);
    let skip = (first - seek * HZ as u64) as usize;
    let end = skip + SECONDS * HZ;
    let duration = (end.div_ceil(HZ) + 1).to_string();
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut filter = String::new();
    if seek > 0 {
        // Discard the potentially clipped packet at the start of preroll.
        cmd.args(["-ss", &seek.to_string()]);
        filter.push_str("aselect='gt(n,0)+gt(t,0)',");
    }
    // OBS Matroska timestamps round to milliseconds. Restore a 1024-sample
    // AAC boundary only if within half a millisecond of it, preserving
    // larger offsets and real track gaps.
    let pts = format!("(PTS+{seek}*SR)");
    let correction = format!("(round({pts}/1024)*1024-{pts})");
    filter.push_str(&format!(
        "asettb=1/sr,\
         asetpts='if(eq(NB_SAMPLES,1024)*lte(abs({correction}),SR/2000),PTS+{correction},PTS)',\
         aresample={HZ}:async=1:first_pts=0,atrim=start_sample={skip}:end_sample={end},asetpts=PTS-STARTPTS"
    ));
    // The input path comes exclusively from the already inspected local file.
    let mut child = cmd
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            FORMATS,
            "-t",
            &duration,
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            &format!("0:a:{mic}"),
            "-vn",
            "-sn",
            "-dn",
            "-af",
            &filter,
            "-ac",
            "1",
            "-ar",
            &HZ.to_string(),
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| AUDIO_FAILED)?;
    let mut pcm = Vec::with_capacity(MAX_BYTES + 1);
    let read = child
        .stdout
        .take()
        .expect("stdout piped")
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut pcm);
    if read.is_err() || pcm.len() > MAX_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AUDIO_FAILED.into());
    }
    if !child.wait().map_err(|_| AUDIO_FAILED)?.success() || pcm.is_empty() || pcm.len() % 2 != 0 {
        return Err(AUDIO_FAILED.into());
    }
    Ok(pcm)
}

fn envelope(pcm: &[u8]) -> Result<(Vec<f32>, f64), String> {
    if pcm.is_empty() || pcm.len() > MAX_BYTES || pcm.len() % 2 != 0 {
        return Err(FAILED.into());
    }
    let samples = pcm.len() / 2;
    let mut peaks = vec![0f32; BINS];
    for (i, bytes) in pcm.chunks_exact(2).enumerate() {
        let amp = i16::from_le_bytes([bytes[0], bytes[1]]).unsigned_abs() as f32;
        let bin = i * BINS / samples;
        peaks[bin] = peaks[bin].max(amp);
    }
    let largest = peaks.iter().copied().fold(0f32, f32::max);
    if largest > 0.0 {
        for p in &mut peaks {
            *p = (*p / largest).powf(0.65);
        }
    }
    Ok((peaks, samples as f64 / HZ as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_plays_only_the_selected_track_and_matches_wave_time() {
        let ff = Path::new("ffmpeg");
        let file = std::env::temp_dir().join(format!("트랙 미리듣기-{}.mkv", std::process::id()));
        let generated = Command::new(ff)
            .args([
                "-nostdin",
                "-n",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo:d=11",
                "-f",
                "lavfi",
                "-i",
                "sine=f=500:r=44100:d=0.5",
                "-map",
                "0:a",
                "-map",
                "1:a",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&file)
            .status()
            .unwrap();
        assert!(generated.success());
        let long = preview(ff, &file, 0);
        let short = preview(ff, &file, 1);
        let wave = read(ff, &file, 1);
        let missing = preview(ff, &file, 2);
        std::fs::remove_file(file).unwrap();

        let long = long.unwrap();
        assert_eq!(long.len(), 960_000);
        assert!(long.iter().all(|&b| b == 0));
        let short = short.unwrap();
        assert_eq!(short.len(), 48_000);
        assert_eq!(wave.unwrap().1, short.len() as f64 / 96_000.);
        let samples = short
            .chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect::<Vec<_>>();
        let cycles = samples.windows(2).filter(|p| p[0] <= 0 && p[1] > 0).count();
        assert!(cycles.abs_diff(250) <= 1);
        assert!(missing.is_err());
    }

    #[test]
    fn fractional_aac_windows_join_across_packet_boundaries_and_preserve_gaps() {
        let ff = Path::new("ffmpeg");
        let file = std::env::temp_dir().join(format!("구간 확인-{}.mkv", std::process::id()));
        assert!(Command::new(ff)
            .args([
                "-nostdin",
                "-n",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=f=2279:r=48000:d=23.125",
                "-af",
                "aselect='not(between(t,4,4.75))'",
                "-c:a",
                "aac",
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success());

        let at = 0.362751;
        let first = preview_at(ff, &file, 0, at).unwrap();
        let second = preview_at(ff, &file, 0, at + 10.).unwrap();
        let across = preview_at(ff, &file, 0, at + 9.5).unwrap();
        let wave = read_at(ff, &file, 0, at + 10.).unwrap();
        let tail = preview_at(ff, &file, 0, at + 20.).unwrap();
        let tail_wave = read_at(ff, &file, 0, at + 20.).unwrap();
        let past_end = preview_at(ff, &file, 0, 24.);
        std::fs::remove_file(file).unwrap();

        assert_eq!(first.len(), MAX_BYTES);
        assert_eq!(second.len(), MAX_BYTES);
        assert_eq!(across.len(), MAX_BYTES);
        assert_eq!(wave, envelope(&second).unwrap());
        assert_eq!(tail_wave, envelope(&tail).unwrap());
        assert!((2.7..2.9).contains(&tail_wave.1));
        assert!(past_end.is_err());
        // The timestamp gap should remain silent in its original position.
        assert!(first[8 * HZ..8 * HZ + HZ / 2].iter().all(|b| *b == 0));

        // Compare both halves of the seam against one uninterrupted decode.
        // AAC noise substitution can change the low bits after a seek.
        let joined = [&first[MAX_BYTES - HZ..], &second[..HZ]].concat();
        let error: u64 = joined
            .chunks_exact(2)
            .zip(across.chunks_exact(2))
            .map(|(a, b)| {
                let a = i16::from_le_bytes([a[0], a[1]]);
                let b = i16::from_le_bytes([b[0], b[1]]);
                u64::from(a.abs_diff(b))
            })
            .sum();
        assert!(error < 20 * HZ as u64);
    }

    #[test]
    fn short_wave_seeks_to_the_exact_last_sample_without_padding() {
        let ff = Path::new("ffmpeg");
        let file = std::env::temp_dir().join(format!("마지막 샘플-{}.wav", std::process::id()));
        assert!(Command::new(ff)
            .args([
                "-nostdin",
                "-n",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=f=997:r=48000:d=4",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let all = preview(ff, &file, 0).unwrap();
        let last = 4. - 1. / HZ as f64;
        let tail = preview_at(ff, &file, 0, last).unwrap();
        let wave = read_at(ff, &file, 0, last).unwrap();
        let at_end = preview_at(ff, &file, 0, 4.);
        std::fs::remove_file(file).unwrap();
        assert_eq!(tail, all[all.len() - 2..]);
        assert_eq!(wave.1, 1. / HZ as f64);
        assert!(at_end.is_err());
    }

    #[test]
    fn invalid_offsets_are_rejected_before_launching_ffmpeg() {
        let path = Path::new("");
        for at in [-1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e8] {
            assert!(preview_at(path, path, 0, at).is_err());
            assert!(read_at(path, path, 0, at).is_err());
        }
    }

    #[test]
    fn real_peaks_include_the_last_sample() {
        let mut s = vec![0_i16; HZ * 10];
        s[0] = 8192;
        s[HZ * 10 - 1] = i16::MIN;
        let (p, seconds) =
            envelope(&s.into_iter().flat_map(i16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        assert_eq!(seconds, 10.0);
        assert_eq!(p.len(), BINS);
        assert!((p[0] - 0.25f32.powf(0.65)).abs() < 1e-5);
        assert_eq!(p[BINS - 1], 1.);
        assert!(p[1..BINS - 1].iter().all(|&v| v == 0.));
    }

    #[test]
    fn short_silence_is_silent() {
        let (p, seconds) = envelope(&[0; 1200]).unwrap();
        assert_eq!(seconds, 0.0125);
        assert_eq!(p, vec![0.0; BINS]);
    }

    #[test]
    fn reject_broken_or_oversized_pcm() {
        assert!(envelope(&[]).is_err());
        assert!(envelope(&[0; 9]).is_err());
        assert!(envelope(&vec![0; MAX_BYTES + 4]).is_err());
    }
}
