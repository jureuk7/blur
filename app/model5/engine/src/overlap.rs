//! Sidechain the recombined layer only. No lookahead or audio-path allocation.
const H: usize = 480;
#[derive(Default)]
struct Split([f32; 3]);
impl Split {
    fn bands(&mut self, x: f32) -> [f32; 4] {
        // Complementary bands at 450, 1600 and 4300 Hz (48 kHz input).
        for (v, a) in self.0.iter_mut().zip([0.05721, 0.18896, 0.43044]) {
            *v += a * (x - *v);
            if v.abs() < 1e-20 {
                *v = 0.;
            }
        }
        let [a, b, c] = self.0;
        [a, b - a, c - b, x - c]
    }
}
pub struct Overlap {
    history: [f32; 360],
    mic: Split,
    taps: Split,
    amount: [f32; 4],
    speech: f32,
    support: f32,
    reference: f32,
    lag: usize,
}
impl Default for Overlap {
    fn default() -> Self {
        Self {
            history: [0.; 360],
            mic: Split::default(),
            taps: Split::default(),
            amount: [0.; 4],
            speech: 0.,
            support: 0.,
            reference: 0.,
            lag: 0,
        }
    }
}
impl Overlap {
    pub fn apply(&mut self, dry: &[f32; H], bed: &mut [f32; H]) {
        // A periodic voice must persist across subframes. Single clicks
        // should not duck the following run of typing.
        self.history.copy_within(120.., 0);
        let mut power = [0.; 4];
        for (i, &v) in dry.iter().enumerate() {
            let b = self.mic.bands(v);
            for j in 0..4 {
                power[j] += b[j] * b[j];
            }
            if i % 4 == 3 {
                self.history[240 + i / 4] = b[0] + b[1];
            }
        }
        let h = &self.history;
        let mut best = 0f32;
        let mut period: usize = 0;
        let energy = h[180..].iter().step_by(2).map(|v| v * v).sum::<f32>();
        if energy > 1e-6 {
            for lag in 24..=160 {
                let mut cross = 0.;
                let mut other = 0.;
                for i in (180..360).step_by(2) {
                    cross += h[i] * h[i - lag];
                    other += h[i - lag] * h[i - lag];
                }
                let score = 2. * cross / (energy + other + 1e-10);
                if score > best {
                    best = score;
                    period = lag;
                }
            }
        }
        let stable = period.abs_diff(self.lag) <= 3 + period / 9;
        self.lag = period;
        let periodic = if stable {
            super::rise(best, 0.52, 0.76)
        } else {
            0.
        };
        self.support = (self.support + periodic * 0.8 - 0.30).clamp(0., 1.);
        let confidence = super::rise(self.support, 0.50, 0.95);
        self.speech = confidence.max((self.speech - 0.05).max(0.));
        let peak = power.iter().copied().fold(1e-8f32, f32::max);
        let level = dry.iter().map(|x| x * x).sum::<f32>();
        self.reference = level.max(self.reference * 0.97).max(1e-7);
        let tap = bed.iter().map(|x| x * x).sum::<f32>();
        let overlap = super::rise(tap / self.reference, 0.040, 0.11);
        let mut delta = [0.; 4];
        for j in 0..4 {
            let target = overlap
                * self.speech
                * [0.60, 0.62, 0.55, 0.12][j]
                * (0.38 + 0.62 * super::rise(power[j] / peak, 0.002, 0.10));
            delta[j] =
                (target - self.amount[j]) * if target > self.amount[j] { 0.85 } else { 0.18 };
        }
        for (i, x) in bed.iter_mut().enumerate() {
            let b = self.taps.bands(*x);
            let t = (i + 1) as f32 / H as f32;
            for j in 0..4 {
                *x -= b[j] * (self.amount[j] + delta[j] * t);
            }
        }
        for j in 0..4 {
            self.amount[j] += delta[j];
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_mic_and_isolated_impact_leave_taps_intact() {
        let mut f = Overlap::default();
        for j in 0..60 {
            let mut mic = [0.; H];
            if j == 4 {
                mic[140] = 0.45;
            }
            let mut bed = [0.; H];
            bed[35] = 0.12;
            let original = bed;
            f.apply(&mic, &mut bed);
            assert_eq!(bed, original);
        }
    }
    #[test]
    fn pitched_speech_reduces_overlapping_tones_and_keeps_quiet_taps() {
        let tone = |cycles: f32| {
            std::array::from_fn(|i| {
                (i as f32 * cycles * std::f32::consts::TAU / H as f32).sin() * 0.02
            })
        };
        let mic = tone(2.);
        let ratio = |cycles, gain: f32| {
            let mut f = Overlap::default();
            let input = tone(cycles).map(|x| x * gain);
            let mut bed = input;
            for _ in 0..30 {
                bed = input;
                f.apply(&mic, &mut bed);
            }
            let energy = |a: [f32; H]| a.iter().map(|x| x * x).sum::<f32>();
            energy(bed) / energy(input)
        };
        assert!(ratio(2., 1.) < 0.45);
        assert!(ratio(100., 1.) > ratio(2., 1.));
        assert_eq!(ratio(2., 0.01), 1.);
    }
}
