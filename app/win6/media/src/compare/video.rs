//! In-memory video preview. Feed FFmpeg only the current processed microphone
//! and explicitly approved extras. No source file URL or scratch MP4 is exposed.
use super::{ff, mix_graph, probe, process_mic, read_bytes, validate_tracks, Window, BAD_TIME, SR};
use std::path::Path;

const BAD_VIDEO: &str = "이 구간은 미리 볼 수 없어요. 다른 구간을 골라 주세요.";
// Ten seconds of capped 2.6 Mbit/s video + AAC normally takes under 4 MiB.
const MAX_PREVIEW: usize = 6 * 1024 * 1024;

#[allow(clippy::too_many_arguments)]
pub fn video_preview(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    start: f64,
    seconds: f64,
    mic: usize,
    extras: &[usize],
    texture: bool,
) -> Result<Vec<u8>, String> {
    if !start.is_finite() || start < 0.0 {
        return Err(BAD_TIME.into());
    }
    if !(1.0 / SR as f64..=10.).contains(&seconds) {
        return Err("미리 볼 구간을 10초 이내로 골라 주세요.".into());
    }
    let input = super::local_path(input)?;
    let source = probe(ffprobe, &input)?;
    let (video, _) = source.video.ok_or("영상이 있는 파일을 열어 주세요.")?;
    validate_tracks(source.info.tracks.len(), mic, extras)?;
    let window = Window::with_seconds(start, source.info.duration, seconds)?;
    let raw = window.decode(ffmpeg, &input, mic, false)?;
    let pcm = process_mic(&raw, texture)?;

    let mut cmd = ff(ffmpeg)?;
    window.input(&mut cmd, &input);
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
    ]);

    // Cut *after* the same limiter and latency compensation as export. Keep
    // the shared seek origin on the video side, including late stream starts.
    // fps fills a delayed first frame or drops pre-roll to cover t=0. Repeat
    // the last frame for a short audio tail, even a final sub-frame page.
    // The output -t always limits this to the requested interval.
    let graph = format!(
        "{};[out]atrim=start_sample={}:end_sample={},asetpts=PTS-STARTPTS[a];\
         [0:{video}]settb=AVTB,setpts=PTS-{}/{SR}/TB,\
         tpad=stop_mode=clone:stop_duration=10,fps=30:start_time=0,\
         scale=w='min(iw,960)':h='min(ih,540)':force_original_aspect_ratio=decrease:\
         force_divisible_by=2:flags=fast_bilinear,format=yuv420p[v]",
        mix_graph(1, extras, window.span as u64, false),
        window.skip,
        window.skip + window.frames,
        window.skip
    );
    let duration = format!("{:.9}", window.frames as f64 / SR as f64);
    // delay_moov retains the AAC priming edit, unlike empty_moov. Dropping
    // B-frames avoids a decoding-order offset in older desktop webviews.
    cmd.args([
        "-abort_on",
        "empty_output_stream",
        "-filter_complex",
        &graph,
        "-map",
        "[v]",
        "-map",
        "[a]",
        "-map_metadata",
        "-1",
        "-map_metadata:s",
        "-1",
        "-map_chapters",
        "-1",
        "-sn",
        "-dn",
        "-t",
        &duration,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-threads:v",
        "3",
        "-crf",
        "21",
        "-maxrate",
        "2600k",
        "-bufsize",
        "2600k",
        "-bf",
        "0",
        "-g",
        "30",
        "-c:a",
        "aac",
        "-ar",
        "48000",
        "-b:a",
        if extras.is_empty() { "128k" } else { "192k" },
        "-movflags",
        "+frag_keyframe+delay_moov+default_base_moof",
        "-f",
        "mp4",
        "pipe:1",
    ]);
    let data = read_bytes(&mut cmd, Some(&pcm), MAX_PREVIEW, BAD_VIDEO)?;
    if data.get(4..8) != Some(b"ftyp") {
        return Err(BAD_VIDEO.into());
    }
    Ok(data)
}
