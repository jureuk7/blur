//! Causal per-band projection correction after the existing speech mask.
//! A 16-16-8-1 network adjusts partially retained bands, without lookahead.
//! Feature order and scaling are part of the KVRF0001 weight format.
use super::{rise, voice::Estimate, EDGES};
const B: usize = 54;
const F: usize = 16;
fn features(
    est: &Estimate,
    base: f32,
    avg: f32,
    p: &[f32; 64],
    log: &[f32; 64],
    q: &[f32; 64],
    g: &[f32; 64],
) -> [[f32; F]; B] {
    let mut e = 1e-10;
    let mut v = 0.;
    let mut band = 0.;
    for j in 0..B {
        let w = p[j] * (EDGES[j + 1] - EDGES[j]) as f32;
        e += w;
        v += w * g[j] * g[j];
        if j < 10 {
            band += w;
        }
    }
    let level = e.ln();
    std::array::from_fn(|j| {
        let l = j.saturating_sub(1);
        let r = (j + 1).min(B - 1);
        [
            j as f32 / 54.,
            log[j],
            log[j] - level,
            log[j] - (log[l] + log[r]) * 0.5,
            est.bands[j],
            (est.bands[l] + est.bands[r]) * 0.5,
            q[j],
            (q[l] + q[r]) * 0.5,
            g[j],
            (g[l] + g[r]) * 0.5,
            est.voice,
            est.keyboard,
            base,
            avg,
            v / e,
            band / e,
        ]
    })
}

use super::{read, Layer};

pub(super) struct Refiner {
    activity: f32,
    total: f32,
    kept: f32,
    mu: Vec<f32>,
    inv: Vec<f32>,
    a: Layer,
    b: Layer,
    c: Layer,
}
impl Refiner {
    pub(super) fn new() -> Self {
        let data = include_bytes!("../refiner.bin");
        assert_eq!(&data[..8], b"KVRF0001");
        let mut it = data[8..]
            .chunks_exact(4)
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()));
        let model = Self {
            activity: 0.,
            total: 0.,
            kept: 0.,
            mu: read(&mut it, F),
            inv: read(&mut it, F),
            a: Layer::load(&mut it, F, 16),
            b: Layer::load(&mut it, 16, 8),
            c: Layer::load(&mut it, 8, 1),
        };
        assert!(it.next().is_none());
        model
    }
    fn infer(&self, mut row: [f32; F]) -> f32 {
        for (j, x) in row.iter_mut().enumerate() {
            *x = ((*x - self.mu[j]) * self.inv[j]).clamp(-6., 6.);
        }
        let mut a = [0.; 16];
        let mut b = [0.; 8];
        let mut c = [0.];
        self.a.run(&row, &mut a, true);
        self.b.run(&a, &mut b, true);
        self.c.run(&b, &mut c, false);
        c[0].clamp(0., 1.)
    }
    pub(super) fn reset(&mut self) {
        self.activity = 0.;
        self.total = 0.;
        self.kept = 0.;
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply(
        &mut self,
        est: &Estimate,
        base: f32,
        avg: f32,
        p: &[f32; 64],
        log: &[f32; 64],
        q: &[f32; 64],
        g: &mut [f32; 64],
    ) {
        // Isolated unvoiced consonants rarely sustain high keyboard confidence.
        self.activity += 0.12 * (rise(est.keyboard, 0.5, 0.97) - self.activity);
        if self.activity < 1e-7 {
            self.activity = 0.;
        }
        // Bound changes to sustained mixtures. Do not disturb transparent speech
        // or reopen a keyboard-only window, even with isolated false positives.
        let mut power = 0.;
        let mut retained = 0.;
        for j in 0..B {
            let energy = p[j] * (EDGES[j + 1] - EDGES[j]) as f32;
            power += energy;
            retained += energy * g[j] * g[j];
        }
        self.total = 0.95 * self.total + 0.05 * power;
        self.kept = 0.95 * self.kept + 0.05 * retained;
        if self.total < 1e-12 {
            self.total = 0.;
            self.kept = 0.;
        }
        let share = self.kept / (self.total + 1e-10);
        let weight = rise(est.keyboard, 0.15, 0.8)
            * rise(self.activity, 0.16, 0.45)
            * (1. - rise(share, 0.86, 0.98));
        if weight == 0. {
            return;
        }
        let rows = features(est, base, avg, p, log, q, g);
        let restore = rise(share, 0.04, 0.16) * rise(avg, 0.32, 0.72) * rise(est.voice, 0.3, 0.8);
        for (j, row) in rows.into_iter().enumerate() {
            let gain = g[j];
            if gain <= 0. {
                continue;
            }
            let pred = self.infer(row);
            let diff = pred - gain;
            // Feature 14 is the current retained power fraction.
            let down =
                0.55 * (1. - rise(row[14], 0.94, 0.998) * (1. - rise(est.keyboard, 0.56, 0.95)));
            let up = 0.6 * restore * rise(gain, 0.01, 0.15);
            g[j] = gain + weight * (down * diff.min(0.) + up * diff.max(0.));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_independent_dense_reference() {
        let m = Refiner::new();
        for (k, target) in [0., 0.26340835, 0.15317295].into_iter().enumerate() {
            let row = std::array::from_fn(|i| {
                let v = ((i * 3 + 2 * k) % 11) as f32;
                m.mu[i] + (v - 5.) / 6. / m.inv[i]
            });
            assert!((m.infer(row) - target).abs() < 1e-5);
        }
    }
    #[test]
    fn never_reopens_closed_bands_or_changes_transparent_audio() {
        let est = Estimate {
            keyboard: 1.,
            voice: 1.,
            bands: [0.5; 54],
        };
        for initial in [0., 1.] {
            let mut m = Refiner::new();
            for _ in 0..120 {
                let mut g = [initial; 64];
                m.apply(&est, 0.8, 0.8, &[1.; 64], &[0.; 64], &[0.5; 64], &mut g);
                assert_eq!(g, [initial; 64]);
            }
        }
    }
    #[test]
    fn one_click_after_reset_is_not_sustained_typing() {
        let mut m = Refiner::new();
        let est = Estimate {
            keyboard: 1.,
            voice: 0.9,
            bands: [0.5; 54],
        };
        let mut step = |reset| {
            if reset {
                m.reset();
            }
            let mut g = [0.5; 64];
            m.apply(&est, 0.8, 0.8, &[1.; 64], &[0.; 64], &[0.5; 64], &mut g);
            assert!(g.iter().all(|v| (0.0..=1.0).contains(v)));
            g
        };
        assert_eq!(step(false), [0.5; 64]);
        for _ in 0..20 {
            step(false);
        }
        assert_ne!(step(false), [0.5; 64]);
        assert_eq!(step(true), [0.5; 64]);
    }
}
