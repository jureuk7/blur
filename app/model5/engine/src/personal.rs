//! KVPERS04 optionally includes 32 recombined key sounds. Earlier formats contain aggregate features only.
use super::{separation, EDGES, H, N};
use rustfft::{num_complex::Complex32, FftPlanner};

const RATE: usize = 48_000;
const DIM: usize = 66;
// The version names the layout of the separation weights; every other field
// is unchanged. KVPERS02 profiles still load and keep their estimator.
const MAGIC: &[u8; 8] = b"KVPERS03";
const LEGACY_MAGIC: &[u8; 8] = b"KVPERS02";
const BANDS: [usize; 8] = [80, 250, 500, 1000, 2000, 4000, 8000, 12000];
const BAD_MODEL: &str = "개인 모델을 읽을 수 없어요. 모델을 다시 만들어 주세요.";
const TOO_CLOSE: &str = "두 녹음이 너무 비슷해요. 목소리와 키보드 소리를 따로 녹음해 주세요.";

#[derive(Clone)]
pub struct PersonalModel {
    pub(super) taps: Option<Vec<u8>>,
    pub(super) separation: Vec<f32>,
    pub(super) voice_rms: f32,
    weights: [f32; DIM],
    bias: f32,
    gains: [f32; 7],
    rms: f32,
}

fn features(logs: &[f32; 64]) -> [f32; DIM] {
    // Level-invariant log envelope. Ignore DC, sub-bass, and bins whose
    // presence depends mostly on the particular recording codec.
    let mut x = [0.; DIM];
    let peak = logs[2..60]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.;
    for j in 2..60 {
        x[j] = ((logs[j] - peak) * 0.25).clamp(-3., 0.);
        sum += x[j];
    }
    for v in &mut x[2..60] {
        *v -= sum / 58.;
    }
    // Voicing creates local harmonic contrasts. Preserve these cues even
    // when the lower-band envelope changes from syllable to syllable.
    for (i, range) in [(2..19), (20..38)].into_iter().enumerate() {
        let mut contrast = 0.;
        let n = range.len() as f32;
        for j in range {
            contrast += (x[j] - x[j + 1]).abs();
        }
        x[64 + i] = (contrast / n - 0.35) * 3.;
    }
    x
}

struct TrainingSet {
    power: Vec<[f32; 64]>,
    active: Vec<[f32; DIM]>,
    gains: [f32; 7],
    rms: f32,
}

fn extract(audio: &[f32], label: &str) -> Result<TrainingSet, String> {
    if !(6 * RATE..=15 * RATE).contains(&audio.len()) {
        return Err(format!(
            "{label} 녹음 길이를 확인해 주세요. 6초 이상 녹음해 주세요."
        ));
    }
    if audio.iter().any(|s| !s.is_finite() || s.abs() > 4.) {
        return Err(format!(
            "{label} 소리를 읽을 수 없어요. 다시 녹음해 주세요."
        ));
    }
    if audio.iter().filter(|v| v.abs() >= 0.999).count() > audio.len() / 100 {
        return Err(format!(
            "{label} 소리가 너무 커서 깨져요. 마이크 볼륨을 줄여 다시 녹음해 주세요."
        ));
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let mut bins = [Complex32::default(); N];
    let win: [f32; N] =
        std::array::from_fn(|i| ((i as f32 + 0.5) * std::f32::consts::PI / N as f32).sin());
    let mut power = [0_f32; 7];
    let mut frames = Vec::new();
    let mut all = Vec::with_capacity(audio.len() / H);
    let mut levels = Vec::with_capacity(audio.len() / H);
    for frame in audio.windows(N).step_by(H) {
        for i in 0..N {
            bins[i] = Complex32::new(win[i] * frame[i], 0.);
        }
        fft.process_with_scratch(&mut bins, &mut scratch);
        let logs: [f32; 64] = std::array::from_fn(|j| {
            let b = &bins[EDGES[j]..EDGES[j + 1]];
            (b.iter().map(|v| v.norm_sqr()).sum::<f32>() / b.len() as f32 + 1e-8).ln()
        });
        let mut total = 0.;
        for j in 0..7 {
            let lo = (BANDS[j] * N).div_ceil(RATE);
            let hi = (BANDS[j + 1] * N).div_ceil(RATE);
            let p = bins[lo..hi].iter().map(|v| v.norm_sqr()).sum::<f32>();
            power[j] += p;
            total += p;
        }
        // Half spectrum and sine window each account for half the power.
        let p = total * (4. / (N * N) as f32);
        frames.push(logs.map(|x| (x.exp() - 1e-8).max(0.)));
        levels.push(p);
        all.push((p, features(&logs)));
    }
    levels.sort_unstable_by(f32::total_cmp);
    let loud = levels[levels.len() * 9 / 10];
    let active: Vec<_> = all
        .into_iter()
        .filter_map(|(p, x)| (p >= (loud * 0.016).max(1e-8)).then_some(x))
        .collect();
    if loud < 6.3e-8 || active.len() < 100 {
        return Err(format!(
            "{label} 소리가 작거나 짧아요. 조금 더 크고 길게 다시 녹음해 주세요."
        ));
    }
    let sum = power.iter().sum::<f32>();
    let rms = (sum * 4. / ((N * N) as f32 * levels.len() as f32)).sqrt();
    let gains = power.map(|p| (7. * p / sum).sqrt());
    Ok(TrainingSet {
        power: frames,
        active,
        gains,
        rms,
    })
}

fn sigmoid(t: f32) -> f32 {
    1. / (1. + (-t).exp())
}

fn logit(w: &[f32; DIM], b: f32, x: &[f32; DIM]) -> f32 {
    w.iter().zip(x).fold(b, |acc, (&u, &v)| acc + u * v)
}

// Fit with equal weight per class. L2 regularization limits overconfidence
// when the recording contains only a few spoken syllables.
fn fit(v: &[[f32; DIM]], k: &[[f32; DIM]]) -> ([f32; DIM], f32) {
    let mut weights = [0.; DIM];
    let mut bias = 0.;
    for _ in 0..90 {
        let mut dw = [0.; DIM];
        let mut db = 0.;
        for (row, target) in [(v, 1.), (k, 0.)] {
            let scale = 0.5 / row.len() as f32;
            for x in row {
                let r = scale * (target - sigmoid(logit(&weights, bias, x)));
                for j in 0..DIM {
                    dw[j] += r * x[j];
                }
                db += r;
            }
        }
        for j in 0..DIM {
            weights[j] += 0.22 * (dw[j] - 0.025 * weights[j]);
        }
        bias += 0.44 * db;
    }
    (weights, bias)
}

/// Two separate 48 kHz mono, floating-point clips, each 6 to 15 seconds.
pub fn train(voice: &[f32], typing: &[f32]) -> Result<PersonalModel, String> {
    let v = extract(voice, "목소리")?;
    let k = extract(typing, "키보드")?;
    let vi = v.active.len() * 3 / 4;
    let ki = k.active.len() * 3 / 4;
    let (w, b) = fit(&v.active[..vi], &k.active[..ki]);
    // Reject a weak contrast before retraining on all frames. Check the
    // chronological tail of each clip, never a randomized set of neighbors.
    for (tail, sign) in [(&v.active[vi + 1..], 1.), (&k.active[ki + 1..], -1.)] {
        let score = tail
            .iter()
            .map(|x| sigmoid(sign * logit(&w, b, x)))
            .sum::<f32>()
            / tail.len() as f32;
        if score < 0.65 {
            return Err(TOO_CLOSE.into());
        }
    }
    let (weights, bias) = fit(&v.active, &k.active);
    Ok(PersonalModel {
        taps: None,
        voice_rms: v.rms,
        separation: separation::fit(&v.power, &k.power),
        weights,
        bias,
        gains: k.gains,
        rms: k.rms,
    })
}

// Integrity check for incomplete or damaged local profile files.
fn checksum(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(2166136261u32, |v, b| (v ^ *b as u32).wrapping_mul(16777619))
}
impl PersonalModel {
    /// Class probability for a single active frame. Combine with the base
    /// separation masks, never bypass suppression on this estimate alone.
    pub fn speech(&self, logs: &[f32; 64]) -> f32 {
        if !logs.iter().all(|x| x.is_finite()) || logs[2..60].iter().all(|&x| x < -14.) {
            return 0.;
        }
        sigmoid(logit(&self.weights, self.bias, &features(logs)))
    }
    /// Amplitudes relative to equal energy per band, sum of squares = 7.
    /// Edges in Hz: 80, 250, 500, 1000, 2000, 4000, 8000, 12000.
    pub fn gains(&self) -> [f32; 7] {
        self.gains
    }
    /// RMS in the same frequency range, full-scale units.
    pub fn level(&self) -> f32 {
        self.rms
    }

    pub fn with_taps(mut self, keys: &[f32]) -> Result<Self, String> {
        self.taps = Some(
            super::texture::recombine(keys, self.voice_rms)
                .ok_or("타건음이 충분하지 않아요. 말없이 키보드를 다시 쳐 주세요.")?,
        );
        Ok(self)
    }
    pub fn has_taps(&self) -> bool {
        self.taps.is_some()
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut out = if self.taps.is_some() {
            b"KVPERS04".to_vec()
        } else if self.separation.len() == separation::LEGACY_SIZE {
            LEGACY_MAGIC.to_vec()
        } else {
            MAGIC.to_vec()
        };
        for f in self
            .weights
            .iter()
            .chain(&self.gains)
            .copied()
            .chain([self.bias, self.rms, self.voice_rms])
            .chain(self.separation.iter().copied())
        {
            out.extend_from_slice(&f.to_le_bytes());
        }
        if let Some(taps) = &self.taps {
            out.extend_from_slice(taps);
        }
        out.extend_from_slice(&checksum(&out).to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let sampled = bytes.starts_with(b"KVPERS04");
        let size = if sampled || bytes.starts_with(MAGIC) {
            separation::SIZE
        } else if bytes.starts_with(LEGACY_MAGIC) {
            separation::LEGACY_SIZE
        } else {
            return Err(BAD_MODEL.into());
        };
        let params = 8 + (DIM + 10 + size) * 4;
        let end = params
            + if sampled {
                super::texture::BANK_BYTES
            } else {
                0
            };
        if bytes.len() != end + 4 || checksum(&bytes[..end]).to_le_bytes() != bytes[end..] {
            return Err(BAD_MODEL.into());
        }
        let taps = if sampled {
            if !super::texture::valid_bank(&bytes[params..end]) {
                return Err(BAD_MODEL.into());
            }
            Some(bytes[params..end].to_vec())
        } else {
            None
        };
        let mut chunks = bytes[8..params].chunks_exact(4);
        let mut next = || f32::from_le_bytes(chunks.next().unwrap().try_into().unwrap());
        let weights: [f32; DIM] = std::array::from_fn(|_| next());
        let gains: [f32; 7] = std::array::from_fn(|_| next());
        let bias = next();
        let rms = next();
        let voice_rms = next();
        let separation: Vec<f32> = (0..size).map(|_| next()).collect();
        if !separation.iter().all(|x| x.abs() < 20.)
            || !weights.iter().all(|x| x.abs() < 10.)
            || !(0.0..=4.).contains(&rms)
            || rms == 0.
            || !(0.000001..=4.).contains(&voice_rms)
            || !(-30.0..=30.).contains(&bias)
            || !gains.iter().all(|x| (0.0..=2.65).contains(x))
            || (gains.iter().map(|g| g * g).sum::<f32>() - 7.).abs() > 0.001
        {
            return Err(BAD_MODEL.into());
        }
        Ok(Self {
            taps,
            separation,
            voice_rms,
            weights,
            bias,
            gains,
            rms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32) -> Vec<f32> {
        (0..6 * RATE)
            .map(|i| 0.05 * (i as f32 * std::f32::consts::TAU * hz / (RATE as f32)).sin())
            .collect()
    }

    fn frame(audio: &[f32]) -> [f32; 64] {
        let mut fft = FftPlanner::new();
        let mut samples: Vec<_> = audio[..N]
            .iter()
            .enumerate()
            .map(|(i, x)| {
                Complex32::new(
                    *x * ((i as f32 + 0.5) * std::f32::consts::PI / (N as f32)).sin(),
                    0.,
                )
            })
            .collect();
        fft.plan_fft_forward(N).process(&mut samples);
        std::array::from_fn(|j| {
            let b = &samples[EDGES[j]..EDGES[j + 1]];
            (b.iter().map(|v| v.norm_sqr()).sum::<f32>() / b.len() as f32 + 1e-8).ln()
        })
    }

    #[test]
    fn recombined_sound_requires_opt_in_and_survives_reload() {
        let k = tone(2650.);
        let model = train(&tone(210.), &k).unwrap();
        assert!(!model.has_taps());
        assert!(model.clone().with_taps(&vec![0.; RATE]).is_err());
        let mut bytes = model.with_taps(&k).unwrap().encode();
        assert!(bytes.starts_with(b"KVPERS04"));
        assert!(bytes.len() + 134 <= crate::profile::MAX_FILE);
        let restored = PersonalModel::decode(&bytes).unwrap();
        assert!(restored.has_taps());
        assert_eq!(restored.encode(), bytes);
        bytes[50000] ^= 1;
        assert!(PersonalModel::decode(&bytes).is_err());
    }

    #[test]
    fn fits_and_restores_a_compact_profile() {
        let v = tone(210.);
        let k = tone(2650.);
        let model = train(&v, &k).unwrap();
        let bytes = model.encode();
        assert!(bytes.starts_with(b"KVPERS03"));
        // Leave room for the profile header and a 32-character name.
        assert!(bytes.len() + 6 + 128 <= crate::profile::MAX_FILE);
        let back = PersonalModel::decode(&bytes).unwrap();
        assert_eq!(back.encode(), bytes);
        assert!(back.speech(&frame(&v)) > 0.7);
        assert!(back.speech(&frame(&k)) < 0.3);
        assert_eq!(back.speech(&[f32::NAN; 64]), 0.);
        assert_eq!(back.speech(&[-18.42; 64]), 0.);
        assert!((back.level() - 0.03535).abs() < 0.001);
        assert!(back.gains()[4] > 2.5);
        assert!(PersonalModel::decode(&bytes[..bytes.len() - 1]).is_err());
        let mut damaged = bytes.clone();
        damaged[42] ^= 1;
        assert!(PersonalModel::decode(&damaged).is_err());
        let mut bad = back;
        bad.bias = f32::NAN;
        assert!(PersonalModel::decode(&bad.encode()).is_err());
    }

    #[test]
    fn kvpers02_profiles_load_and_round_trip_unchanged() {
        let old = PersonalModel {
            taps: None,
            separation: (0..separation::LEGACY_SIZE)
                .map(|i| (i % 7) as f32 * 0.25 - 0.75)
                .collect(),
            voice_rms: 0.02,
            weights: [0.5; DIM],
            bias: -1.,
            gains: [1.; 7],
            rms: 0.01,
        };
        let bytes = old.encode();
        assert!(bytes.starts_with(b"KVPERS02"));
        assert_eq!(bytes.len(), 8 + (DIM + 10 + 64 * 96) * 4 + 4);
        let back = PersonalModel::decode(&bytes).unwrap();
        assert_eq!(back.separation, old.separation);
        assert_eq!(back.encode(), bytes);
        // A version tag must match the layout that follows it.
        let mut relabelled = bytes.clone();
        relabelled[7] = b'3';
        assert!(PersonalModel::decode(&relabelled).is_err());
        let mut unknown = bytes;
        unknown[7] = b'4';
        assert!(PersonalModel::decode(&unknown).is_err());
    }

    #[test]
    fn rejects_ambiguous_incomplete_and_corrupted_examples() {
        let mut clip = tone(235.);
        assert!(train(&clip, &clip).is_err());
        assert!(train(&clip[..100], &clip).is_err());
        assert!(train(&clip, &vec![0.; 6 * RATE]).is_err());
        clip[200] = f32::NAN;
        assert!(train(&clip, &clip).is_err());
        assert!(PersonalModel::decode(&[]).is_err());
    }
}
