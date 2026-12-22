//! Temporal and spectral continuity of the speech estimate.
//!
//! The per-hop gates in `lib.rs` are instantaneous and multiply together, so a
//! single collapsed frame flag can silence a syllable that every band mask
//! still supports. This stage runs after them and may only raise a band gain.
//! It never lowers one, and with no speech anchor it is bit-transparent, so
//! keyboard-only audio keeps exactly the attenuation of the gate chain.
//!
//! Three floors are combined, all scaled by a frame-level speech anchor:
//! * pass:  the learned masks, fused as a product of experts in the odds
//!          domain and smoothed over neighboring bands, agree on speech now.
//!          This carries onsets without waiting for frame-level flags.
//! * hold:  the band recently carried trusted speech. The gain is bounded so
//!          the band emits at most the predicted (decaying) speech power, so
//!          an impact landing on a held band cannot pass more than the speech
//!          level that preceded it.
//! * open:  established speech with no sign of typing keeps a broadband floor
//!          through short dips of the speech flag.
//!
//! Only aggregate band statistics are used. No samples, keys or timing of
//! individual keystrokes are inspected or stored.
use super::rise;

/// Decay of the predicted speech power per 10 ms hop (about -1.7 dB).
const DECAY: f32 = 0.68;

pub(super) struct Cues {
    /// Frame-level probability that speech is present.
    pub voice: f32,
    /// Frame-level probability that typing is present.
    pub keyboard: f32,
    /// Agreement of the energy-weighted mask score and the speech flag.
    pub joint: f32,
}

pub(super) struct Trajectory {
    belief: [f32; 64],
    energy: [f32; 64],
    anchor: f32,
    mature: f32,
    typing: f32,
}

/// Product of two experts in the odds domain. Agreement is kept, a confident
/// rejection by either expert pulls the result down symmetrically.
fn fuse(a: f32, b: f32) -> f32 {
    let a = a.clamp(1e-4, 1. - 1e-4);
    let b = b.clamp(1e-4, 1. - 1e-4);
    let yes = (a * b).sqrt();
    let no = ((1. - a) * (1. - b)).sqrt();
    yes / (yes + no)
}

impl Trajectory {
    pub fn new() -> Self {
        Self {
            belief: [0.; 64],
            energy: [0.; 64],
            anchor: 0.,
            mature: 0.,
            typing: 0.,
        }
    }

    pub fn reset(&mut self) {
        self.belief.fill(0.);
        self.energy.fill(0.);
        self.anchor = 0.;
        self.mature = 0.;
        self.typing = 0.;
    }

    /// Raise `gains` where speech is supported. `mask` is the fused 64-band
    /// speech mask, `bands` the overlap model's estimate for the lowest
    /// `bands.len()` bands, `powers` the mean bin power of each band.
    pub fn refine(
        &mut self,
        cues: &Cues,
        mask: &[f32; 64],
        bands: &[f32],
        powers: &[f32; 64],
        gains: &mut [f32; 64],
    ) {
        // Above the overlap model's range, borrow its top bands as a prior.
        let known = bands.len().min(64);
        let tail = &bands[known.saturating_sub(6)..known];
        let top = if tail.is_empty() {
            0.
        } else {
            tail.iter().sum::<f32>() / tail.len() as f32
        };
        let mut mixed = [0.; 64];
        let mut count = 0.;
        for j in 0..64 {
            let other = if j < known { bands[j] } else { top };
            mixed[j] = fuse(mask[j], other);
            // 100 Hz to 5 kHz, one vote per band. Unlike an energy-weighted
            // score this is not dominated by a loud impact over weak speech.
            if (2..50).contains(&j) {
                count += rise(mixed[j], 0.5, 0.85);
            }
        }
        let count = count / 48.;
        let impact = rise(cues.keyboard, 0.70, 0.98);
        let evidence = (rise(cues.voice, 0.30, 0.85) * rise(count, 0.06, 0.26))
            .max(cues.joint)
            .clamp(0., 1.);

        // Maturity grows with consecutive evidence. A brief false alarm is
        // released within a few hops; established speech lingers.
        if evidence > 0.3 {
            self.mature = (self.mature + 0.125 * evidence).min(1.);
        } else {
            self.mature = (self.mature - 0.03).max(0.);
        }
        if evidence > self.anchor {
            // During typing, new speech needs a second hop to open fully.
            let rate = (0.35 + 0.65 * evidence) * (1. - 0.5 * impact * (1. - self.mature));
            self.anchor += rate * (evidence - self.anchor);
        } else {
            self.anchor = evidence.max(self.anchor * (0.70 + 0.26 * self.mature));
            if self.anchor < 0.02 {
                self.anchor = 0.;
            }
        }
        self.typing = rise(cues.keyboard, 0.04, 0.40).max(self.typing * 0.95);
        if self.typing < 1e-3 {
            self.typing = 0.;
        }
        let anchor = self.anchor;
        let free = 1. - self.typing;
        let open = 0.9 * self.mature * free * free;

        for j in 0..64 {
            let near = 0.6 * mixed[j] + 0.2 * (mixed[j.saturating_sub(1)] + mixed[(j + 1).min(63)]);
            let belief = &mut self.belief[j];
            if near > *belief {
                *belief += (0.55 + 0.45 * near) * (near - *belief);
            } else {
                *belief = near.max(*belief * 0.82);
                if *belief < 1e-6 {
                    *belief = 0.;
                }
            }
            let power = powers[j];
            let predicted = DECAY * self.energy[j];
            let pass = rise(near, 0.30, 0.75) * near.powf(0.6);
            let bound = (predicted / (power + 1e-12)).min(1.).sqrt();
            let hold = rise(*belief, 0.25, 0.70) * bound;
            let floor = (anchor * pass.max(hold).max(open)).min(1.);
            if floor > gains[j] {
                gains[j] = floor;
            }
            // Only speech that the masks support now refreshes the prediction,
            // so a held band fades instead of sustaining itself.
            let trust = anchor * rise(near, 0.25, 0.65);
            let next = predicted.max(gains[j] * gains[j] * power * trust);
            self.energy[j] = if next < 1e-20 { 0. } else { next };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: f32 = 0.01;

    /// Speech in bands 0..32, rejected above.
    fn speech_mask() -> [f32; 64] {
        std::array::from_fn(|j| if j < 32 { 0.95 } else { 0.03 })
    }

    fn step(
        t: &mut Trajectory,
        voice: f32,
        keyboard: f32,
        mask: &[f32; 64],
        power: f32,
    ) -> [f32; 64] {
        let mut gains = [LEGACY; 64];
        let cues = Cues {
            voice,
            keyboard,
            joint: 0.,
        };
        t.refine(&cues, mask, &mask[..54], &[power; 64], &mut gains);
        gains
    }

    #[test]
    fn transparent_without_speech_anchor() {
        let mut t = Trajectory::new();
        let high = [0.95; 64];
        let low = [0.03; 64];
        for i in 0..60 {
            // Confident bands without a speech flag, then a speech flag
            // without any supporting band: neither may change a gain.
            let g = if i % 2 == 0 {
                step(&mut t, 0., 0.99, &high, 1.)
            } else {
                step(&mut t, 0.99, 0.99, &low, 1.)
            };
            assert_eq!(g, [LEGACY; 64]);
        }
        assert_eq!(t.anchor, 0.);
        assert!(t.energy.iter().all(|&e| e == 0.));
    }

    #[test]
    fn onset_opens_supported_bands_only() {
        let mask = speech_mask();
        // No typing: a confident onset opens on its first hop.
        let mut t = Trajectory::new();
        let g = step(&mut t, 0.95, 0., &mask, 1.);
        assert!(g[10] > 0.9, "{}", g[10]);
        // Loud typing: partial on the first hop, complete shortly after.
        let mut t = Trajectory::new();
        let g = step(&mut t, 0.95, 0.9, &mask, 1.);
        assert!(g[10] > 0.3 && g[10] < 0.75, "{}", g[10]);
        assert_eq!(g[45], LEGACY);
        let mut g = g;
        for _ in 0..12 {
            g = step(&mut t, 0.95, 0.9, &mask, 1.);
        }
        assert!(g[10] > 0.9, "{}", g[10]);
        assert_eq!(g[45], LEGACY);
        assert_eq!(g[60], LEGACY);
        assert!(g.iter().all(|&x| (0. ..=1.).contains(&x)));
    }

    #[test]
    fn isolated_false_alarm_fades_but_established_speech_holds() {
        let mask = speech_mask();
        let none = [0.03; 64];
        // One hop of evidence, as from a misjudged impact.
        let mut t = Trajectory::new();
        step(&mut t, 0.95, 0.9, &mask, 1.);
        let mut g = step(&mut t, 0., 0.9, &none, 1.);
        assert!(g[10] < 0.3, "{}", g[10]);
        for _ in 0..4 {
            g = step(&mut t, 0., 0.9, &none, 1.);
        }
        assert!(g[10] < 0.03, "{}", g[10]);
        for _ in 0..12 {
            step(&mut t, 0., 0.9, &none, 1.);
        }
        assert_eq!(t.anchor, 0.);
        assert_eq!(step(&mut t, 0., 0.9, &none, 1.), [LEGACY; 64]);

        // The same collapse after 300 ms of speech keeps the syllable.
        let mut t = Trajectory::new();
        for _ in 0..30 {
            step(&mut t, 0.95, 0.9, &mask, 1.);
        }
        let g = step(&mut t, 0., 0.9, &none, 1.);
        assert!(g[10] > 0.6, "{}", g[10]);
        assert_eq!(g[45], LEGACY);
    }

    #[test]
    fn held_band_never_emits_more_than_the_preceding_speech() {
        let mask = speech_mask();
        let none = [0.03; 64];
        let mut t = Trajectory::new();
        let mut before = [0.; 64];
        for _ in 0..30 {
            before = step(&mut t, 0.95, 0.9, &mask, 1.);
        }
        // An impact 20 dB above the speech lands while every flag collapses.
        let mut last = f32::MAX;
        for _ in 0..8 {
            let g = step(&mut t, 0., 0.99, &none, 100.);
            let emitted = g[10] * g[10] * 100.;
            assert!(emitted <= before[10] * before[10], "{emitted}");
            assert!(emitted <= last);
            last = emitted;
        }
        let mut t = Trajectory::new();
        for _ in 0..30 {
            step(&mut t, 0.95, 0.9, &mask, 1.);
        }
        let g = step(&mut t, 0., 0.99, &none, 100.);
        assert!(g[10] > 0.05 && g[10] < 0.1, "{}", g[10]);
    }

    #[test]
    fn clean_speech_keeps_a_broadband_floor_until_typing_appears() {
        let mask = speech_mask();
        let mut t = Trajectory::new();
        let mut g = [0.; 64];
        for _ in 0..30 {
            g = step(&mut t, 0.95, 0., &mask, 1.);
        }
        assert!(g[45] > 0.85, "{}", g[45]);
        // A dip of the speech flag does not close it.
        let g = step(&mut t, 0., 0., &[0.03; 64], 1.);
        assert!(g[45] > 0.7, "{}", g[45]);
        // Typing does, at once, in bands without speech support.
        let g = step(&mut t, 0.95, 0.9, &mask, 1.);
        assert_eq!(g[45], LEGACY);
    }

    #[test]
    fn reset_matches_a_new_instance() {
        let mask = speech_mask();
        let mut a = Trajectory::new();
        let mut b = Trajectory::new();
        for i in 0..40 {
            step(&mut a, 0.9, (i % 3) as f32 * 0.4, &mask, 1. + i as f32);
        }
        a.reset();
        for i in 0..40 {
            let k = (i % 5) as f32 * 0.2;
            assert_eq!(
                step(&mut a, 0.8, k, &mask, 2.),
                step(&mut b, 0.8, k, &mask, 2.)
            );
        }
    }
}
