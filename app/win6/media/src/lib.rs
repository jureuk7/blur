//! Stream mic PCM between two local FFmpeg processes. Only explicitly mapped
//! streams can reach the output. No network protocols, shell or raw PCM files.
use keyboard_mask::hybrid::{Processor, DELAY};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

mod compare;
mod example;
pub use compare::{compare_clip, compare_monitor, compare_tracks, video::video_preview};
pub use example::typing_example;

const SR: usize = 48_000;
const FORMATS: &str = "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,wav,flac,mp3,ogg,aac";
const ALIGN: &str = "aresample=48000:async=1:first_pts=0";
const CANCELLED: &str = "저장을 취소했어요.";

#[derive(Debug, Serialize)]
pub struct Info {
    pub duration: f64,
    pub video: bool,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Serialize)]
pub struct Track {
    pub index: usize,
    pub codec: String,
    pub channels: u32,
    pub title: String,
}

struct Source {
    info: Info,
    video: Option<(usize, String)>,
    streams: usize,
    default_audio: Vec<usize>,
}

fn local_path(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|_| "파일 위치를 확인해 주세요.")?;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // A drive letter or its long-path variant. Reject UNC, device paths and ADS.
        match path.components().next() {
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                ()
            }
            _ => return Err("이 컴퓨터에 있는 파일을 선택해 주세요.".into()),
        }
        if path
            .components()
            .any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().contains(':')))
        {
            return Err("파일 이름을 확인해 주세요.".into());
        }
    }
    Ok(path)
}

fn tool(program: &Path) -> Result<Command, String> {
    if !program.is_absolute() || !program.is_file() {
        return Err("FFmpeg와 ffprobe가 모두 설치돼 있는지 확인해 주세요.".into());
    }
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(["-v", "error"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

fn local_input(cmd: &mut Command, input: &Path) {
    cmd.args([
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        FORMATS,
        "-i",
    ])
    .arg(input);
}

pub fn inspect(ffprobe: &Path, input: &Path) -> Result<Info, String> {
    Ok(probe(ffprobe, &local_path(input)?)?.info)
}

fn probe(ffprobe: &Path, input: &Path) -> Result<Source, String> {
    if !input.is_file() {
        return Err("원본을 찾을 수 없어요. 파일 위치를 확인해 주세요.".into());
    }
    let mut cmd = tool(ffprobe)?;
    cmd.args(["-of", "json", "-show_entries",
      "stream=index,codec_type,codec_name,channels:stream_disposition=attached_pic,default:stream_tags=title,handler_name:format=duration,start_time,format_name"]);
    local_input(&mut cmd, input);
    let out = cmd
        .output()
        .map_err(|e| format!("ffprobe를 실행할 수 없어요. {e}"))?;
    if !out.status.success() {
        return Err("녹화를 마친 뒤 MKV, MP4, MOV 또는 오디오 파일을 열어 주세요.".into());
    }
    let root: Value =
        serde_json::from_slice(&out.stdout).map_err(|_| "파일 정보를 읽을 수 없어요.")?;
    let format = &root["format"];
    let time = |key: &str| {
        format[key]
            .as_str()?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
    };
    let mut duration = time("duration")
        .ok_or("파일 길이를 확인할 수 없어요. 녹화 중이라면 녹화를 끝낸 뒤 다시 열어 주세요.")?;
    // FFmpeg reports a Matroska segment's *end* time here. Default input
    // handling rebases every selected stream to the file's first timestamp.
    if format["format_name"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .any(|s| s == "matroska")
    {
        duration -= time("start_time").unwrap_or(0.0);
    }
    if !(duration > 0. && duration < 1e8) {
        return Err("녹화 시간을 확인해 주세요.".into());
    }
    let streams = root["streams"]
        .as_array()
        .ok_or("파일에서 트랙 정보를 읽을 수 없어요.")?;
    let mut tracks = Vec::new();
    let mut default_audio = Vec::new();
    let mut video = None;
    for stream in streams {
        let codec = stream["codec_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_string();
        match stream["codec_type"].as_str() {
            Some("audio") => {
                if stream["disposition"]["default"] == 1 {
                    default_audio.push(tracks.len());
                }
                let tags = &stream["tags"];
                let title = tags["title"]
                    .as_str()
                    .or_else(|| tags["handler_name"].as_str())
                    .unwrap_or("");
                tracks.push(Track {
                    index: tracks.len(),
                    channels: stream["channels"].as_u64().unwrap_or(0) as u32,
                    title: title.chars().filter(|c| !c.is_control()).take(80).collect(),
                    codec,
                });
            }
            Some("video") if video.is_none() && stream["disposition"]["attached_pic"] != 1 => {
                video = Some((
                    stream["index"]
                        .as_u64()
                        .ok_or("영상 트랙 번호를 확인할 수 없어요.")? as usize,
                    codec,
                ));
            }
            _ => (),
        }
    }
    if tracks.is_empty() {
        return Err("이 파일에는 오디오 트랙이 없어요.".into());
    }
    Ok(Source {
        info: Info {
            duration,
            video: video.is_some(),
            tracks,
        },
        video,
        streams: streams.len(),
        default_audio,
    })
}

fn ff(program: &Path) -> Result<Command, String> {
    let mut cmd = tool(program)?;
    cmd.args(["-nostdin", "-nostats", "-hide_banner", "-xerror"]);
    Ok(cmd)
}

// A guard owns the child until it has been reaped, including startup and error paths.
struct Job(Child);
impl Job {
    fn start(cmd: &mut Command) -> Result<Self, String> {
        cmd.spawn()
            .map(Self)
            .map_err(|e| format!("FFmpeg를 실행할 수 없어요. {e}"))
    }
    fn abort(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
    fn finish(&mut self, cancel: &AtomicBool, reason: &str) -> Result<(), String> {
        loop {
            check(cancel)?;
            match self.0.try_wait().map_err(|_| reason)? {
                Some(s) if s.success() => return Ok(()),
                Some(_) => return Err(reason.into()),
                None => thread::sleep(Duration::from_millis(30)),
            }
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.abort();
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

// Read chunks, including short final blocks and partial pipe samples. The
// engine has a fixed latency. Skip its leading silence and drain the tail once.
fn pump(
    r: impl Read,
    w: impl Write,
    texture: bool,
    cancel: &AtomicBool,
    report: impl Fn(u64),
) -> Result<(), String> {
    pump_monitored(r, w, texture, cancel, report, |_| {})
}

fn pump_monitored(
    mut r: impl Read,
    mut w: impl Write,
    texture: bool,
    cancel: &AtomicBool,
    report: impl Fn(u64),
    mut retained: impl FnMut(f32),
) -> Result<(), String> {
    const BLOCK: usize = 16384;
    let mut buf = [0u8; BLOCK * 4];
    let mut data = Vec::with_capacity(buf.len());
    let mut proc = Processor::with_active_profile(texture)?;
    let mut count: u64 = 0;
    let mut skip = DELAY;
    let mut last = 0;
    let mut pending = 0;
    loop {
        check(cancel)?;
        let n = match r.read(&mut buf[pending..]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("마이크 소리를 읽을 수 없어요.".into()),
        };
        let total = pending + n;
        if n == 0 && (pending != 0 || count == 0) {
            return Err("마이크 트랙이 비어 있거나 손상됐어요.".into());
        }
        data.clear();
        let mut emit = |x: f32| {
            let (y, mic) = proc.process_split(if x.is_finite() { x } else { 0.0 });
            if skip > 0 {
                skip -= 1;
            } else {
                retained(mic);
                data.extend_from_slice(&y.to_le_bytes());
            }
        };
        if n == 0 {
            for _ in 0..DELAY {
                emit(0.0);
            }
        } else {
            for s in buf[..total].chunks_exact(4) {
                emit(f32::from_le_bytes([s[0], s[1], s[2], s[3]]));
            }
        }
        proc.check()?;
        w.write_all(&data)
            .map_err(|_| "저장 공간이 충분한지, 코덱을 지원하는지 확인해 주세요.")?;
        if n == 0 {
            break;
        }
        pending = total % 4;
        buf.copy_within(total - pending..total, 0);
        count += (total / 4) as u64;
        if count - last >= SR as u64 / 4 {
            report(count);
            last = count;
        }
    }
    w.flush()
        .map_err(|_| "오디오를 저장하지 못했어요.".to_owned())
}

fn fingerprint(input: &Path) -> Result<(u64, std::time::SystemTime), String> {
    let md =
        fs::metadata(input).map_err(|_| "원본을 찾을 수 없어요. 파일 위치를 확인해 주세요.")?;
    Ok((
        md.len(),
        md.modified()
            .map_err(|_| "원본을 마지막으로 수정한 시간을 확인할 수 없어요.")?,
    ))
}

fn validate_tracks(count: usize, mic: usize, extras: &[usize]) -> Result<(), String> {
    if mic >= count
        || extras.iter().any(|&i| i >= count || i == mic)
        || extras.windows(2).any(|w| w[0] >= w[1])
    {
        return Err("마이크와 함께 저장할 트랙을 다시 확인해 주세요.".into());
    }
    Ok(())
}

// The pipe carries only processed microphone PCM during export. When keeping
// separate stems, split it before mixing. Never map the original mic as a stem.
fn mix_graph(pipe: usize, extras: &[usize], expected: u64, stems: bool) -> String {
    let finish = format!("alimiter=limit=0.88:level=0:latency=1,apad=whole_len={expected}");
    if extras.is_empty() {
        return format!("[{pipe}:a:0]{finish}[out]");
    }
    let mut graph = format!("[{pipe}:a:0]");
    if stems {
        graph.push_str(&format!(
            "asplit=2[feed][solo];[solo]{finish}[protected];[feed]"
        ));
    }
    graph.push_str("pan=stereo|c0=c0|c1=c0[mic];");
    let mut sources = String::from("[mic]");
    for i in extras {
        graph.push_str(&format!(
            "[0:a:{i}]{ALIGN},aformat=channel_layouts=stereo[extra{i}];"
        ));
        sources.push_str(&format!("[extra{i}]"));
    }
    let count = extras.len() + 1;
    let weights = " 0.85".repeat(extras.len());
    format!("{graph}{sources}amix=inputs={count}:duration=longest:weights='1{weights}':normalize=0,{finish}[out]")
}

fn mic_title(mic: usize) -> String {
    format!("편집한 마이크 · 트랙 {}", mic + 1)
}
fn extra_title(index: usize) -> String {
    format!("원본 트랙 {}", index + 1)
}
const MIX_TITLE: &str = "전체 소리";

/// Only recognized extensions may enter the save dialog, the muxer or history.
/// MP4 and MOV keep the video bitstream, but have one playback mix for players
/// which display just the first audio track. Editable stems remain MKV-only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportFormat {
    Mkv,
    Mp4,
    Mov,
    M4a,
    Mp3,
    Wav,
    Flac,
}

impl ExportFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext {
            "mkv" => Self::Mkv,
            "mp4" => Self::Mp4,
            "mov" => Self::Mov,
            "m4a" => Self::M4a,
            "mp3" => Self::Mp3,
            "wav" => Self::Wav,
            "flac" => Self::Flac,
            _ => return None,
        })
    }

    fn video(self) -> bool {
        matches!(self, Self::Mkv | Self::Mp4 | Self::Mov)
    }

    fn accepts_video(self, codec: &str) -> bool {
        match self {
            Self::Mkv => true,
            Self::Mp4 => matches!(
                codec,
                "h264" | "hevc" | "av1" | "vp9" | "mpeg4" | "mpeg2video" | "mjpeg"
            ),
            Self::Mov => matches!(
                codec,
                "h264" | "hevc" | "mpeg4" | "mpeg2video" | "prores" | "mjpeg" | "dnxhd" | "png"
            ),
            _ => false,
        }
    }

    fn audio_codec(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "pcm_s24le",
            Self::Flac => "flac",
            _ => "aac",
        }
    }
}

fn map_audio(cmd: &mut Command, mic: usize, extras: &[usize], stems: bool, format: ExportFormat) {
    cmd.args([
        "-map",
        "[out]",
        "-ar:a:0",
        "48000",
        "-disposition:a:0",
        "default",
    ]);
    match format {
        ExportFormat::Mp3 => {
            cmd.args(["-c:a:0", "libmp3lame", "-b:a:0", "256k"]);
        }
        ExportFormat::Wav => {
            // Long stereo live streams can exceed a conventional RIFF header.
            cmd.args(["-c:a:0", format.audio_codec(), "-rf64", "auto"]);
        }
        ExportFormat::Flac => {
            cmd.args([
                "-c:a:0",
                format.audio_codec(),
                "-sample_fmt:a:0",
                "s32",
                "-bits_per_raw_sample:a:0",
                "24",
            ]);
        }
        _ => {
            cmd.args([
                "-c:a:0",
                format.audio_codec(),
                "-b:a:0",
                if extras.is_empty() { "128k" } else { "192k" },
            ]);
        }
    }
    if format.video() {
        let first = if extras.is_empty() {
            mic_title(mic)
        } else {
            MIX_TITLE.to_owned()
        };
        cmd.args(["-metadata:s:a:0", &format!("title={first}")]);
    }
    if !stems {
        return;
    }
    cmd.args([
        "-map",
        "[protected]",
        "-c:a:1",
        "aac",
        "-ar:a:1",
        "48000",
        "-b:a:1",
        "128k",
        "-disposition:a:1",
        "0",
        "-metadata:s:a:1",
        &format!("title={}", mic_title(mic)),
    ]);
    for (idx, &original) in extras.iter().enumerate() {
        let out = idx + 2;
        cmd.args([
            "-map",
            &format!("0:a:{original}"),
            &format!("-c:a:{out}"),
            "copy",
            &format!("-disposition:a:{out}"),
            "0",
            &format!("-metadata:s:a:{out}"),
            &format!("title={}", extra_title(original)),
        ]);
    }
}

// Validate before publishing the temporary file and again before reading B.
fn layout_matches(
    rendered: &Source,
    original: &Info,
    mic: usize,
    extras: &[usize],
    format: ExportFormat,
    stems: bool,
) -> bool {
    let video = format.video();
    let tracks = &rendered.info.tracks;
    let expected = if stems { 2 + extras.len() } else { 1 };
    if rendered.streams != expected + usize::from(video)
        || tracks.len() != expected
        || rendered.info.video != video
        || (rendered.info.duration - original.duration).abs() > 0.5
        || tracks[0].codec != format.audio_codec()
        || tracks[0].channels != if extras.is_empty() { 1 } else { 2 }
    {
        return false;
    }
    if !stems {
        return true;
    }
    rendered.default_audio == [0]
        && tracks[0].title == MIX_TITLE
        && tracks[1].channels == 1
        && tracks[1].codec == "aac"
        && tracks[1].title == mic_title(mic)
        && tracks[2..].iter().zip(extras).all(|(dest, &index)| {
            let source = &original.tracks[index];
            dest.title == extra_title(index)
                && dest.codec == source.codec
                && dest.channels == source.channels
        })
}

#[allow(clippy::too_many_arguments)]
pub fn convert(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    output: &Path,
    mic: usize,
    game: Option<usize>,
    texture: bool,
    cancel: &AtomicBool,
    progress: impl Fn(f64),
) -> Result<(), String> {
    export_tracks(
        ffmpeg,
        ffprobe,
        input,
        output,
        mic,
        game.as_slice(),
        false,
        texture,
        cancel,
        progress,
    )
}

/// Legacy editing export. In MKV, this also includes separate editable tracks.
/// For new callers use [`export_tracks`] with `keep_separate = false` by default.
#[allow(clippy::too_many_arguments)]
pub fn convert_tracks(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    output: &Path,
    mic: usize,
    extras: &[usize],
    texture: bool,
    cancel: &AtomicBool,
    progress: impl Fn(f64),
) -> Result<(), String> {
    export_tracks(
        ffmpeg, ffprobe, input, output, mic, extras, true, texture, cancel, progress,
    )
}

/// Export one playback mix. Only an explicit `keep_separate` on MKV with
/// extras adds a processed mic stem and copies the approved original extras.
/// Even the single mix contains the audio of every supplied extra, so callers
/// must screen those tracks for mic overlap and confirm them before export.
#[allow(clippy::too_many_arguments)]
pub fn export_tracks(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    output: &Path,
    mic: usize,
    extras: &[usize],
    keep_separate: bool,
    texture: bool,
    cancel: &AtomicBool,
    progress: impl Fn(f64),
) -> Result<(), String> {
    check(cancel)?;
    let input = local_path(input)?;
    let output = local_path(output)?;
    let ext = output
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let format =
        ExportFormat::from_extension(&ext).ok_or("저장 유형과 파일 형식을 다시 확인해 주세요.")?;
    let video = format.video();
    if output
        .try_exists()
        .map_err(|_| "저장할 위치를 확인해 주세요.")?
    {
        return Err("같은 이름의 파일이 있어요. 다른 이름으로 저장해 주세요.".into());
    }
    let original = fingerprint(&input)?;
    let source = probe(ffprobe, &input)?;
    validate_tracks(source.info.tracks.len(), mic, extras)?;
    let stems = format == ExportFormat::Mkv && keep_separate && !extras.is_empty();
    if video {
        let (_, codec) = source
            .video
            .as_ref()
            .ok_or("영상이 없는 파일은 오디오 형식으로 저장해 주세요.")?;
        if !format.accepts_video(codec) {
            return Err("이 영상은 선택한 형식으로 저장할 수 없어요. MKV를 선택해 주세요.".into());
        }
    }
    let expected = (source.info.duration * SR as f64).round() as u64;
    let temp = tempfile::Builder::new()
        .prefix(".replayguard-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(output.parent().ok_or("저장할 폴더를 확인해 주세요.")?)
        .map_err(|e| format!("저장할 폴더를 확인해 주세요. {e}"))?
        .into_temp_path();
    check(cancel)?;
    progress(0.0);

    let mut decode = ff(ffmpeg)?;
    local_input(&mut decode, &input);
    decode
        .args([
            "-map",
            &format!("0:a:{mic}"),
            "-af",
            ALIGN,
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .stdout(Stdio::piped());

    let mut encode = ff(ffmpeg)?;
    encode.arg("-y");
    let need_input = video || !extras.is_empty();
    if need_input {
        local_input(&mut encode, &input);
    }
    encode.args([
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
    let pipe = usize::from(need_input);
    let graph = mix_graph(pipe, extras, expected, stems);
    encode.args(["-filter_complex", &graph]);
    if video {
        let (index, codec) = source.video.as_ref().ok_or("이 파일에는 영상이 없어요.")?;
        encode.args(["-map", &format!("0:{index}"), "-c:v", "copy"]);
        if format != ExportFormat::Mkv && codec == "hevc" {
            encode.args(["-tag:v:0", "hvc1"]);
        }
    }
    map_audio(&mut encode, mic, extras, stems, format);
    encode
        .args([
            "-map_metadata",
            "-1",
            "-map_metadata:s",
            "-1",
            "-map_chapters",
            "-1",
            "-sn",
            "-dn",
        ])
        .arg(&temp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());

    let mut reader = Job::start(&mut decode)?;
    let mut writer = Job::start(&mut encode)?;
    let r = reader
        .0
        .stdout
        .take()
        .ok_or("마이크 소리를 읽을 수 없어요.")?;
    let w = writer.0.stdin.take().ok_or("오디오를 저장하지 못했어요.")?;
    // A blocked disk write or decode may stall both pipes. The caller thread
    // can still close both processes on cancellation, then join the worker.
    thread::scope(|scope| -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = scope.spawn(move || {
            pump(r, w, texture, cancel, |samples| {
                let _ = tx.try_send(samples);
            })
        });
        let mut previous = std::time::Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                reader.abort();
                writer.abort();
                break;
            }
            match rx.recv_timeout(Duration::from_millis(75)) {
                Ok(samples) if previous.elapsed() >= Duration::from_millis(100) => {
                    progress((samples as f64 / expected.max(1) as f64).min(0.99));
                    previous = std::time::Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => break,
                _ => (),
            }
        }
        let result = worker.join().map_err(|_| "소리를 처리하지 못했어요.")?;
        check(cancel)?;
        result
    })?;
    reader.finish(
        cancel,
        "마이크 소리를 읽을 수 없어요. 파일과 코덱을 확인해 주세요.",
    )?;
    writer.finish(
        cancel,
        "저장 공간이 충분한지, 코덱을 지원하는지 확인해 주세요.",
    )?;
    progress(0.995);
    check(cancel)?;

    let rendered = probe(ffprobe, &temp)?;
    if !layout_matches(&rendered, &source.info, mic, extras, format, stems)
        || (video && rendered.video.as_ref().map(|v| &v.1) != source.video.as_ref().map(|v| &v.1))
    {
        return Err("저장할 파일의 트랙이나 길이를 확인할 수 없어 저장을 멈췄어요.".into());
    }
    if fingerprint(&input)? != original {
        return Err("작업 도중 원본이 바뀌어 저장을 취소했어요.".into());
    }
    check(cancel)?;
    temp.persist_noclobber(&output)
        .map_err(|e| format!("새 파일 이름을 확인해 주세요. {}", e.error))?;
    progress(1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ShortReads<'a>(&'a [u8]);
    impl Read for ShortReads<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let limit = buf.len().min(7);
            self.0.read(&mut buf[..limit])
        }
    }

    #[test]
    fn irregular_reads_preserve_exact_length_and_drain_tail() {
        let cancel = AtomicBool::new(false);
        for n in [1, 479, 481, DELAY - 1, DELAY, DELAY + 1, 24_005] {
            let input: Vec<u8> = (0..n)
                .flat_map(|i| ((i as f32 * 0.02).sin() * 0.1).to_le_bytes())
                .collect();
            let mut expected = vec![];
            let mut got = vec![];
            pump(input.as_slice(), &mut expected, false, &cancel, |_| {}).unwrap();
            pump(ShortReads(&input), &mut got, false, &cancel, |_| {}).unwrap();
            assert_eq!(got.len(), input.len());
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn empty_and_truncated_pcm_fail() {
        for n in [0, 1, 2, 3, 4097] {
            let pcm = vec![0; n];
            assert!(pump(
                pcm.as_slice(),
                io::sink(),
                false,
                &AtomicBool::new(false),
                |_| {}
            )
            .is_err());
        }
    }
}
