//! A local, band-specific Wiener mask: the share of each band's power that
//! belongs to the calibrated voice rather than the calibrated keyboard.
//!
//! Training overlaps excerpts of the two calibration clips at sampled levels
//! and keeps regression weights only. No spectra, samples or keystroke events
//! leave `fit`. Inference is causal, allocation-free and uses the current
//! 20 ms spectrum plus 32 floats of aggregate state over recent 10 ms hops.
//!
//! Two weight layouts are understood and told apart by length:
//! * `LEGACY_SIZE` (KVPERS02): one logistic regression per band.
//! * `SIZE` (KVPERS03): a shared tanh layer over spectral shape, recent
//!   context and per-band temporal change, plus three band-local terms.
use super::EDGES;

/// Value of an empty band: `ln(1e-8)`, the floor added by the caller.
const SILENCE: f32 = -18.42;
const FLOOR: f32 = 1e-8;

// ---------------------------------------------------------------------------
// KVPERS02. Kept bit-for-bit so stored profiles behave exactly as before.
// ---------------------------------------------------------------------------
const LEGACY_D: usize = 96;
pub(super) const LEGACY_SIZE: usize = 64 * LEGACY_D;

fn legacy_features(logs: &[f32; 64], history: &mut [f32; 32]) -> [f32; LEGACY_D] {
    let mut x = [0.; LEGACY_D];
    let peak = logs[2..58]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.;
    for j in 0..60 {
        x[j] = ((logs[j] - peak) * 0.36).clamp(-4.2, 0.6);
        sum += x[j];
    }
    let mean = sum / 60.;
    for v in &mut x[..60] {
        *v -= mean;
    }
    x[63] = 1.;
    for j in 0..30 {
        let a = (x[2 * j] + x[2 * j + 1]) * 0.5;
        x[64 + j] = history[j];
        history[j] += 0.30 * (a - history[j]);
    }
    x
}

fn legacy_estimate(weights: &[f32], x: &[f32; LEGACY_D]) -> [f32; 64] {
    let mut out = [0.; 64];
    for (y, w) in out.iter_mut().zip(weights.chunks_exact(LEGACY_D)) {
        *y = sigmoid(dot(w, x));
    }
    out
}

// ---------------------------------------------------------------------------
// KVPERS03 layout.
// ---------------------------------------------------------------------------
/// Feature vector: 60 shape, 30 context, 30 change, 7 summaries, 1 constant.
const F: usize = 128;
const CTX: usize = 60;
const FLUX: usize = 90;
const LOUD: usize = 120;
const ONSET: usize = 121;
const DECAY: usize = 122;
const PEAKY: usize = 123;
const PEAKY_CTX: usize = 124;
const CONTRAST: usize = 125;
const BIAS: usize = 127;
/// State: 30 smoothed log powers of band pairs, a slow level, a primed flag.
const LEVEL: usize = 30;
const PRIMED: usize = 31;

const HID: usize = 40;
/// Per output band: `HID` hidden weights, bias, then shape/context/change.
const ROW: usize = HID + 4;
const W1: usize = HID * F;
pub(super) const SIZE: usize = W1 + 64 * ROW;

/// True for weights fitted against noise-compensated targets. Only these are
/// trusted to lower a band below the base estimate.
pub(super) fn calibrated(weights: &[f32]) -> bool {
    weights.len() == SIZE
}

/// Voice share of each band's power, 0 to 1. `state` belongs to one stream
/// and must be zeroed on reset. Unknown weight layouts fail closed.
pub(super) fn mask(weights: &[f32], logs: &[f32; 64], state: &mut [f32; 32]) -> [f32; 64] {
    match weights.len() {
        SIZE => {
            let x = features(logs, state);
            forward(weights, &x, &mut [0.; HID])
        }
        LEGACY_SIZE => legacy_estimate(weights, &legacy_features(logs, state)),
        _ => [0.; 64],
    }
}

fn sigmoid(z: f32) -> f32 {
    1. / (1. + (-z).exp())
}

/// Both lengths must be a multiple of eight. Eight partial sums let the
/// compiler vectorize without reordering a single running sum.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += a[i] * b[i];
        }
    }
    acc.iter().sum()
}

/// Log levels to a level-invariant envelope, in place: 50 dB below `peak`
/// and lower is clamped, then the mean is removed. Returns that mean, which
/// is low for peaky (voiced) spectra and near zero for flat ones.
fn shape(v: &mut [f32], peak: f32) -> f32 {
    let mut sum = 0.;
    for a in v.iter_mut() {
        *a = ((*a - peak) * 0.36).clamp(-4.2, 0.6);
        sum += *a;
    }
    let mean = sum / v.len() as f32;
    for a in v.iter_mut() {
        *a -= mean;
    }
    mean
}

/// Every feature is a difference of log levels, so input gain cancels. The
/// change features compare each band pair with its own smoothed past: a key
/// strike rises in all bands within one hop, speech does not.
fn features(logs: &[f32; 64], state: &mut [f32; 32]) -> [f32; F] {
    let mut x = [0.; F];
    if !state.iter().all(|v| v.is_finite()) {
        state.fill(0.);
    }
    // Bands 60.. depend on codec settings and stay out of the model input.
    let mut level = [0f32; 60];
    for (l, &v) in level.iter_mut().zip(logs) {
        *l = if v.is_finite() {
            v.clamp(-30., 30.)
        } else {
            SILENCE
        };
    }
    let peak = level[2..58]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let mut pair = [0f32; 30];
    for (i, p) in pair.iter_mut().enumerate() {
        *p = 0.5 * (level[2 * i] + level[2 * i + 1]);
    }
    if state[PRIMED] == 0. {
        state[..30].copy_from_slice(&pair);
        state[LEVEL] = peak;
        state[PRIMED] = 1.;
    }

    x[..CTX].copy_from_slice(&level);
    let mean = shape(&mut x[..CTX], peak);
    x[PEAKY] = 0.5 * mean + 1.;
    for (i, span) in [2..19, 20..38].into_iter().enumerate() {
        let n = span.len() as f32;
        let ripple: f32 = span.map(|j| (x[j] - x[j + 1]).abs()).sum();
        x[CONTRAST + i] = ((ripple / n - 0.5) * 2.).clamp(-3., 3.);
    }

    let past = state[1..29]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    x[CTX..FLUX].copy_from_slice(&state[..30]);
    let mean = shape(&mut x[CTX..FLUX], past);
    x[PEAKY_CTX] = 0.5 * mean + 1.;

    let (mut rise, mut fall) = (0f32, 0f32);
    for i in 0..30 {
        let change = pair[i] - state[i];
        x[FLUX + i] = (change * 0.36).clamp(-3., 3.);
        rise += change.max(0.);
        fall += change.min(0.);
        state[i] += 0.30 * change;
    }
    x[ONSET] = (rise * (0.5 / 30.)).min(3.);
    x[DECAY] = (fall * (0.5 / 30.)).max(-3.);
    x[LOUD] = ((peak - state[LEVEL]) * 0.25).clamp(-3., 3.);
    state[LEVEL] += 0.10 * (peak - state[LEVEL]);
    x[BIAS] = 1.;
    x
}

/// `h` receives the hidden activations, which training reuses.
fn forward(w: &[f32], x: &[f32; F], h: &mut [f32; HID]) -> [f32; 64] {
    let (hidden, out) = w.split_at(W1);
    for (unit, row) in h.iter_mut().zip(hidden.chunks_exact(F)) {
        *unit = dot(row, x).tanh();
    }
    let mut y = [0.; 64];
    for (j, (y, row)) in y.iter_mut().zip(out.chunks_exact(ROW)).enumerate() {
        let mut z = dot(&row[..HID], &h[..]) + row[HID];
        if j < CTX {
            let pair = j / 2;
            z += row[HID + 1] * x[j] + row[HID + 2] * x[CTX + pair] + row[HID + 3] * x[FLUX + pair];
        }
        let p = sigmoid(z);
        *y = if p.is_finite() { p } else { 0. };
    }
    y
}

// ---------------------------------------------------------------------------
// Training.
// ---------------------------------------------------------------------------
/// Frames per synthetic excerpt; the first `WARM` only settle the state.
const SPAN: usize = 40;
const WARM: usize = 8;
const USED: usize = SPAN - WARM;
const BATCH: usize = 4;
const BLOCKS: usize = 560;
const STEPS: usize = BLOCKS * USED / BATCH;
const RATE: f32 = 3e-3;
const WEIGHT_DECAY: f32 = 0.01;

struct Lcg(u32);

impl Lcg {
    fn draw(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 >> 8
    }
    fn below(&mut self, n: usize) -> usize {
        self.draw() as usize % n
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.draw() % 4096) as f32 / 4096.
    }
}

/// Weights that map every input to "no voice".
fn closed() -> Vec<f32> {
    let mut w = vec![0.; SIZE];
    for row in w[W1..].chunks_exact_mut(ROW) {
        row[HID] = -8.;
    }
    w
}

/// Frame power: band means weighted by the number of bins in each band.
fn total(frame: &[f32; 64]) -> f32 {
    frame
        .iter()
        .zip(EDGES.windows(2))
        .map(|(p, e)| p * (e[1] - e[0]) as f32)
        .sum()
}

fn ascending(levels: &[f32]) -> Vec<f32> {
    let mut sorted = levels.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    sorted
}

/// Mean of the loudest `1 / part` of an ascending list.
fn loud(sorted: &[f32], part: usize) -> f32 {
    let n = (sorted.len() / part).max(1);
    sorted[sorted.len() - n..].iter().sum::<f32>() / n as f32
}

/// Room noise under the voice clip: the band means of its quietest tenth.
/// A clip without pauses has no such frames, so the estimate is capped
/// 20 dB below the band's average and continuous speech is left intact.
fn noise_floor(v: &[[f32; 64]], levels: &[f32], gate: f32) -> [f32; 64] {
    let (mut quiet, mut all) = ([0f32; 64], [0f32; 64]);
    let mut n = 0f32;
    for (frame, &level) in v.iter().zip(levels) {
        let rest = level <= gate;
        n += rest as u8 as f32;
        for j in 0..64 {
            all[j] += frame[j];
            if rest {
                quiet[j] += frame[j];
            }
        }
    }
    std::array::from_fn(|j| (quiet[j] / n.max(1.)).min(0.01 * all[j] / v.len() as f32))
}

/// Adds the gradient of the weighted cross-entropy between `y` and `target`.
fn backward(
    w: &[f32],
    x: &[f32; F],
    h: &[f32; HID],
    y: &[f32; 64],
    target: &[f32; 64],
    weight: f32,
    grad: &mut [f32],
) {
    let (hidden, out) = grad.split_at_mut(W1);
    let mut dh = [0f32; HID];
    for (j, (g, row)) in out
        .chunks_exact_mut(ROW)
        .zip(w[W1..].chunks_exact(ROW))
        .enumerate()
    {
        let dz = weight * (y[j] - target[j]);
        for m in 0..HID {
            g[m] += dz * h[m];
            dh[m] += dz * row[m];
        }
        g[HID] += dz;
        if j < CTX {
            g[HID + 1] += dz * x[j];
            g[HID + 2] += dz * x[CTX + j / 2];
            g[HID + 3] += dz * x[FLUX + j / 2];
        }
    }
    for (m, g) in hidden.chunks_exact_mut(F).enumerate() {
        let d = dh[m] * (1. - h[m] * h[m]);
        for (g, &a) in g.iter_mut().zip(x) {
            *g += d * a;
        }
    }
}

/// Fits the KVPERS03 weights from band powers of a voice-only and a
/// keyboard-only clip (one `[f32; 64]` per 10 ms hop, linear power).
///
/// Each synthetic excerpt draws independent offsets into both clips and
/// * a level ratio between loud speech and the peaks of key strikes, -20 to
///   +12 dB. Clip RMS would understate sparse strikes by their duty cycle;
/// * an input gain of -24 to +6 dB, so a quiet microphone meets the same
///   absolute floor during training as it does live;
/// * a separate spectral tilt of up to 2.6 dB at the band edges per source,
///   for changes in distance and angle to the microphone.
///
/// One excerpt in eight is keyboard only and one is voice only. Every other
/// excerpt, and each keyboard-only one, takes the louder of two candidate
/// keyboard positions, so strikes are over-represented as negatives. The
/// target is the voice share of band power after removing the voice clip's
/// own room noise; pauses therefore count as "not voice" and a steady
/// background does not open the mask.
pub(super) fn fit(v: &[[f32; 64]], k: &[[f32; 64]]) -> Vec<f32> {
    if v.len() <= SPAN || k.len() <= SPAN {
        return closed();
    }
    let voice_level: Vec<f32> = v.iter().map(total).collect();
    let key_level: Vec<f32> = k.iter().map(total).collect();
    let sorted = ascending(&voice_level);
    let voice_ref = loud(&sorted, 10);
    let noise = noise_floor(v, &voice_level, sorted[sorted.len() / 10]);
    let key_ref = loud(&ascending(&key_level), 32);
    if !(voice_ref > 0. && key_ref > 0. && voice_ref.is_finite() && key_ref.is_finite()) {
        return closed();
    }

    let mut rng = Lcg(29);
    let mut w = vec![0f32; SIZE];
    for a in &mut w[..W1] {
        *a = rng.range(-0.08, 0.08);
    }
    for row in w[W1..].chunks_exact_mut(ROW) {
        for a in &mut row[..HID] {
            *a = rng.range(-0.05, 0.05);
        }
    }
    let mut first = vec![0f32; SIZE];
    let mut second = vec![0f32; SIZE];
    let mut grad = vec![0f32; SIZE];
    let mut mean = vec![0f32; SIZE];
    let mut averaged = 0f32;
    let (mut decay1, mut decay2) = (1f32, 1f32);
    let mut step = 0usize;
    let mut xs = [[0f32; F]; USED];
    let mut targets = [[0f32; 64]; USED];
    let mut weights = [0f32; USED];
    let mut h = [0f32; HID];

    for block in 0..BLOCKS {
        let voiced = block % 8 != 0;
        let typed = block % 8 != 1;
        let vi = rng.below(v.len() - SPAN);
        let mut ki = rng.below(k.len() - SPAN);
        if block % 2 == 0 {
            let other = rng.below(k.len() - SPAN);
            let strike = |at: usize| key_level[at..at + SPAN].iter().copied().fold(0., f32::max);
            if strike(other) > strike(ki) {
                ki = other;
            }
        }
        let ratio = voice_ref / key_ref * 10f32.powf(-0.1 * rng.range(-20., 12.));
        let gain = 10f32.powf(0.1 * rng.range(-24., 6.));
        let (voice_tilt, key_tilt) = (rng.range(-0.6, 0.6), rng.range(-0.6, 0.6));
        let slope = |j: usize| (j as f32 - 31.5) / 31.5;
        let voice_gain: [f32; 64] = std::array::from_fn(|j| {
            if voiced {
                gain * (voice_tilt * slope(j)).exp()
            } else {
                0.
            }
        });
        let key_gain: [f32; 64] = std::array::from_fn(|j| {
            if typed {
                gain * ratio * (key_tilt * slope(j)).exp()
            } else {
                0.
            }
        });

        let mut state = [0f32; 32];
        for t in 0..SPAN {
            let (a, b) = (&v[vi + t], &k[ki + t]);
            let mut logs = [0f32; 64];
            let mut target = [0f32; 64];
            for j in 0..64 {
                let mix = a[j] * voice_gain[j] + b[j] * key_gain[j] + FLOOR;
                logs[j] = mix.ln();
                target[j] = ((a[j] - noise[j]).max(0.) * voice_gain[j] / mix).clamp(0.002, 0.998);
            }
            let x = features(&logs, &mut state);
            if t >= WARM {
                // Near-silent frames carry little audible error. Weight by
                // amplitude relative to loud speech, never below 0.15.
                let power = voice_level[vi + t] * voiced as u8 as f32
                    + ratio * key_level[ki + t] * typed as u8 as f32;
                xs[t - WARM] = x;
                targets[t - WARM] = target;
                weights[t - WARM] = (power / voice_ref).sqrt().clamp(0.15, 1.);
            }
        }

        // Each step mixes frames 80 ms apart instead of four neighbours.
        for start in 0..USED / BATCH {
            grad.fill(0.);
            for i in (start..USED).step_by(USED / BATCH) {
                let y = forward(&w, &xs[i], &mut h);
                backward(&w, &xs[i], &h, &y, &targets[i], weights[i], &mut grad);
            }
            // Adam with decoupled weight decay and a linearly falling rate.
            step += 1;
            let rate = RATE * (1. - 0.9 * step as f32 / STEPS as f32);
            decay1 *= 0.9;
            decay2 *= 0.999;
            let scale = rate * (1. - decay2).sqrt() / (1. - decay1);
            for i in 0..SIZE {
                let g = grad[i];
                first[i] += 0.1 * (g - first[i]);
                second[i] += 0.001 * (g * g - second[i]);
                w[i] -= scale * first[i] / (second[i].sqrt() + 1e-7);
            }
            let keep = 1. - rate * WEIGHT_DECAY;
            for row in w[..W1].chunks_exact_mut(F) {
                for a in &mut row[..BIAS] {
                    *a *= keep;
                }
            }
            for row in w[W1..].chunks_exact_mut(ROW) {
                for a in &mut row[..HID] {
                    *a *= keep;
                }
            }
        }
        // Average the final third of training to smooth out single excerpts.
        if block >= BLOCKS * 2 / 3 {
            averaged += 1.;
            for (m, a) in mean.iter_mut().zip(&w) {
                *m += a;
            }
        }
    }
    if !mean.iter().all(|a| a.is_finite()) {
        return closed();
    }
    for a in &mut mean {
        *a = (*a / averaged).clamp(-16., 16.);
    }
    mean
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Syllables with a moving formant, alternating harmonics and pauses.
    fn voice(frames: usize, phase: f32) -> Vec<[f32; 64]> {
        (0..frames)
            .map(|t| {
                let t = t as f32;
                let env = (0.09 * t + phase).sin().max(0.).powi(2);
                let centre = 10. + 6. * (0.031 * t + phase).sin();
                std::array::from_fn(|j| {
                    let f = j as f32;
                    let harmonic = if j % 2 == 0 { 1. } else { 0.3 };
                    let formant = 4. * (-((f - centre) / 5.).powi(2)).exp() * harmonic;
                    1e-6 + env * (formant + 0.05 * (-f / 16.).exp())
                })
            })
            .collect()
    }

    /// Broadband strikes every 130 ms that decay within four hops.
    fn keys(frames: usize, phase: usize) -> Vec<[f32; 64]> {
        (0..frames)
            .map(|t| {
                let t = t + phase;
                let strike = [1., 0.55, 0.12, 0.03].get(t % 13).copied().unwrap_or(0.);
                let force = 0.6 + 0.2 * ((t / 13) % 3) as f32;
                std::array::from_fn(|j| 1e-6 + strike * force * (1. + 3. * j as f32 / 64.))
            })
            .collect()
    }

    fn masks(
        model: &[f32],
        v: &[[f32; 64]],
        k: &[[f32; 64]],
        voice_gain: f32,
        key_gain: f32,
    ) -> Vec<[f32; 64]> {
        let mut state = [0.; 32];
        v.iter()
            .zip(k)
            .map(|(a, b)| {
                let logs: [f32; 64] =
                    std::array::from_fn(|j| (a[j] * voice_gain + b[j] * key_gain + FLOOR).ln());
                mask(model, &logs, &mut state)
            })
            .collect()
    }

    /// Share of `source` power that the masks let through.
    fn passed(masks: &[[f32; 64]], source: &[[f32; 64]]) -> f32 {
        let (mut kept, mut all) = (0., 0.);
        for (m, s) in masks.iter().zip(source) {
            for j in 0..64 {
                kept += m[j] * s[j];
                all += s[j];
            }
        }
        kept / all
    }

    #[test]
    fn separates_unseen_overlap_and_rejects_isolated_strikes() {
        let model = fit(&voice(700, 0.), &keys(700, 0));
        assert_eq!(model.len(), SIZE);
        assert!(calibrated(&model));
        assert!(model.iter().all(|w| w.abs() <= 16.));

        // Different syllable timing, formant path and strike alignment.
        let v = voice(300, 1.7);
        let k = keys(300, 5);
        const KEY: f32 = 0.2;

        let alone = masks(&model, &v, &k, 1., 0.);
        assert!(passed(&alone, &v) > 0.7, "voice {}", passed(&alone, &v));
        let strikes = masks(&model, &v, &k, 0., KEY);
        assert!(passed(&strikes, &k) < 0.2, "keys {}", passed(&strikes, &k));

        let both = masks(&model, &v, &k, 1., KEY);
        let (mut error, mut power) = (0., 0.);
        let (mut voiced, mut voiced_n) = (0., 0.);
        let (mut struck, mut struck_n) = (0., 0.);
        for ((m, a), b) in both.iter().zip(&v).zip(&k) {
            for j in 0..64 {
                let mix = a[j] + KEY * b[j];
                let ideal = a[j] / mix;
                error += mix * (m[j] - ideal).abs();
                power += mix;
                // Exclude empty bands on both sides: equal floors also give 1/1.2.
                if ideal > 0.8 && a[j] > 1e-3 {
                    voiced += m[j];
                    voiced_n += 1.;
                } else if ideal < 0.2 && KEY * b[j] > 1e-3 {
                    struck += m[j];
                    struck_n += 1.;
                }
            }
        }
        assert!(error / power < 0.2, "mask error {}", error / power);
        assert!(voiced / voiced_n > 0.6, "voiced {}", voiced / voiced_n);
        assert!(struck / struck_n < 0.3, "struck {}", struck / struck_n);

        // A microphone 30 dB quieter must get nearly the same mask.
        let quiet = masks(&model, &v, &k, 1e-3, 1e-3 * KEY);
        let mut drift = 0.;
        for (m, q) in both.iter().zip(&quiet) {
            for j in 0..64 {
                drift += (m[j] - q[j]).abs();
            }
        }
        let drift = drift / (64 * both.len()) as f32;
        assert!(drift < 0.1, "level drift {drift}");
    }

    #[test]
    fn features_ignore_gain_and_mark_broadband_onsets() {
        let steady: [f32; 64] = std::array::from_fn(|j| -2. - 0.1 * j as f32);
        let louder = steady.map(|v| v + 3.);
        let (mut a, mut b) = ([0.; 32], [0.; 32]);
        for _ in 0..10 {
            let x = features(&steady, &mut a);
            let y = features(&louder, &mut b);
            assert!(x.iter().zip(&y).all(|(p, q)| (p - q).abs() < 1e-3));
            assert!(x[FLUX..LOUD].iter().all(|v| v.abs() < 1e-3));
            assert!(x[ONSET].abs() < 1e-3 && x[LOUD].abs() < 1e-3);
            assert_eq!(x[BIAS], 1.);
        }
        // 20 dB in every band at once: the shape is unchanged, the change is not.
        let before = features(&steady, &mut a.clone());
        let hit = features(&steady.map(|v| v + 4.6), &mut a);
        assert!(hit[..CTX]
            .iter()
            .zip(&before[..CTX])
            .all(|(p, q)| (p - q).abs() < 1e-3));
        assert!(hit[FLUX..LOUD].iter().all(|&v| v > 1.5));
        assert!(hit[ONSET] > 2. && hit[LOUD] > 1. && hit[DECAY] == 0.);
        // The strike is still visible on the next hop, then fades.
        let after = features(&steady.map(|v| v + 4.6), &mut a);
        assert!(after[ONSET] > 1. && after[ONSET] < hit[ONSET]);
    }

    #[test]
    fn invalid_input_stays_finite_and_recovers() {
        let mut state = [f32::NAN; 32];
        let x = features(&[f32::NAN; 64], &mut state);
        assert!(x.iter().chain(&state).all(|v| v.is_finite()));
        let x = features(&[f32::INFINITY; 64], &mut state);
        assert!(x.iter().chain(&state).all(|v| v.is_finite()));
        let y = mask(&closed(), &[f32::NAN; 64], &mut state);
        assert!(y.iter().all(|&p| (0. ..0.01).contains(&p)));
    }

    #[test]
    fn missing_or_unknown_weights_fail_closed() {
        let short = voice(SPAN, 0.);
        let model = fit(&short, &keys(700, 0));
        assert_eq!(model.len(), SIZE);
        let logs: [f32; 64] = std::array::from_fn(|j| -0.1 * j as f32);
        let y = mask(&model, &logs, &mut [0.; 32]);
        assert!(y.iter().all(|&p| p < 0.01));
        assert_eq!(mask(&model[1..], &logs, &mut [0.; 32]), [0.; 64]);
        assert_eq!(mask(&[], &logs, &mut [0.; 32]), [0.; 64]);
    }

    #[test]
    fn kvpers02_weights_keep_their_original_estimator() {
        let mut w = vec![0.; LEGACY_SIZE];
        w[64] = 1.; // band 0 reads the history of band pair 0
        w[LEGACY_D + 63] = 2.; // band 1 reads the constant
        assert!(!calibrated(&w));
        let mut logs = [0.; 64];
        logs[0] = -5.;
        logs[1] = -5.;
        let mut state = [0.; 32];
        // Bands 0 and 1 sit at -1.8 before and -1.74 after mean removal.
        let y = mask(&w, &logs, &mut state);
        assert!((y[0] - 0.5).abs() < 1e-6);
        assert!((y[1] - sigmoid(2.)).abs() < 1e-6);
        assert!((state[0] + 0.522).abs() < 1e-4);
        let y = mask(&w, &logs, &mut state);
        assert!((y[0] - sigmoid(-0.522)).abs() < 1e-4);
        assert!(y[2..].iter().all(|&p| p == 0.5));
        // The old layout never used the last two state slots.
        assert_eq!(state[30..], [0.; 2]);
    }
}
