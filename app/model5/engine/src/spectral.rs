//! Causal post-filter for the 54 speech bands below 7.5 kHz.
//! A shared small MLP estimates the fraction of speech power in each band.
//! The fallback is the existing mask. Store its unmodified history so a
//! mistaken correction cannot reinforce itself in subsequent frames.
use super::{read, rise, voice::Estimate, Layer, C, EDGES, N};
const B: usize = 54;
const F: usize = 32;
#[derive(Clone, Copy, Default)]
struct History {
    last: f32,
    penult: f32,
    last_voice: f32,
    last_gain: f32,
    slow: f32,
    mask: f32,
    x: C,
    delta: C,
}
pub(super) struct Spectral {
    past: [History; B],
    prev_energy: f32,
    prev_mean: f32,
    prev_voice: f32,
    prev_typing: f32,
    prev_base: f32,
    mu: Vec<f32>,
    inv: Vec<f32>,
    first: Layer,
    second: Layer,
    out: Layer,
    total: f32,
    voice_energy: f32,
    voice_history: f32,
    anchor: f32,
}
impl Spectral {
    pub fn new() -> Self {
        let weights = include_bytes!("../spectral.bin");
        assert_eq!(&weights[..8], b"KVSR0001");
        let mut w = weights[8..]
            .chunks_exact(4)
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()));
        let model = Self {
            past: [History::default(); B],
            prev_energy: 0.,
            prev_mean: 0.,
            prev_voice: 0.,
            prev_typing: 0.,
            prev_base: 0.,
            mu: read(&mut w, F),
            inv: read(&mut w, F),
            first: Layer::load(&mut w, F, 24),
            second: Layer::load(&mut w, 24, 16),
            out: Layer::load(&mut w, 16, 1),
            total: 0.,
            voice_energy: 0.,
            voice_history: 0.,
            anchor: 0.,
        };
        assert!(w.next().is_none());
        model
    }
    pub fn reset(&mut self) {
        self.total = 0.;
        self.voice_energy = 0.;
        self.voice_history = 0.;
        self.anchor = 0.;
        self.past.fill(History::default());
        self.prev_energy = 0.;
        self.prev_mean = 0.;
        self.prev_voice = 0.;
        self.prev_typing = 0.;
        self.prev_base = 0.;
    }
    fn predict(&self, mut x: [f32; F]) -> f32 {
        for j in 0..F {
            x[j] = ((x[j] - self.mu[j]) * self.inv[j]).clamp(-5., 5.);
        }
        let mut a = [0.; 24];
        let mut b = [0.; 16];
        let mut y = [0.; 1];
        self.first.run(&x, &mut a, true);
        self.second.run(&a, &mut b, true);
        self.out.run(&b, &mut y, false);
        1. / (1. + (-y[0]).exp())
    }
    pub fn refine(
        &mut self,
        est: &Estimate,
        base: f32,
        avg: f32,
        log: &[f32; 64],
        power: &[f32; 64],
        bins: &[C; N],
        q: &[f32; 64],
        gains: &mut [f32; 64],
    ) {
        let mean = log[..B].iter().sum::<f32>() / B as f32;
        let mut energy = 1.0e-8;
        let mut voice = 0.;
        for j in 0..B {
            let p = power[j] * (EDGES[j + 1] - EDGES[j]) as f32;
            energy += p;
            voice += p * est.bands[j];
        }
        voice /= energy;
        let energy = energy.ln();
        let old = self.past;
        // A short false-positive on a click must not open a suppressed band.
        // Require sustained evidence and release gradually between syllables.
        let strong = rise(est.voice, 0.80, 0.97) * rise(base.max(voice), 0.10, 0.36);
        self.voice_history = (self.voice_history * 0.952 + 0.048 * strong).max(0.);
        if self.voice_history < 1e-6 {
            self.voice_history = 0.;
        }
        let anchor = rise(avg, 0.55, 0.77) * rise(self.voice_history, 0.10, 0.19);
        self.anchor = anchor.max(self.anchor - 0.055);
        let lift = self.anchor.max(rise(self.voice_history, 0.19, 0.38))
            * rise(est.voice.max(0.82 * self.prev_voice), 0.075, 0.50);
        let continuity = rise(self.voice_history, 0.07, 0.23)
            * rise(est.voice.max(0.85 * self.prev_voice), 0.06, 0.36);
        let cut = rise(est.keyboard, 0.74, 0.992);
        // Estimate speech dominance over about 250 ms. Protect strong clean
        // speech, except at a sudden rise in energy where a click can intrude.
        let level = energy.exp();
        self.total = 0.96 * self.total + 0.04 * level;
        self.voice_energy = 0.96 * self.voice_energy + 0.04 * level * voice;
        if self.voice_energy < 1e-12 {
            self.voice_energy = 0.;
        }
        let clear = rise(self.voice_energy / self.total, 0.83, 0.98) * rise(avg, 0.45, 0.75);
        let safe = clear * (1. - rise(energy - self.prev_energy, 0.55, 2.7));
        for j in 0..B {
            let l = j.saturating_sub(1);
            let r = (j + 1).min(B - 1);
            let a = j.saturating_sub(2);
            let b = (j + 2).min(B - 1);
            let h = old[j];
            let p = log[j];
            // For wide groups the phase measurement refers to the first bin only,
            // as in training. Power and speech estimates cover the entire group.
            let x = bins[EDGES[j]];
            let delta = x * h.x.conj();
            let phase = (delta * h.delta.conj()).re
                / (1.0e-22 + delta.norm_sqr() * h.delta.norm_sqr()).sqrt();
            let f: [f32; F] = [
                j as f32 / 53.,
                est.voice,
                est.keyboard,
                base,
                avg,
                voice,
                self.prev_voice,
                self.prev_typing,
                self.prev_base,
                energy - self.prev_energy,
                mean - self.prev_mean,
                est.bands[j],
                (est.bands[l] + est.bands[r]) * 0.5,
                q[j],
                (q[l] + q[r]) * 0.5,
                gains[j],
                p - mean,
                p - energy,
                p - log[l],
                p - log[r],
                p - 0.5 * (log[a] + log[b]),
                p - h.last,
                p - h.penult,
                p - h.slow,
                h.last_voice,
                h.last_gain,
                h.mask,
                phase,
                log[l] - old[l].last,
                log[r] - old[r].last,
                (old[l].last_voice + old[r].last_voice) * 0.5,
                (old[l].mask + old[r].mask) * 0.5,
            ];
            self.past[j] = History {
                last: p,
                penult: h.last,
                last_voice: est.bands[j],
                last_gain: gains[j],
                slow: h.slow + 0.16 * (p - h.slow),
                mask: h.mask + 0.28 * (est.bands[j] - h.mask),
                x,
                delta,
            };
            let posterior = self.predict(f);
            let body = rise(posterior, 0.09, 0.61);
            // Keep phase-stable, soft voice harmonics through a brief impact.
            let faint = rise(avg, 0.34, 0.64)
                * (1. - rise(base, 0.09, 0.32))
                * rise(phase, 0.63, 0.97)
                * rise(est.bands[j], 0.06, 0.35);
            // Keep speech-dominant bands closer to unity. A positive minimum
            // exponent prevents the gain of a rejected band from reaching one.
            let exp = (0.68 - 0.14 * faint - 0.37 * body - 0.31 * safe).max(0.18);
            let est_gain = posterior.powf(exp);
            let g = gains[j];
            let open = rise(g, 0.72, 0.99) * (1. - rise(est.keyboard, 0.95, 1.));
            let weight = if est_gain > g {
                0.96 * lift
            } else {
                0.92 * cut * (1. - open) * (1. - 0.44 * safe)
            };
            let corrected = g + weight * (est_gain - g);
            // Restore speech-rich bands on sustained voicing. Suppress recovery
            // at sudden attacks and when neighbouring frames lack voice support.
            let steady = 1. - rise(p - h.last, 0.45, 2.5);
            let support = rise(h.mask.max(h.last_voice), 0.035, 0.42)
                * rise(est.bands[j].max(posterior), 0.09, 0.57);
            let carry = continuity * support * (0.04 + 0.96 * steady);
            let target = posterior.powf(0.22);
            gains[j] = corrected
                + 0.96 * carry * (target - corrected).max(0.) * (1. - rise(j as f32, 14., 32.));
            let percussive = rise(p - h.slow, 0.75, 3.4)
                * rise(p - h.last, 0.15, 2.1)
                * (1. - rise(posterior, 0.33, 0.86))
                * rise(est.keyboard, 0.76, 0.99);
            gains[j] *= 1.
                - 0.72
                    * (0.65 + 0.35 * rise(j as f32, 5., 15.))
                    * percussive
                    * rise(self.voice_history, 0.04, 0.16);
        }
        self.prev_energy = energy;
        self.prev_mean = mean;
        self.prev_voice = est.voice;
        self.prev_typing = est.keyboard;
        self.prev_base = base;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spectral_reference() {
        // Independent NumPy reference, including the exported means and scales.
        let p = Spectral::new();
        let expected = [
            0.8466175198554993,
            0.8510063886642456,
            0.1711956411600113,
            0.681254506111145,
            0.6628438234329224,
            0.8416162729263306,
        ];
        for (j, reference) in expected.into_iter().enumerate() {
            let raw = std::array::from_fn(|i| {
                let z = (((i * 13 + j * 23 + 7 * i * j) % 43) as f32 - 22.) / 10.;
                z / p.inv[i] + p.mu[i]
            });
            assert!((p.predict(raw) - reference).abs() < 2e-5);
        }
    }
    fn step(s: &mut Spectral, voice: f32, keyboard: f32, gain: f32) -> [f32; 64] {
        let mut gains = [gain; 64];
        let est = Estimate {
            voice,
            keyboard,
            bands: [voice; 54],
        };
        s.refine(
            &est,
            voice,
            voice,
            &[0.; 64],
            &[1.; 64],
            &[C::new(1., 0.); N],
            &[voice; 64],
            &mut gains,
        );
        gains
    }
    #[test]
    fn an_isolated_impact_cannot_reopen_closed_bands() {
        let mut p = Spectral::new();
        for i in 0..75 {
            let voice = if i == 30 { 1. } else { 0. };
            assert_eq!(step(&mut p, voice, 1., 0.), [0.; 64]);
        }
    }
    #[test]
    fn no_extrapolation_or_extra_attenuation_on_clean_speech() {
        let mut p = Spectral::new();
        for _ in 0..50 {
            assert_eq!(step(&mut p, 1., 0., 1.), [1.; 64]);
        }
        let gains = step(&mut p, 0.85, 1., 0.4);
        assert!(gains.iter().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(gains[54..], [0.4; 10]);
        p.reset();
        assert_eq!(step(&mut p, 1., 1., 0.), [0.; 64]);
    }
}
