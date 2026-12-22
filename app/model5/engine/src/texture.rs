//! Independent timing. Optional offline calibration uses only the keyboard take.
//! The bank contains 24 synthetic impacts and 8 lighter returns, mono PCM16 LE.
use rustfft::{num_complex::Complex32, FftPlanner};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, OnceLock};

const N: usize = 4608;
const BANK: &[u8; 32 * N * 2] = include_bytes!("../taps.bin");
const FADE: u32 = 1410;
const TAP_RMS: f32 = 0.0767;
const EDGES: [f32; 8] = [80., 250., 500., 1000., 2000., 4000., 8000., 12000.];
static DEFAULT: OnceLock<Arc<[f32]>> = OnceLock::new();

/// Build a new, independent bank at filter setup. The profile supplies only
/// aggregate band powers. A short set of early reflections softens dry hits.
fn shape(target: [f32; 7]) -> Arc<[f32]> {
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(N);
    let inverse = planner.plan_fft_inverse(N);
    let mut scratch = vec![
        Complex32::default();
        fft.get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len())
    ];
    let mut spectra: Vec<_> = BANK
        .chunks_exact(2)
        .map(|v| Complex32::new(i16::from_le_bytes([v[0], v[1]]) as f32 / 32768., 0.))
        .collect();
    let mut power = [0.; 7];
    for (index, tap) in spectra.chunks_exact_mut(N).enumerate() {
        // Mix delayed copies of the original, never feedback or microphone audio.
        for i in (0..N).rev() {
            for (delay, gain) in [
                (143, 0.21),
                (323, -0.15),
                (505, 0.12),
                (967, -0.10),
                (1387, 0.075),
            ] {
                let offset = delay + (index * 17 + delay) % 71;
                if i >= offset {
                    tap[i].re += gain * tap[i - offset].re;
                }
            }
        }
        fft.process_with_scratch(tap, &mut scratch);
        if index < 24 {
            for (j, edge) in EDGES.windows(2).enumerate() {
                let bin = |hz: f32| (hz * N as f32 / 48000.).ceil() as usize;
                power[j] += tap[bin(edge[0])..bin(edge[1])]
                    .iter()
                    .map(|x| x.norm_sqr())
                    .sum::<f32>();
            }
        }
    }
    let total = power.iter().sum::<f32>();
    let mut eq = [0.; 7];
    for i in 0..7 {
        eq[i] = (target[i] / (7. * power[i] / total).sqrt().max(0.01)).clamp(0.08, 5.);
    }
    // Crossfade across band boundaries to avoid ringing on transients.
    let curve: Vec<_> = (0..=N / 2)
        .map(|k| {
            let hz = k as f32 * 48000. / N as f32;
            let mut gain = eq[0];
            for j in 1..7 {
                let t = ((hz / EDGES[j] - 0.90) * 5.).clamp(0., 1.);
                gain += (eq[j] - eq[j - 1]) * (t * t * (3. - 2. * t));
            }
            gain * (hz / 80.).clamp(0., 1.) * ((17000. - hz) / 5000.).clamp(0., 1.)
        })
        .collect();
    let mut output = Vec::with_capacity(spectra.len());
    for tap in spectra.chunks_exact_mut(N) {
        for (k, x) in tap.iter_mut().enumerate() {
            *x *= curve[k.min(N - k)];
        }
        inverse.process_with_scratch(tap, &mut scratch);
        let mut energy = 0.;
        for (i, x) in tap.iter_mut().enumerate() {
            x.re *= (i.min(N - 1 - i) as f32 / 225.).min(1.);
            energy += x.re * x.re;
        }
        let gain = TAP_RMS / (energy / N as f32).sqrt().max(1e-8);
        output.extend(tap.iter().map(|x| gain * x.re));
    }
    output.into()
}

#[derive(Clone, Copy, Default)]
struct Voice {
    base: usize,
    wait: u32,
    pos: f32,
    rate: f32,
    gain: f32,
}

impl Voice {
    fn render(&mut self, bank: &[f32]) -> f32 {
        if self.gain == 0.0 {
            return 0.0;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return 0.0;
        }
        let i = self.pos as usize;
        if i >= N - 1 {
            self.gain = 0.;
            return 0.;
        }
        let j = self.base + i;
        let a = bank[j];
        let b = bank[j + 1];
        let value = a + (b - a) * (self.pos - i as f32);
        self.pos += self.rate;
        value * self.gain
    }
}

pub(crate) struct Texture {
    state: u64,
    voices: [Voice; 8],
    slot: usize,
    timer: u32,
    fade: u32,
    pace: f32,
    count: u32,
    prev_tap: usize,
    bank: Arc<[f32]>,
    peaks: [f32; 32],
    level: f32,
    duck: f32,
    pub(super) sampled: bool,
}

impl Texture {
    pub(crate) fn new() -> Self {
        let mut h = RandomState::new().build_hasher();
        h.write(b"independent click texture");
        Self::seeded(h.finish())
    }
    pub(super) fn seeded(state: u64) -> Self {
        Self {
            state,
            voices: [Voice::default(); 8],
            slot: 0,
            timer: 0,
            fade: 0,
            pace: 1.0,
            count: 0,
            prev_tap: 24,
            bank: Arc::clone(
                DEFAULT.get_or_init(|| shape([1.35, 1.05, 0.82, 1.22, 1.13, 0.56, 0.33])),
            ),
            peaks: [0.; 32],
            level: 0.022,
            duck: 1.,
            sampled: false,
        }
    }
    pub(crate) fn reset(&mut self) {
        // Clear delayed tails without replaying past random choices.
        self.voices.fill(Voice::default());
        self.slot = 0;
        self.timer = 0;
        self.fade = 0;
        self.count = 0;
        self.pace = 1.;
        self.duck = 1.;
        self.prev_tap = 24;
    }
    // SplitMix64 for sound variation. OS-backed initialization only during new().
    fn rand(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) >> 40) as f32 * (1.0 / 16777216.0)
    }
    pub(crate) fn personalize(&mut self, model: &crate::personal::PersonalModel) {
        self.reset();
        if let Some(data) = &model.taps {
            if self.install(data) {
                return;
            }
        }
        self.bank = shape(model.gains());
        // Limit the reintroduced sound to the calibrated speech level even
        // when the keyboard is closer to the mic than the speaker.
        self.level = (model.level() * 0.48)
            .min(0.30 * model.voice_rms)
            .min(0.032)
            / TAP_RMS;
    }
    pub(super) fn install(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() != 4 * 32 * N {
            return false;
        }
        let data: Vec<_> = bytes
            .chunks_exact(4)
            .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
            .collect();
        if data.iter().any(|v| !v.is_finite() || v.abs() > 1.) {
            return false;
        }
        // Measure once at load time, including banks saved by earlier builds.
        for (peak, tap) in self.peaks.iter_mut().zip(data.chunks_exact(N)) {
            *peak = tap.iter().fold(0f32, |a, x| a.max(x.abs()));
        }
        self.bank = data.into();
        self.level = 1.;
        self.sampled = true;
        true
    }
    fn trigger(&mut self) {
        if self.count == 0 {
            self.pace = 0.80 + 0.33 * self.rand();
            self.count = 6 + (self.rand() * 8.) as u32;
        }
        self.count -= 1;
        let accent = if self.count == 0 { 1.2 } else { 1. };
        let gain = self.level * accent * (0.58 + 0.43 * (self.rand() + self.rand()));
        let mut idx = (24. * self.rand()) as usize;
        if idx == self.prev_tap {
            idx = (idx + 13) % 24;
        }
        self.prev_tap = idx;
        // Scale the whole strike, not just its attack. Leave space for tails.
        let gain = if self.sampled {
            gain.clamp(0.80, 1.19)
                .min(0.245 / self.peaks[idx].max(0.001))
        } else {
            gain
        };
        let main = Voice {
            base: idx * N,
            wait: 0,
            pos: 0.,
            rate: 0.983 + 0.034 * self.rand(),
            gain,
        };
        let release_idx = 24 + (8. * self.rand()) as usize;
        let release = Voice {
            base: release_idx * N,
            wait: 1270 + (self.rand() * 2600.) as u32,
            pos: 0.,
            rate: 0.976 + 0.048 * self.rand(),
            gain: if self.rand() < 0.77 {
                let tail = gain * (0.14 + 0.26 * self.rand());
                if self.sampled {
                    tail.min(0.055 / self.peaks[release_idx].max(0.001))
                } else {
                    tail
                }
            } else {
                0.
            },
        };
        self.voices[self.slot] = main;
        self.voices[self.slot + 1] = release;
        self.slot = (self.slot + 2) % self.voices.len();
        let mut step = self.pace * (2000. + (self.rand() + self.rand()) * 2050.);
        if self.count == 0 && self.rand() < 0.40 {
            step += 1740. + 4600. * self.rand();
        }
        // All four pairs must finish before a slot is reused.
        self.timer = (step as u32).max(2180);
    }
    pub(super) fn boost_room(&self) -> f32 {
        // Use the existing envelope so a speech onset ducks both the quiet
        // base layer and any additional gain, without a block-boundary step.
        super::rise(self.duck, 0.18, 0.92)
    }
    pub(crate) fn sample(&mut self, active: bool, speech: bool) -> f32 {
        // Track speech through gaps so the first tap of a new burst is
        // already quiet. Keep this independent of the randomized tap clock.
        let target = if speech && self.sampled {
            0.11
        } else if speech {
            0.055
        } else {
            1.0
        };
        self.duck += (target - self.duck) * if speech { 0.003 } else { 0.00015 };
        if !active && self.fade == 0 {
            return 0.;
        }
        if active {
            if self.fade == 0 {
                self.timer = (self.rand() * 2700.) as u32;
            }
            if self.timer == 0 {
                self.trigger();
            }
            self.timer -= 1;
            self.fade = (self.fade + 1).min(FADE);
        } else {
            self.fade -= 1;
            if self.fade == 0 {
                let envelope = self.duck;
                self.reset();
                self.duck = envelope;
                return 0.;
            }
        }
        let bank = &self.bank;
        let x: f32 = self.voices.iter_mut().map(|v| v.render(bank)).sum();
        (x * self.duck * (self.fade as f32 / FADE as f32)).clamp(-0.45, 0.45)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hot_banks_preserve_attack_shape() {
        let mut t = Texture::seeded(7);
        let mut bank = vec![0u8; BANK_BYTES];
        for hit in bank.chunks_exact_mut(N * 4) {
            for (j, sample) in hit.chunks_exact_mut(4).enumerate().take(400) {
                sample.copy_from_slice(&(0.85 * (j as f32 * 0.09).sin()).to_le_bytes());
            }
        }
        assert!(t.install(&bank));
        t.trigger();
        assert!(t.voices[0].gain * 0.85 <= 0.246);
        let mut v = t.voices[0];
        v.rate = 1.;
        for j in 0..400 {
            let expected = t.bank[v.base + j] * v.gain;
            assert_eq!(v.render(&t.bank), expected);
        }
    }
    #[test]
    fn bounded_level() {
        let mut sum = 0.0_f64;
        let mut peak = 0.0_f32;
        let n = 48_000 * 120;
        let mut t = Texture::seeded(1357);
        for _ in 0..n {
            let v = t.sample(true, false);
            assert!(v.is_finite() && v.abs() < 0.1);
            peak = peak.max(v.abs());
            sum += f64::from(v).powi(2);
        }
        let db = 10. * (sum / n as f64).log10();
        eprintln!("Two-minute RMS {db:.2} dBFS, peak {peak:.5}");
        assert!((-57.0..-52.0).contains(&db));
    }
    #[test]
    fn speech_precedes_first_tap_and_survives_gaps() {
        let mut t = Texture::seeded(42);
        for _ in 0..4800 {
            assert_eq!(t.sample(false, true), 0.);
        }
        assert!(t.duck < 0.056);
        for _ in 0..4800 {
            t.sample(true, true);
        }
        for _ in 0..4800 {
            t.sample(false, true);
            assert!(t.duck < 0.056);
        }
        t.reset();
        assert_eq!(t.duck, 1.);
    }
    #[test]
    fn gate_and_reset() {
        let mut t = Texture::seeded(146);
        assert!((0..4800).all(|_| t.sample(false, false) == 0.));
        let mut first = [0f32; 9600];
        for v in &mut first {
            *v = t.sample(true, false);
        }
        assert!(first.iter().any(|v| v.abs() > 0.001));
        for _ in 0..FADE {
            t.sample(false, false);
        }
        assert!((0..4800).all(|_| t.sample(false, false) == 0.));
        assert!(first.iter().any(|&v| v != t.sample(true, false)));
        t.reset();
        assert!((0..4800).all(|_| t.sample(false, false) == 0.));
    }

    #[test]
    fn speech_ducking_smoothly_attenuates_the_same_sequence() {
        let mut plain = Texture::seeded(35);
        let mut voiced = Texture::seeded(35);
        let mut energy = [0.0; 2];
        for i in 0..96_000 {
            let a = plain.sample(true, false);
            let b = voiced.sample(true, true);
            if i >= 48_000 {
                energy[0] += a * a;
                energy[1] += b * b;
            }
        }
        let ratio = (energy[1] / energy[0]).sqrt();
        assert!((0.054..0.056).contains(&ratio));
    }
    #[test]
    fn calibration_changes_tonal_balance_and_survives_reset() {
        let warm = shape([1.8, 1.3, 1., 0.6, 0.5, 0.2, 0.1]);
        let bright = shape([0.5, 0.5, 0.5, 0.8, 1., 1.4, 1.5]);
        let treble = |b: &[f32]| b.windows(2).map(|w| (w[0] - w[1]).powi(2)).sum::<f32>();
        assert!(treble(&bright) > 3. * treble(&warm));
        let mut t = Texture::seeded(71);
        let level = 0.025;
        t.bank = Arc::clone(&warm);
        t.level = level * 0.48 / TAP_RMS;
        t.reset();
        assert!(Arc::ptr_eq(&warm, &t.bank));
        let n = 480_000;
        let energy: f32 = (0..n).map(|_| t.sample(true, false).powi(2)).sum();
        let ratio = (energy / n as f32).sqrt() / level;
        eprintln!("Personalized 10s RMS / reference = {ratio:.3}");
        assert!((0.48..0.59).contains(&ratio));
    }
}

pub(super) const BANK_BYTES: usize = 4 * 32 * N;
pub(super) fn valid_bank(data: &[u8]) -> bool {
    data.len() == BANK_BYTES
        && data
            .chunks_exact(4)
            .all(|x| f32::from_le_bytes(x.try_into().unwrap()).abs() <= 1.)
}
/// Opt-in only. Combine the onset of one isolated hit with another's decay.
/// Never store the recording, its event order, or any microphone speech take.
pub(super) fn recombine(keys: &[f32], voice_rms: f32) -> Option<Vec<u8>> {
    const LEN: usize = 3072;
    if keys.len() < 48000 || keys.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let rms = |a: &[f32]| (a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt();
    let level = (0.79 * rms(keys)).min(1.5 * voice_rms) * 1.35;
    if level < 1e-7 {
        return None;
    }
    let (mut prev, mut hp) = (0., 0.);
    let high: Vec<f32> = keys
        .iter()
        .map(|&x| {
            hp = 0.9883 * (hp + x - prev);
            prev = x;
            hp
        })
        .collect();
    let e: Vec<_> = high.chunks_exact(96).map(rms).collect();
    let mut rank = e.clone();
    rank.sort_by(f32::total_cmp);
    // Do not raise near-silence to the level of a key strike.
    let threshold = (rank[rank.len() * 3 / 4] * 0.45).max(rank[rank.len() * 98 / 100] * 0.12);
    let mut peaks: Vec<_> = (5..e.len() - 32)
        .filter(|&i| e[i] > threshold && e[i] > e[i - 1] && e[i] >= e[i + 1])
        .collect();
    peaks.sort_by(|&a, &b| e[b].total_cmp(&e[a]));
    let mut selected = Vec::new();
    for i in peaks {
        if selected.iter().all(|&j| i.abs_diff(j) >= 32) {
            selected.push(i);
        }
    }
    if selected.len() < 10 {
        return None;
    }
    let units: Vec<_> = selected
        .into_iter()
        .map(|i| {
            let start = i * 96 - 480;
            let mut u = high[start..start + LEN].to_vec();
            for (j, x) in u.iter_mut().enumerate() {
                let t = (j as f32 / 300.).min((LEN - 1 - j) as f32 / 1320.).min(1.);
                *x *= (std::f32::consts::FRAC_PI_2 * t).sin().powi(2);
            }
            let amp = rms(&u).max(1e-9);
            for x in &mut u {
                *x /= amp;
            }
            u
        })
        .collect();
    let mut rng = Texture::new();
    let mut out = Vec::with_capacity(BANK_BYTES);
    for _ in 0..32 {
        let i = (rng.rand() * units.len() as f32) as usize;
        let j = (i + 1 + (rng.rand() * (units.len() - 1) as f32) as usize) % units.len();
        // Keep the leading transient intact. Fade into a quieter tail rather
        // than splicing two full-strength attacks together.
        let start = 950. + 230. * rng.rand();
        let mut z = [0.; N];
        for (n, x) in z[..LEN].iter_mut().enumerate() {
            let a = ((n as f32 - start) / 690.).clamp(0., 1.) * std::f32::consts::FRAC_PI_2;
            *x = units[i][n] * a.cos() + 0.62 * units[j][n] * a.sin();
        }
        let gain = (level / rms(&z[..LEN]).max(1e-9))
            .min(0.85 / z.iter().fold(1e-8f32, |m, x| m.max(x.abs())));
        for x in z {
            out.extend_from_slice(&(x * gain).to_le_bytes());
        }
    }
    Some(out)
}
