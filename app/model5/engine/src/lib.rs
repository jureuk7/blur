//! Keyboard/speech estimator for 48 kHz mono. Two hops of fixed latency.
//! All state and plans are allocated before processing begins.
use rustfft::{num_complex::Complex32 as C, Fft, FftPlanner};
use std::sync::Arc;
mod bridge;
mod burst;
mod context;
mod continuity;
pub mod hybrid;
mod impact;
mod limiter;
pub mod overlap;
pub mod personal;
pub mod profile;
mod refiner;
mod separation;
mod spectral;
mod texture;
mod trajectory;
mod voice;
use personal::PersonalModel;
fn rise(x: f32, lo: f32, hi: f32) -> f32 {
    let v = ((x - lo) / (hi - lo)).clamp(0., 1.);
    v * v * (3. - 2. * v)
}

use texture::Texture;
const H: usize = 480;
const N: usize = H * 2;
pub const DELAY: usize = 2 * H;
const EDGES: [usize; 65] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 24, 26, 28, 30,
    32, 34, 36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 65, 70, 75, 80, 85, 90, 95, 100,
    105, 110, 115, 120, 135, 150, 165, 180, 195, 210, 225, 240, 280, 320, 380, 481,
];
fn read(it: &mut impl Iterator<Item = f32>, n: usize) -> Vec<f32> {
    let v: Vec<_> = it.take(n).collect();
    assert_eq!(v.len(), n);
    v
}
struct Layer {
    w: Vec<f32>,
    b: Vec<f32>,
}
impl Layer {
    fn load(iter: &mut impl Iterator<Item = f32>, inputs: usize, outputs: usize) -> Self {
        Self {
            w: read(iter, inputs * outputs),
            b: read(iter, outputs),
        }
    }
    fn run(&self, input: &[f32], output: &mut [f32], relu: bool) {
        for ((row, &b), y) in self
            .w
            .chunks_exact(input.len())
            .zip(self.b.iter())
            .zip(output)
        {
            let mut acc = [0f32; 8];
            for (a, x) in row.chunks_exact(8).zip(input.chunks_exact(8)) {
                for j in 0..8 {
                    acc[j] += a[j] * x[j];
                }
            }
            let v = b + acc.iter().sum::<f32>();
            *y = if relu { v.max(0.) } else { v };
        }
    }
}
pub struct Processor {
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    scratch: Vec<C>,
    win: [f32; N],
    bins: [C; N],
    powers: [f32; 64],
    mu: Vec<f32>,
    inv: Vec<f32>,
    enc: Layer,
    h1: Layer,
    h2: Layer,
    out: Layer,
    frame_count: u64,
    ctx: [f32; 560],
    prev: [f32; H],
    cur: [f32; H],
    tail: [f32; H],
    ready: [f32; H],
    at: usize,
    texture: Texture,
    burst: burst::Burst,
    impact: impact::Residual,
    scores: hybrid::Scores,
    context: context::Context,
    protect: voice::Speech,
    continuity: continuity::Continuity,
    replace: bool,
    mix: f32,
    tap_low: f32,
    tap_band: [f32; 4],
    tap_balance: f32,
    activity: u8,
    bed_activity: u8,
    last_power: f32,
    bed_attack: bool,
    bed_hold: u8,
    level: f32,
    hold: u16,
    model: Option<PersonalModel>,
    envelope: [f32; 32],
    presence: f32,
    speech_run: u8,
    speech_linger: u16,
    previous_mask: [f32; 64],
    voice_average: f32,
    voice_support: f32,
    trajectory: trajectory::Trajectory,
    limiter: limiter::Limiter,
    local_voice: f32,
    bridge: bridge::Bridge,
    spectral: spectral::Spectral,
    refiner: refiner::Refiner,
}
impl Processor {
    pub fn new(texture: bool) -> Self {
        let mut p = FftPlanner::<f32>::new();
        let fft = p.plan_fft_forward(N);
        let ifft = p.plan_fft_inverse(N);
        let s = fft
            .get_inplace_scratch_len()
            .max(ifft.get_inplace_scratch_len());
        let bytes = include_bytes!("../keyboard.bin");
        assert_eq!(&bytes[..8], b"RGKM01LE");
        let mut r = bytes[8..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
        let obj = Self {
            fft,
            ifft,
            scratch: vec![C::default(); s],
            win: std::array::from_fn(|i| {
                ((i as f32 + 0.5) * std::f32::consts::PI / (N as f32)).sin()
            }),
            bins: [C::default(); N],
            powers: [0.; 64],
            mu: read(&mut r, 64),
            inv: read(&mut r, 64),
            enc: Layer::load(&mut r, 64, 80),
            h1: Layer::load(&mut r, 560, 128),
            h2: Layer::load(&mut r, 128, 96),
            out: Layer::load(&mut r, 96, 64),
            frame_count: 0,
            ctx: [0.; 560],
            prev: [0.; H],
            cur: [0.; H],
            tail: [0.; H],
            ready: [0.; H],
            at: 0,
            texture: Texture::new(),
            burst: Default::default(),
            impact: Default::default(),
            scores: Default::default(),
            context: context::Context::new(),
            protect: voice::Speech::new(),
            continuity: continuity::Continuity::default(),
            replace: texture,
            tap_low: 0.,
            tap_band: [0.; 4],
            tap_balance: 0.,
            mix: if texture { 1. } else { 0.5 },
            activity: 0,
            bed_activity: 0,
            last_power: 0.,
            bed_attack: false,
            bed_hold: 0,
            level: 0.,
            hold: 0,
            model: None,
            envelope: [0.; 32],
            presence: 0.,
            speech_run: 0,
            speech_linger: 0,
            previous_mask: [0.; 64],
            voice_average: 0.,
            voice_support: 0.,
            trajectory: trajectory::Trajectory::new(),
            limiter: limiter::Limiter::new(),
            local_voice: 0.,
            bridge: bridge::Bridge::new(),
            spectral: spectral::Spectral::new(),
            refiner: refiner::Refiner::new(),
        };
        assert_eq!(r.next(), None);
        obj
    }
    /// Call only at stream creation, outside the audio callback.
    pub fn with_active_profile(texture: bool) -> Self {
        Self::with_model(texture, profile::active())
    }
    /// Build a processor from an explicit snapshot without reading the user's
    /// saved profile. A missing model always selects the base processor.
    pub fn with_model(texture: bool, model: Option<PersonalModel>) -> Self {
        let mut p = Self::new(texture);
        if let Some(m) = model {
            p.texture.personalize(&m);
            if !p.texture.sampled {
                let gains = m.gains();
                p.tap_balance = rise(gains[0], 1.2, 1.9) * (1. - rise(gains[4], 0.45, 1.));
            }
            p.model = Some(m);
        }
        p
    }
    pub fn uses_sampled_taps(&self) -> bool {
        self.texture.sampled
    }
    pub fn has_personal_profile(&self) -> bool {
        self.model.is_some()
    }
    pub fn reset(&mut self) {
        self.at = 0;
        self.frame_count = 0;
        self.ctx.fill(0.);
        self.prev.fill(0.);
        self.cur.fill(0.);
        self.tail.fill(0.);
        self.ready.fill(0.);
        self.bins.fill(C::default());
        self.powers.fill(0.);
        self.activity = 0;
        self.last_power = 0.;
        self.bed_attack = false;
        self.bed_activity = 0;
        self.bed_hold = 0;
        self.level = 0.;
        self.hold = 0;
        self.presence = 0.;
        self.speech_run = 0;
        self.envelope.fill(0.);
        self.speech_linger = 0;
        self.previous_mask.fill(0.);
        self.voice_average = 0.;
        self.voice_support = 0.;
        self.trajectory.reset();
        self.bridge = bridge::Bridge::new();
        self.spectral.reset();
        self.refiner.reset();
        self.limiter.reset();
        self.local_voice = 0.;
        self.context.reset();
        self.protect.reset();
        self.continuity = continuity::Continuity::default();
        self.texture.reset();
        self.burst.reset();
        self.impact = Default::default();
        self.scores = Default::default();
        self.tap_low = 0.;
        self.tap_band.fill(0.);
        self.mix = if self.replace { 1. } else { 0.5 };
    }
    // Both product modes play independently generated texture. Keep the active tail and slew changes to avoid a click.
    pub fn set_texture(&mut self, replace: bool) {
        self.replace = replace;
    }
    #[inline]
    fn texture_sample(&mut self) -> f32 {
        let target = if self.replace { 1. } else { 0.5 };
        self.mix += (target - self.mix).clamp(-1. / 960., 1. / 960.);
        let recovered = !self.texture.sampled && self.bed_hold > 0 && self.mix > 0.5;
        let speech = self.speech_linger > 0 && !recovered;
        let active = if self.texture.sampled {
            self.bed_hold > 0
        } else {
            self.hold > 0 || recovered
        };
        let tap = self.texture.sample(active, speech);
        // Quiet microphones need no extra boost. Only recover texture level
        // on loud keyboards, and release the boost during speech.
        let room = self.texture.boost_room();
        let scale = if self.texture.sampled {
            1.
        } else if self.model.is_some() {
            1. + 0.35 * room
        } else {
            self.level * (1. + 1.7 * room * rise(self.level, 0.55, 1.55))
        };
        // Keep headroom for the sum and leave the speech stem untouched.
        let limit = (0.985 - self.ready[self.at].abs()).clamp(0., 0.36);
        let layer = tap * scale;
        // A short high shelf on generated taps only. Never feed mic samples
        // into this path. Recombined profiles already carry their own attacks.
        self.tap_low += 0.26 * (layer - self.tap_low);
        let amount = (2. * self.mix - 1.) * room;
        // Bass-heavy legacy banks need midrange attack rather than extra hiss.
        // 48 kHz, order-2 Butterworth bandpass 1550–2700 Hz in two sections.
        let bright = layer + 0.48 * (layer - self.tap_low);
        let mut tap_color = bright;
        if self.tap_balance > 0. {
            let d = &mut self.tap_band;
            let a = 0.00511235 * bright + d[0];
            d[0] = 0.01022471 * bright + 1.7805434 * a + d[1];
            d[1] = 0.00511235 * bright - 0.8806200 * a;
            let mid = a + d[2];
            d[2] = -2. * a + 1.872001 * mid + d[3];
            d[3] = a - 0.91781783 * mid;
            if layer == 0. && d.iter().all(|s| s.abs() < 1e-12) {
                d.fill(0.);
            }
            tap_color += self.tap_balance * (-0.51 * bright + 0.22 * self.tap_low + 3.25 * mid);
        }
        let enhanced = if self.texture.sampled || layer == 0. {
            layer
        } else {
            let gain = if self.model.is_some() { 1.65 } else { 1.55 };
            layer + amount * (gain * tap_color - layer)
        };
        if self.model.is_none() {
            return enhanced.clamp(-limit.min(0.18), limit.min(0.18)) * self.mix;
        }
        // A continuous knee catches overlapping tails without a flat top.
        let knee = limit * 0.5;
        let excess = enhanced.abs() - knee;
        if excess <= 0. {
            enhanced * self.mix
        } else {
            enhanced.signum() * (knee + knee * excess / (knee + excess)) * self.mix
        }
    }
    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        self.process_split(x).0
    }

    /// The second channel is the retained mic before adding synthetic taps.
    /// Both outputs have DELAY samples of latency and share the same DSP state.
    #[inline]
    pub fn process_split(&mut self, x: f32) -> (f32, f32) {
        let retained = self.ready[self.at];
        let mut y = retained;
        if self.frame_count >= 2 {
            y += self.texture_sample();
        }
        self.cur[self.at] = if x.is_finite() { x.clamp(-4., 4.) } else { 0. };
        self.at += 1;
        if self.at == H {
            self.at = 0;
            self.hop();
        }
        (y.clamp(-1., 1.), retained)
    }
    fn update_sampled_activity(&mut self, n: u64, evidence: bool) {
        // A local spectral match alone can be steady room noise. Require
        // energy relative to enrollment and corroboration across a block.
        // Keep the separator's hold independent of replacement playback.
        let floor = self.model.as_ref().map_or(0., |m| m.voice_rms * 0.13);
        let power = self.cur.iter().map(|x| x * x).sum::<f32>();
        self.bed_hold = self.bed_hold.saturating_sub(1);
        // A fading syllable can exceed the floor for several hops.
        // Require a rising edge to start a burst, never to time a tap.
        if power > H as f32 * floor.max(0.00025).powi(2) {
            self.bed_attack |= evidence && power > self.last_power * 1.5;
            self.bed_activity += u8::from(evidence);
        }
        self.last_power = power;
        if n % 10 == 9 {
            if self.bed_activity >= 3 && (self.bed_attack || self.bed_hold > 0) {
                self.bed_hold = 27;
            }
            self.bed_attack = false;
            self.bed_activity = 0;
        }
    }
    fn hop(&mut self) {
        let n = self.frame_count;
        self.frame_count += 1;

        let z = &mut self.bins;
        for i in 0..H {
            z[i] = C::new(self.prev[i] * self.win[i], 0.);
            z[i + H] = C::new(self.cur[i] * self.win[i + H], 0.);
        }
        self.prev.copy_from_slice(&self.cur);
        self.fft.process_with_scratch(z, &mut self.scratch);
        let mut f = [0.; 64];
        let mut logs = [0.; 64];
        for j in 0..64 {
            let b = &z[EDGES[j]..EDGES[j + 1]];
            let power = b.iter().map(|x| x.norm_sqr()).sum::<f32>() / (b.len() as f32);
            self.powers[j] = power;
            logs[j] = (power + 1e-8).ln();
            f[j] = (logs[j] - self.mu[j]) * self.inv[j];
        }
        self.ctx.copy_within(80.., 0);
        self.enc.run(&f, &mut self.ctx[480..], true);
        if n == 0 {
            for j in 0..6 {
                self.ctx.copy_within(480.., 80 * j);
            }
        }

        let mut a = [0.; 128];
        let mut b = [0.; 96];
        let mut q = [0.; 64];
        self.h1.run(&self.ctx, &mut a, true);
        self.h2.run(&a, &mut b, true);
        self.out.run(&b, &mut q, false);

        let aux = self.context.estimate(&logs);
        let guard = self.protect.estimate(&logs, &self.powers);
        let mut total = 1e-8;
        let mut speech = 0.;
        let mut discarded_hi = 0.;
        for j in 0..64 {
            // Fuse the two speech estimates before reconstructing the signal.
            let base = 1. / (1. + (-2. * q[j]).exp());
            let other = 1. / (1. + (-2. * aux[j]).exp());
            q[j] = (base * other).sqrt() * 0.62 + (base + other) * 0.19;
            let p = self.powers[j];
            total += p;
            speech += q[j] * p;
            if j >= 20 {
                discarded_hi += p * (1. - q[j]) * (EDGES[j + 1] - EDGES[j]) as f32;
            }
        }
        // Estimate background activity over short blocks. No input samples or
        // per-keystroke timing are used to choose replacement sounds.
        let unvoiced = self.continuity.update(&self.cur);
        // A speech score of the entire frame is particularly unreliable when a
        // short impact and a vowel coincide. Retain high-confidence frequency
        // bands and let the speech envelope decay over several hops.
        let mut voice = speech / total;
        self.scores = hybrid::Scores {
            keyboard: guard.keyboard,
            voice: guard.voice,
            unvoiced,
            ..Default::default()
        };
        let base_score = voice;
        let mut calibrated = None;
        if let Some(m) = self.model.as_ref() {
            let personal = separation::mask(&m.separation, &logs, &mut self.envelope);
            // Raising a band works as before. Only the calibrated estimator
            // may also lower one, and only where it finds under a third of
            // the band's power to be voice. KVPERS02 profiles never lower.
            let reject = if separation::calibrated(&m.separation) {
                calibrated = Some(personal);
                0.35
            } else {
                0.
            };
            let mut energy = 0.;
            for j in 0..64 {
                let support = personal[j];
                let base = q[j];
                let combine = support.sqrt() * rise(support, 0.12, 0.64);
                let lower = reject * (1. - rise(support, 0.06, 0.30));
                q[j] = base + (combine - base).max(0.) * 0.82 - (base - combine).max(0.) * lower;
                energy += q[j] * self.powers[j];
            }
            voice = energy / total;
        }
        let local = self.model.as_ref().map(|m| m.speech(&logs));
        let user_voice = local.map_or(0., |x| rise(x, 0.26, 0.74));
        let confidence = rise(voice, 0.30, 0.79) * (1. - 0.15 * unvoiced);
        let onset = (confidence + user_voice * 0.31 * rise(voice, 0.07, 0.36)).min(1.);
        self.presence = (self.presence * 0.959).max(onset);
        self.speech_linger = self.speech_linger.saturating_sub(1);
        if voice > 0.60 && total > 0.003 {
            self.speech_run = (self.speech_run + 1).min(6);
        } else {
            self.speech_run = self.speech_run.saturating_sub(2);
        }
        if self.speech_run >= 3 {
            self.speech_linger = 89;
        }
        self.hold = self.hold.saturating_sub(1);
        let mut evidence = discarded_hi > 0.016
            && voice < 0.67
            && user_voice < 0.93
            && guard.keyboard > 0.86
            && guard.voice < 0.7;
        // If the general model calls a keyboard "voice", the broadband
        // floor would otherwise bypass the local separator. Require both
        // local estimators to agree on a strong negative. Track voice
        // across hops to avoid a notch on every consonant.
        let mut keyboard_match = 0.;
        if let (Some(mask), Some(score)) = (calibrated, local) {
            let now = rise(score, 0.12, 0.62);
            self.local_voice = now.max(self.local_voice * 0.82);
            if self.local_voice < 1e-5 {
                self.local_voice = 0.;
            }
            let share = mask
                .iter()
                .zip(self.powers)
                .map(|(m, p)| m * p)
                .sum::<f32>()
                / total;
            let active = rise(total, 0.0001, 0.002);
            keyboard_match = active * (1. - self.local_voice) * (1. - rise(share, 0.18, 0.65));
            if keyboard_match > 0.80 && total > 0.03 {
                evidence = true;
                discarded_hi = discarded_hi.max(total * 0.25);
            }
        }
        // A mismatched older calibration can tag continuous typing as speech.
        // Accumulate independent evidence for the generated layer only. Do
        // not change hold, speech_linger or any gain in the retained mic.
        if self.texture.sampled {
            self.update_sampled_activity(n, evidence);
        } else if self.model.is_some() {
            self.bed_hold = self.bed_hold.saturating_sub(1);
            if guard.voice > 0.82 {
                self.bed_hold = 0;
                self.bed_activity = 0;
            } else if total > 2.
                && discarded_hi > 0.08
                && guard.keyboard > 0.97
                && guard.voice < 0.42
            {
                self.bed_activity += 1;
            }
            if n % 10 == 9 {
                if self.bed_activity >= 4 {
                    self.bed_hold = 23;
                }
                self.bed_activity = 0;
            }
        }
        if evidence {
            self.activity += 1;
            let loudness = (discarded_hi * 0.52).sqrt().clamp(0.04, 1.8);
            self.level += 0.04 * (loudness - self.level);
        }
        if n % 10 == 9 {
            if self.activity >= 3 {
                self.hold = 27;
            }
            self.activity = 0;
        }
        // A soft per-band mask avoids repeatedly cutting an entire syllable to
        // silence. Lowering one band's gain never gates all neighboring bands.
        let strength = (self.presence + 0.22 * user_voice).min(1.);
        // Follow sustained speech to carry quiet consonants through short gaps.
        // The ramp is centered on p99 of the speech EMA in keyboard-only training
        // blocks. It opens immediately on agreement and fades over 12 hops.
        let present = rise(guard.voice, 0.36, 0.94);
        self.voice_average += 0.15 * (present - self.voice_average);
        let joint = rise(base_score, 0.49, 0.92) * present;
        let sustained = rise(self.voice_average, 0.25, 0.60).max(joint);
        self.voice_support = sustained.max(self.voice_support - 1. / 12.);
        let support = self.voice_support * rise(guard.voice, 0.20, 0.80);
        let overlap = rise(guard.keyboard, 0.72, 0.99) * support;
        // With little evidence of typing, keep a broadband floor so a soft
        // vowel or an unvoiced ending need not pass 64 separate thresholds.
        let speech_only =
            0.998 * rise(guard.voice, 0.2, 0.86) * (1. - rise(guard.keyboard, 0.06, 0.61));
        let clear = rise(guard.voice, 0.5, 0.85) * (1. - rise(guard.keyboard, 0.3, 0.85));
        let voice_floor = speech_only.max(clear);
        let typing = rise(guard.keyboard, 0.70, 0.98) * rise(self.voice_average, 0.26, 0.72);
        let transient = rise(guard.keyboard, 0.7, 0.97) * rise(support, 0.10, 0.97);
        let key_only = rise(guard.keyboard, 0.80, 0.995) * (1. - present);
        let weak = rise(guard.keyboard, 0.72, 0.97) * (1. - rise(self.voice_average, 0.22, 0.58));
        let isolated = key_only.max(weak * (1. - joint));
        let mut gains = [0.; 64];
        for j in 0usize..64 {
            let neighbor = (q[j.saturating_sub(1)] + q[(j + 1).min(63)]) * 0.5;
            let p = 0.80 * q[j] + 0.20 * neighbor;
            let likelihood = rise(p, 0.02, 0.70);
            let envelope = rise(strength, 0.015, 0.43);
            let band = p.powf(1.55 - 1.07 * strength) * (0.45 + 0.55 * likelihood);
            let gate = 0.0008 + 0.9992 * envelope;
            let carried = if self.model.is_some() {
                0.48 * rise(p, 0.26, 0.92)
            } else {
                0.0
            };
            // Keep softer parts of a phoneme audible while the higher-confidence
            // voice evidence fades. Do not raise the gain on isolated impacts.
            let voice_now = self.speech_linger > 0;
            let voiced_band = if voice_now {
                rise(strength, 0.025, 0.51)
            } else {
                rise(strength, 0.11, 0.77)
            };
            let floor = voiced_band * rise(p, 0.03, 0.38);
            let preserve = (p + (1. - p) * floor * 0.095).sqrt();
            let speech = (band * gate.max(carried)).max(preserve * floor);
            let quiet = rise(base_score, 0.42, 0.74).max(rise(strength, 0.27, 0.59));
            // When there is no sustained voice, restrict the first two hops to
            // strongly voiced bands. This avoids opening on a single impact.
            let quiet = if voice_now {
                quiet.max(0.94)
            } else {
                quiet * rise(base_score.max(0.90 * voice), 0.51, 0.84)
            };
            let mask = speech * (0.007 + 0.993 * quiet);
            let prev = self.previous_mask[j];
            let t = if mask > prev { 0.93 } else { 0.57 };
            let g = (prev + t * (mask - prev)).min(mask + 0.095 * strength);
            self.previous_mask[j] = g;
            // Mild makeup on partially attenuated bands during overlap, without
            // opening a band that the source model has already rejected.
            let g = if voice_now && self.hold > 0 {
                let lift = 1. + 0.07 * rise(strength, 0.12, 0.56) * (1. - rise(voice, 0.50, 0.98));
                (g * lift).min(1.)
            } else {
                g
            };
            // Blend the speech estimate with the base mask only where there
            // is support. Do not extrapolate the 16 kHz model above 7.5 kHz.
            let w = if j < 54 { guard.bands[j] } else { p };
            let safer = if j < 54 {
                g - (g - w).max(0.) * 0.65 * overlap
            } else {
                g
            };
            let restore = w.powf(0.85);
            let direct = (safer + support * (restore - safer).max(0.)).max(voice_floor);
            // Lift soft, supported bands while leaving rejected bands closed.
            let light = direct + 0.36 * typing * rise(direct, 0.16, 0.78) * (1. - direct);
            let impact = transient * (1. - rise(w, 0.06, 0.33));
            gains[j] = light * (1. - isolated * 0.5) * (1. - 0.4 * impact);
        }
        // The gates above are instantaneous and compound. Let supported speech
        // bands follow their own trajectory through collapsed frame flags.
        // This only raises gains and is inactive without a speech anchor.
        let cues = trajectory::Cues {
            voice: guard.voice,
            keyboard: guard.keyboard,
            joint,
        };
        self.trajectory
            .refine(&cues, &q, &guard.bands, &self.powers, &mut gains);
        // Second pass: rebuild each band's speech amplitude from its energy and the
        // estimated voice power fraction, then cut only where both models agree.
        {
            // Voice power fraction per band. The guard is trained on this quantity,
            // so it leads; above its 7.5 kHz range only the estimator is available.
            let frac = |j: usize| -> f32 {
                if j < 54 {
                    (0.7 * guard.bands[j] + 0.3 * q[j]).clamp(0., 1.)
                } else {
                    q[j].clamp(0., 1.)
                }
            };
            // Onset evidence that does not wait for the slow voice average: the
            // contraharmonic mean over 100 Hz - 3 kHz is high when a few bands are
            // confidently voiced, and low on the uniformly weak key-only frames.
            let (mut hi, mut lo) = (0f32, 1e-6f32);
            for &s in &guard.bands[2..40] {
                hi += s * s;
                lo += s;
            }
            let onset = rise(hi / lo, 0.34, 0.70) * rise(guard.voice, 0.18, 0.55);
            // Sustained support or a confident onset admits lifting. Keyboard-only
            // frames stay vetoed unless the onset evidence is strong.
            // A single impact can give a few high local posteriors. Require
            // recent speech before these can override the original gain.
            let sustained = rise(self.voice_average, 0.20, 0.55);
            let admit = sustained * support.max(0.8 * onset) * (1. - key_only * (1. - onset));
            // Cutting needs typing evidence and backs off on clean speech.
            let key = rise(guard.keyboard, 0.60, 0.95) * (1. - 0.6 * rise(base_score, 0.72, 0.95));
            // The top guard bands (6 - 7.5 kHz) act as a second opinion for the
            // highs. They can veto a cut there but never drive a lift.
            let air = guard.bands[48..54].iter().sum::<f32>() / 6.;
            let mut cut = [1f32; 64];
            for j in 0usize..64 {
                let (l, r) = (j.saturating_sub(1), (j + 1).min(63));
                let f = frac(j);
                // Voice fraction of the energy pooled with both neighbors. A valley
                // between speech bands is raised halfway toward the pooled value. A
                // loud key band dominates its own pool, so it is never raised.
                let (pc, pl, pr) = (self.powers[j], self.powers[l], self.powers[r]);
                let pooled =
                    (2. * f * pc + frac(l) * pl + frac(r) * pr) / (2. * pc + pl + pr + 1e-20);
                let v = f + 0.5 * (pooled - f).max(0.);
                // Energy-preserving amplitude: |S| = sqrt(v * P), so the gain is
                // sqrt(v). This is below 1 whenever keys share the band, and it is
                // applied only where the band itself shows voice.
                let conf = rise(v, 0.12, 0.45) * if j < 54 { 1. } else { 0.6 };
                let g = gains[j];
                gains[j] = g + admit * conf * (v.sqrt() - g).max(0.);
                // Key-dominant only when both opinions put voice power under about 8%.
                // The cut is at most 8 dB.
                let second = if j < 54 { q[j] } else { air };
                let agree = key * (1. - rise(v, 0.06, 0.28)) * (1. - rise(second, 0.08, 0.32));
                cut[j] = 1. - 0.6 * agree;
            }
            // Above 2.2 kHz consonants are broadband. Isolated notches and ridges in
            // the mask are what sound metallic, so bound each band by its neighbors:
            // no notch more than 6 dB under both, no ridge more than 6 dB over both.
            // Fully open clean speech is unchanged.
            let raw = gains;
            for j in 32usize..64 {
                let (l, r) = (raw[j - 1], raw[(j + 1).min(63)]);
                gains[j] = raw[j].max(0.5 * admit * l.min(r)).min(2. * l.max(r) + 0.05);
            }
            for j in 0usize..64 {
                gains[j] = (gains[j] * cut[j]).clamp(0., 1.);
            }
        }
        // Additional rejection is safe only with measured keyboard and
        // speech examples. Applying it unconditionally clipped quiet speech
        // in the multilingual comparison, even when the voice was dominant.
        if let Some(mask) = calibrated {
            // During clear typing, high mixture energy alone is not evidence
            // for opening a band. Reduce residual transients where the speech
            // model sees little voice power. Leave the surrounding vowel intact.
            let typing = rise(guard.keyboard, 0.55, 0.94);
            let gap = 1. - rise(self.voice_average.max(joint), 0.16, 0.62);
            for (j, g) in gains.iter_mut().enumerate() {
                let w = if j < 54 { guard.bands[j] } else { q[j] };
                let amount = typing * ((1. - rise(w, 0.06, 0.65)) * 0.25 + gap * 0.36);
                *g *= 1. - amount * (1. - 0.76 * rise(q[j], 0.36, 0.93));
            }

            for (g, p) in gains.iter_mut().zip(mask) {
                *g *= 1. - 0.95 * keyboard_match * (1. - rise(p, 0.045, 0.52));
            }
        }
        self.bridge.refine(
            &guard,
            base_score,
            self.voice_average,
            &self.powers,
            &self.bins,
            &mut gains,
        );
        self.spectral.refine(
            &guard,
            base_score,
            self.voice_average,
            &logs,
            &self.powers,
            &self.bins,
            &q,
            &mut gains,
        );
        self.refiner.apply(
            &guard,
            base_score,
            self.voice_average,
            &self.powers,
            &logs,
            &q,
            &mut gains,
        );
        // A broadband speech floor can reopen the hiss of a simultaneous
        // key impact. Taper only weakly supported upper bands during typing.
        let activity = rise(guard.keyboard, 0.55, 0.94);
        for j in 48..64 {
            let ramp = rise(EDGES[j] as f32, 100., 160.);
            let speech = if j < 54 {
                q[j].max(guard.bands[j])
            } else {
                q[j]
            };
            gains[j] *= 1. - 0.72 * activity * ramp * (1. - rise(speech, 0.12, 0.72));
        }
        let buf = &mut self.bins;
        for j in 0usize..64 {
            let g = gains[j];
            for k in EDGES[j]..EDGES[j + 1] {
                buf[k] *= g;
                if k > 0 && k < H {
                    buf[N - k] *= g;
                }
            }
        }
        self.ifft.process_with_scratch(buf, &mut self.scratch);
        for i in 0..H {
            self.ready[i] = if n < 1 {
                0.
            } else {
                self.tail[i] + buf[i].re * self.win[i] / N as f32
            };
            self.tail[i] = buf[i + H].re * self.win[i + H] / N as f32;
        }
        self.limiter.process(&mut self.ready, &self.tail);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduce_keeps_an_independent_quieter_texture() {
        let mut a = Processor::new(true);
        let mut b = Processor::new(false);
        a.texture = Texture::seeded(1234);
        b.texture = Texture::seeded(1234);
        a.hold = 1;
        b.hold = 1;
        a.level = 1.;
        b.level = 1.;
        let mut energy = 0.;
        let mut boosted = 0.;
        let mut reference = Texture::seeded(1234);
        for _ in 0..48000 {
            let loud = a.texture_sample();
            let quiet = b.texture_sample();
            let raw = reference.sample(true, false);
            assert_eq!(
                quiet,
                (raw * (1. + 1.7 * rise(1., 0.55, 1.55))).clamp(-0.18, 0.18) * 0.5
            );
            boosted += loud * loud;
            energy += quiet * quiet;
        }
        assert!(energy > 0.01);
        assert!(boosted > 8. * energy && boosted < 24. * energy);
        b.set_texture(true);
        for _ in 0..481 {
            b.texture_sample();
        }
        assert_eq!(b.mix, 1.);
        b.set_texture(false);
        b.reset();
        assert_eq!(b.mix, 0.5);
        for _ in 0..4800 {
            assert_eq!(b.texture_sample(), 0.);
        }
    }
    #[test]
    fn recovered_layer_is_replace_only_and_resets() {
        for replace in [true, false] {
            let mut p = Processor::new(replace);
            p.texture = Texture::seeded(53);
            p.level = 1.;
            p.speech_linger = 89;
            p.bed_hold = 23;
            p.tap_balance = 1.;
            let peak = (0..12000)
                .map(|_| p.texture_sample().abs())
                .fold(0f32, f32::max);
            assert_eq!(peak > 0., replace);
            p.reset();
            assert_eq!(p.bed_hold, 0);
            assert_eq!(p.tap_low, 0.);
        }
    }
    #[test]
    fn sampled_activity_rejects_room_noise_and_fading_syllables() {
        let mut p = Processor::new(true);
        for n in 0..30 {
            let rms = match n {
                0..=9 => 0.0001,
                10..=19 => 0.02,
                _ => 0.02 * 0.8f32.powi(n as i32 - 19),
            };
            p.cur.fill(rms);
            p.update_sampled_activity(n, !(10..20).contains(&n));
        }
        assert_eq!(p.bed_hold, 0);
        for n in 30..40 {
            p.cur.fill(0.01);
            p.update_sampled_activity(n, true);
        }
        assert_eq!(p.bed_hold, 27);
        p.reset();
        assert_eq!(p.last_power, 0.);
        assert!(!p.bed_attack);
        assert_eq!(p.bed_hold, 0);
    }
    #[test]
    fn sampled_taps_require_independent_activity_and_duck_during_speech() {
        let energy = |active, speaking| {
            let mut p = Processor::new(true);
            p.texture = Texture::seeded(19);
            p.texture.sampled = true;
            p.speech_linger = if speaking { 89 } else { 0 };
            p.hold = 27;
            p.bed_hold = if active { 27 } else { 0 };
            (0..12000).map(|_| p.texture_sample().powi(2)).sum::<f32>()
        };
        assert_eq!(energy(false, false), 0.);
        let quiet = energy(true, true);
        assert!(quiet > 0. && quiet < 0.05 * energy(true, false));
    }
    #[test]
    fn silence() {
        let mut p = Processor::new(true);
        for _ in 0..48000 {
            assert_eq!(p.process_sample(0.), 0.);
        }
    }
    #[test]
    fn reset_clears_output() {
        let mut p = Processor::new(true);
        for i in 0..40001 {
            p.process_sample((i as f32 * 0.2).sin());
        }
        p.reset();
        for _ in 0..55000 {
            assert_eq!(p.process_sample(f32::NAN), 0.);
        }
    }
    #[test]
    fn reset_clears_all_estimators_and_periodicity() {
        let mut a = Processor::new(false);
        let mut b = Processor::new(false);
        for i in 0..19137 {
            a.process_sample((i as f32 * 0.1).cos());
        }
        a.reset();
        for i in 0..48000 {
            let x = 0.08 * (0.021 * i as f32).sin();
            assert_eq!(a.process_sample(x), b.process_sample(x));
        }
    }
    #[test]
    fn latency() {
        assert_eq!(DELAY, 960);
        let mut p = Processor::new(false);
        for i in 0..DELAY {
            assert_eq!(p.process_sample((i as f32 * 0.025).cos() * 0.05), 0.);
        }
        assert!((0..480).any(|_| p.process_sample(0.).abs() > 0.001));
    }
    #[test]
    fn loud_impacts_over_a_tone_stay_bounded_and_reset_cleanly() {
        let signal = |i: usize| {
            let tone = 0.05 * (i as f32 * 0.026).sin() + 0.03 * (i as f32 * 0.052).sin();
            let click = if i % 7200 < 96 {
                3.5 * if i % 2 == 0 { 1. } else { -1. }
            } else {
                0.
            };
            tone + click
        };
        let mut a = Processor::new(false);
        let mut b = Processor::new(false);
        for i in 0..48000 {
            let y = a.process_sample(signal(i));
            assert!(y.is_finite() && y.abs() <= 1.);
        }
        a.reset();
        for i in 0..24000 {
            assert_eq!(a.process_sample(signal(i)), b.process_sample(signal(i)));
        }
    }
}
