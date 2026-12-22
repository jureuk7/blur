//! Compare all audio streams from beginning to end. This detects common signal
//! in the selected microphone and other tracks, not whether a track is safe.
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const RATE: usize = 4000;
const MAX_LAG: usize = RATE / 10;
const STEP: usize = RATE / 2;
// A one-second signal plus zero padding for the lags of interest. Extra
// padding up to a smooth FFT length avoids an expensive prime-size transform.
const N: usize = 4500;
const STALL: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(30);
const FORMATS: &str = "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,wav,flac,mp3,ogg,aac";
const FAILED: &str = "트랙을 비교하지 못했어요. 원본 소리를 직접 확인해 주세요.";

// Map each stereo pair to two disjoint channels. With no normalization and
// disjoint pairs, amix is only a multiplexer. Unlike amerge it keeps reading
// until the longest input ends, without apad concealing a short decode.
fn decode(ffmpeg: &Path, path: &Path, tracks: usize) -> Result<Child, String> {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut filter = String::new();
    for i in 0..tracks {
        let left = i * 2;
        let right = left + 1;
        let channels = tracks * 2;
        filter.push_str(&format!(
            "[0:a:{i}]aresample={RATE}:async=1:first_pts=0,aformat=channel_layouts=stereo:sample_fmts=flt,highpass=f=160,pan={channels}C|c{left}=c0|c{right}=c1[a{i}];"
        ));
    }
    for i in 0..tracks {
        filter.push_str(&format!("[a{i}]"));
    }
    filter.push_str(&format!(
        "amix=inputs={tracks}:normalize=0:duration=longest[out]"
    ));
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-filter_complex_threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        FORMATS,
        "-i",
    ])
    .arg(path)
    .args([
        "-filter_complex",
        &filter,
        "-map",
        "[out]",
        "-f",
        "f32le",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped())
    .spawn()
    .map_err(|_| FAILED.into())
}

struct Plan {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    product: Vec<Complex32>,
}

impl Plan {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(N);
        let inverse = planner.plan_fft_inverse(N);
        let len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex32::default(); len],
            product: vec![Complex32::default(); N],
        }
    }

    fn correlate(
        &mut self,
        a: &Channel,
        b: &Channel,
        lags: &mut Lags,
        accumulate: bool,
    ) -> (f32, f32) {
        for ((p, x), y) in self.product.iter_mut().zip(&a.spectrum).zip(&b.spectrum) {
            *p = x.conj() * y;
        }
        self.inverse
            .process_with_scratch(&mut self.product, &mut self.scratch);
        // Scale by the entire window, not only its intersection at a lag.
        let scale = 1.0 / ((a.energy * b.energy).sqrt() * N as f32);
        let direct = (self.product[0].re * scale).abs();
        let mut peak = direct;
        let mut best = MAX_LAG;
        if accumulate {
            lags.blocks += 1;
            lags.sums.resize(2 * MAX_LAG + 1, 0.);
            lags.local.resize(2 * MAX_LAG + 1, 0.);
        }
        for (i, p) in self.product[N - MAX_LAG..]
            .iter()
            .chain(&self.product[..=MAX_LAG])
            .enumerate()
        {
            let score = p.re * scale;
            if score.abs() > peak {
                peak = score.abs();
                best = i;
            }
            if accumulate {
                lags.sums[i] += score;
                lags.local[i] += score;
            }
        }
        if accumulate && lags.blocks % 8 == 0 {
            // A short, faint copy can vanish inside an hour-long average.
            lags.local_match |= significant(&lags.local, 8, 12.);
            lags.local.fill(0.);
            if lags.blocks == 64 {
                // Repeated game loops are not independent evidence. Accumulating
                // one fixed lag across the whole file would eventually make even
                // unrelated looped channels look like a microphone duplicate.
                lags.local_match |= significant(&lags.sums, lags.blocks, 12.);
                lags.uncertain |= significant(&lags.sums, lags.blocks, 6.);
                lags.blocks = 0;
                lags.sums.fill(0.);
            }
        }
        // Verify a short burst at the best lag. A 300 ms echo can be
        // inconclusive when averaged over the whole second of game audio.
        if (0.1..0.3).contains(&peak) && burst(&a.samples, &b.samples, best) {
            lags.local_match = true;
        }
        (direct, peak)
    }
}

fn burst(a: &[f32], b: &[f32], best: usize) -> bool {
    let a = &a[MAX_LAG.saturating_sub(best)..];
    let b = &b[best.saturating_sub(MAX_LAG)..];
    const LEN: usize = RATE / 5;
    a.windows(LEN)
        .zip(b.windows(LEN))
        .step_by(LEN / 2)
        .any(|(x, y)| {
            let (mut xx, mut yy, mut xy) = (0., 0., 0.);
            for (a, b) in x.iter().zip(y) {
                xx += a * a;
                yy += b * b;
                xy += a * b;
            }
            xx.min(yy) > LEN as f32 * 1e-10 && xy.abs() >= 0.45 * (xx * yy).sqrt()
        })
}

struct Channel {
    samples: Vec<f32>,
    spectrum: Vec<Complex32>,
    energy: f32,
}

impl Channel {
    fn new() -> Self {
        Self {
            samples: vec![0.; RATE],
            spectrum: vec![Complex32::default(); N],
            energy: 0.,
        }
    }

    fn prepare(&mut self, plan: &mut Plan) {
        self.energy = self.samples.iter().map(|x| x * x).sum();
        if self.energy < RATE as f32 * 1e-10 {
            return;
        }
        for (p, &x) in self.spectrum.iter_mut().zip(&self.samples) {
            *p = Complex32::new(x, 0.);
        }
        self.spectrum[RATE..].fill(Complex32::default());
        plan.forward
            .process_with_scratch(&mut self.spectrum, &mut plan.scratch);
    }
}

fn significant(sums: &[f32], blocks: usize, threshold: f32) -> bool {
    blocks >= 3
        && sums
            .iter()
            .any(|sum| sum.abs() > threshold * (blocks as f32 / RATE as f32).sqrt())
}

// Keep signed lag scores separate by channel pair. An inverted or one-sided
// copy of the microphone must not disappear when adding left and right.
#[derive(Default)]
struct Lags {
    sums: Vec<f32>,
    local: Vec<f32>,
    blocks: usize,
    local_match: bool,
    uncertain: bool,
}

impl Lags {
    fn repeated(&self, threshold: f32) -> bool {
        self.local_match
            || significant(&self.sums, self.blocks, threshold)
            || significant(&self.local, self.blocks % 8, threshold.max(12.))
    }
}

#[derive(Default)]
struct Evidence {
    loudest: f32,
    loud_at: f64,
    strongest: f32,
    match_at: f64,
    comparison_blocks: usize,
    first_block: Option<f64>,
    separated: bool,
    ambiguous: bool,
    lags: [Lags; 4],
}

impl Evidence {
    fn observe(
        &mut self,
        mic: &[Channel],
        target: &[Channel],
        plan: &mut Plan,
        at: f64,
        full: bool,
    ) {
        let mut comparable = false;
        for (i, b) in target.iter().enumerate() {
            if b.energy > self.loudest {
                self.loudest = b.energy;
                self.loud_at = at;
            }
            for (j, a) in mic.iter().enumerate() {
                let energy = a.energy.min(b.energy);
                if energy < RATE as f32 * 1e-10 {
                    continue;
                }
                comparable |= full && energy >= RATE as f32 * 1e-6;
                let (aligned, peak) = plan.correlate(a, b, &mut self.lags[2 * i + j], full);
                if peak > self.strongest {
                    self.strongest = peak;
                    self.match_at = at;
                }
                self.ambiguous |= peak >= 0.18 || aligned >= 0.12;
            }
        }
        if comparable {
            self.comparison_blocks += 1;
            let first = *self.first_block.get_or_insert(at);
            self.separated |= at - first >= 4.;
        }
    }

    fn blocked(&self) -> bool {
        self.strongest >= 0.30 || self.lags.iter().any(|l| l.local_match)
    }

    fn summary(self, index: usize) -> Value {
        let (kind, at) = if self.blocked() || self.lags.iter().any(|l| l.repeated(12.)) {
            ("overlap", self.match_at)
        } else if self.loudest < RATE as f32 * 1e-8 {
            ("quiet", self.loud_at)
        } else if !self.ambiguous
            && !self.lags.iter().any(|l| l.uncertain || l.repeated(5.5))
            && self.comparison_blocks >= 4
            && self.separated
        {
            ("candidate", self.loud_at)
        } else {
            ("unknown", self.loud_at)
        };
        json!({"index":index,"kind":kind,"at":at})
    }
}

// Retain only one second of each channel and its transform. Half-overlapping
// windows cover bursts crossing a second boundary. Only independent windows
// contribute to the sums used to detect a faint persistent copy.
struct Scan {
    channels: Vec<Channel>,
    results: Vec<Evidence>,
    plan: Plan,
    mic: usize,
    filled: usize,
    frames: usize,
}

impl Scan {
    fn new(tracks: usize, mic: usize) -> Self {
        Self {
            channels: (0..2 * tracks).map(|_| Channel::new()).collect(),
            results: (0..tracks).map(|_| Evidence::default()).collect(),
            plan: Plan::new(),
            mic,
            filled: 0,
            frames: 0,
        }
    }

    fn window(&mut self) {
        let start = self.frames - self.filled;
        let at = start as f64 / RATE as f64;
        let full = start % RATE == 0 && self.filled == RATE;
        for (t, pair) in self.channels.chunks_exact_mut(2).enumerate() {
            if self.results[t].blocked() {
                continue;
            }
            for ch in pair {
                ch.samples[self.filled..].fill(0.);
                ch.prepare(&mut self.plan);
            }
        }
        let reference = &self.channels[2 * self.mic..2 * self.mic + 2];
        for (t, target) in self.channels.chunks_exact(2).enumerate() {
            if t != self.mic && !self.results[t].blocked() {
                self.results[t].observe(reference, target, &mut self.plan, at, full);
            }
        }
    }

    fn push(&mut self, raw: &[u8]) -> Result<(), String> {
        let stride = self.channels.len() * 4;
        if raw.len() % stride != 0 {
            return Err(FAILED.into());
        }
        for frame in raw.chunks_exact(stride) {
            for (bytes, ch) in frame.chunks_exact(4).zip(&mut self.channels) {
                let x = f32::from_le_bytes(bytes.try_into().unwrap());
                if !x.is_finite() || x.abs() > 128. {
                    return Err(FAILED.into());
                }
                ch.samples[self.filled] = x;
            }
            self.filled += 1;
            self.frames += 1;
            if self.filled == RATE {
                self.window();
                for ch in &mut self.channels {
                    ch.samples.copy_within(STEP.., 0);
                }
                self.filled -= STEP;
            }
        }
        Ok(())
    }

    fn finish(mut self, duration: f64) -> Result<Vec<Value>, String> {
        // Allow container/codec rounding, never a substantially incomplete read.
        let seconds = self.frames as f64 / RATE as f64;
        if self.frames == 0 || seconds + 0.25 < duration {
            return Err(FAILED.into());
        }
        if self.frames < RATE || self.filled > STEP {
            self.window();
        }
        Ok(self
            .results
            .into_iter()
            .enumerate()
            .filter(|(i, _)| *i != self.mic)
            .map(|(i, e)| e.summary(i))
            .collect())
    }
}

#[allow(dead_code)]
pub(super) fn review(
    ffmpeg: &Path,
    path: &Path,
    mic: usize,
    tracks: usize,
    duration: f64,
) -> Result<Vec<Value>, String> {
    review_with_progress(
        ffmpeg,
        path,
        mic,
        tracks,
        duration,
        &AtomicBool::new(false),
        |_| {},
    )
}

pub(super) fn review_with_progress(
    ffmpeg: &Path,
    path: &Path,
    mic: usize,
    tracks: usize,
    duration: f64,
    cancel: &AtomicBool,
    progress: impl Fn(f64),
) -> Result<Vec<Value>, String> {
    if mic >= tracks
        || tracks > 16
        || !(duration > 0. && duration < 1e8)
        || !path.is_absolute()
        || !ffmpeg.is_absolute()
        || cancel.load(Ordering::Relaxed)
    {
        return Err(FAILED.into());
    }
    if tracks == 1 {
        return Ok(Vec::new());
    }
    let mut child = decode(ffmpeg, path, tracks)?;
    let mut out = child.stdout.take().expect("piped stdout");
    let mut scan = Scan::new(tracks, mic);
    let mut reported = Instant::now();
    progress(0.);
    thread::scope(|scope| {
        // Keep the caller responsive to cancellation even during a blocked
        // decoder read. The bounded queue also backpressures a fast decoder.
        let (tx, rx) = mpsc::sync_channel(1);
        let bytes = RATE * tracks * 2 * 4;
        let reader = scope.spawn(move || -> std::io::Result<()> {
            loop {
                let mut raw = Vec::with_capacity(bytes);
                let n = out.by_ref().take(bytes as u64).read_to_end(&mut raw)?;
                if n == 0 || tx.send(raw).is_err() {
                    return Ok(());
                }
            }
        });
        let mut last = Instant::now();
        let result = (|| {
            loop {
                if cancel.load(Ordering::Relaxed) || last.elapsed() > STALL {
                    return Err(FAILED);
                }
                match rx.recv_timeout(POLL) {
                    Ok(raw) => {
                        scan.push(&raw).map_err(|_| FAILED)?;
                        last = Instant::now();
                        let seconds = scan.frames as f64 / RATE as f64;
                        if seconds > duration + 5. {
                            return Err(FAILED);
                        }
                        if reported.elapsed() >= Duration::from_millis(120) {
                            progress((seconds / duration).min(0.99));
                            reported = last;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            loop {
                if cancel.load(Ordering::Relaxed) || last.elapsed() > STALL {
                    return Err(FAILED);
                }
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => return Ok(()),
                    Ok(None) => thread::sleep(POLL),
                    _ => return Err(FAILED),
                }
            }
        })();
        drop(rx);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        reader.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
        result
    })?;
    let rows = scan.finish(duration)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(FAILED.into());
    }
    progress(1.);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(mut state: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state as i32) as f32 * 1e-10
            })
            .collect()
    }

    fn analyze(mic: &[f32], left: &[f32], right: &[f32]) -> Value {
        let mut scan = Scan::new(2, 0);
        for start in (0..mic.len()).step_by(1024) {
            let mut chunk = vec![];
            for i in start..(start + 1024).min(mic.len()) {
                for v in [mic[i], 0., left[i], right[i]] {
                    chunk.extend_from_slice(&v.to_le_bytes());
                }
            }
            scan.push(&chunk).unwrap();
        }
        scan.finish(mic.len() as f64 / RATE as f64)
            .unwrap()
            .remove(0)
    }

    #[test]
    fn a_copy_on_one_channel_only_blocks_inclusion() {
        let mic = noise(7, 4 * RATE);
        let mut right = noise(90, mic.len());
        let lag = RATE * 74 / 1000;
        for j in lag..mic.len() {
            right[j] -= 0.7 * mic[j - lag];
        }
        assert_eq!(
            analyze(&mic, &noise(31, mic.len()), &right)["kind"],
            "overlap"
        );
    }

    #[test]
    fn suggestions_need_several_independent_active_sections() {
        let mic = noise(96, 8 * RATE);
        let other = noise(10, mic.len());
        let silent = vec![0.; mic.len()];
        assert_eq!(analyze(&mic, &other, &silent)["kind"], "candidate");
        assert_eq!(
            analyze(&mic[..4 * RATE], &other, &silent)["kind"],
            "unknown"
        );
        assert_eq!(analyze(&mic, &silent, &silent)["kind"], "quiet");
        assert_eq!(analyze(&silent, &other, &silent)["kind"], "unknown");
    }

    #[test]
    fn weak_consistent_component_is_not_a_candidate() {
        let mic = noise(7, 12 * RATE);
        let mut bed = noise(925, mic.len());
        for j in 20..mic.len() {
            bed[j] += 0.055 * mic[j - 20];
        }
        assert_ne!(analyze(&mic, &bed, &bed)["kind"], "candidate");
    }

    #[test]
    fn detects_seven_second_mix_in_a_two_minute_file() {
        let mic = noise(641, 120 * RATE);
        let mut bed = noise(650, mic.len());
        for j in 40 * RATE..47 * RATE {
            bed[j] += 0.8 * mic[j];
        }
        let row = analyze(&mic, &bed, &bed);
        assert_eq!(row["kind"], "overlap");
        assert!((39.5..47.).contains(&row["at"].as_f64().unwrap()));
    }

    #[test]
    fn covers_short_burst_crossing_block_boundary_and_final_tail() {
        let mic = noise(641, 20 * RATE + RATE / 3);
        let mut bed = noise(650, mic.len());
        for (from, to) in [
            (10 * RATE - RATE / 5, 10 * RATE + RATE / 5),
            (20 * RATE, mic.len()),
        ] {
            let raw = bed.clone();
            for j in from..to {
                bed[j] += mic[j];
            }
            assert_eq!(analyze(&mic, &bed, &bed)["kind"], "overlap");
            bed = raw;
        }
    }

    #[test]
    fn verifies_a_short_inverted_burst_at_the_best_lag() {
        let mic = noise(641, 12 * RATE);
        let mut bed = noise(650, mic.len());
        let offset = RATE / 20;
        for i in 8 * RATE..8 * RATE + RATE / 3 {
            bed[i] -= 0.8 * mic[i - offset];
        }
        assert_eq!(analyze(&mic, &bed, &bed)["kind"], "overlap");
        assert_eq!(analyze(&bed, &mic, &mic)["kind"], "overlap");
    }

    #[test]
    fn unrelated_looped_audio_is_not_a_persistent_copy() {
        let mic = noise(46, 64 * RATE).repeat(20);
        let other = noise(47, 64 * RATE).repeat(20);
        assert_eq!(analyze(&mic, &other, &other)["kind"], "candidate");
    }

    #[test]
    fn malformed_or_truncated_data_cannot_generate_suggestions() {
        let mut scan = Scan::new(2, 0);
        assert!(scan.push(&[0; 15]).is_err());
        let raw = f32::NAN.to_le_bytes().repeat(4);
        assert!(scan.push(&raw).is_err());
        scan.push(&vec![0; RATE * 16]).unwrap();
        assert!(scan.finish(10.).is_err());
        assert!(Scan::new(2, 0).finish(0.1).is_err());
    }
}
