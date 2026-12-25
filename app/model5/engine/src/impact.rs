//! Reduce bright attacks in the retained mic. Leave the randomized taps alone.
use super::{
    hybrid::{Hop, Scores, H},
    rise,
};

// The odd, symmetric FIR fits inside one aligned hop. Only the centre and right half
// of a 25-tap, Hann-windowed sinc at 3.8 kHz / 48 kHz is stored (end taps zero).
const KERNEL: [f32; 12] = [
    0.15649277,
    0.14756116,
    0.1230895,
    0.08923611,
    0.053889416,
    0.024109183,
    0.004101316,
    -0.0055598556,
    -0.007306267,
    -0.0049778335,
    -0.0020356744,
    -0.00035345726,
];
const SLICE: usize = 48; // 1 ms
const STEPS: usize = H / SLICE;

#[derive(Default)]
pub(super) struct Residual {
    typing_streak: u8,
    transient_cut: f32,
    quiet_hops: u8,
    energy: f32,
    brightness: f32,
    speech_hold: u8,
    warmup: u8,
    last_sample: f32,
    typing: f32,
    mix: f32,
}

impl Residual {
    pub(super) fn apply(&mut self, input: &Hop, dry: &mut Hop, df: Option<&Hop>, scores: Scores) {
        let Some(df) = df else {
            *self = Self::default();
            return;
        };
        let power = |x: &[f32]| x.iter().map(|a| a * a).sum::<f32>();
        let raw = power(input);
        let speech = power(df);
        let ratio = speech / (raw + 1e-12);
        self.speech_hold = self.speech_hold.saturating_sub(1);
        if ratio > 0.004 && speech > 0.00001 {
            self.speech_hold = 17;
        }
        self.warmup = self.warmup.saturating_add(1);
        self.typing = (self.typing * 0.90).max(scores.keyboard);

        // An open primary mask or periodic voice can contradict the separator
        // on a soft consonant. Avoid filtering a second time near the floor.
        let share = power(dry) / (raw + 1e-12);
        self.quiet_hops = if ratio < 0.003 || speech < 0.000001 {
            self.quiet_hops.saturating_add(1)
        } else {
            0
        };
        // The primary mask can mistake ringing keys for speech. Only
        // allow a partial cut on a much sharper attack when the separator
        // has found little voice for the past 130 ms, including this hop.
        let sharp_only = self.quiet_hops >= 13
            && self.speech_hold == 0
            && self.typing > 0.42
            && ratio < 0.0008
            && raw > 0.001
            && share > 0.01;
        let protect = self.warmup < 4
            || self.speech_hold > 0
            || ratio > 0.001
            || self.typing < 0.34
            || raw <= 0.001
            || share < 0.001
            || (scores.voice > 0.985 && share > 0.60)
            || (scores.unvoiced < 0.25
                && ((scores.voice > 0.93 && share > 0.45) || self.typing < 0.52));
        let caution = rise(scores.voice, 0.72, 0.985) * rise(share, 0.22, 0.78);
        let strength = rise(self.typing, 0.34, 0.65) * (1. - 0.60 * caution);
        // Shorter than a typical consonant, with an onset and a release
        // on the already buffered audio. This never schedules a new tap.
        let mut desired = [0f32; STEPS];
        for (i, block) in input.chunks_exact(SLICE).enumerate() {
            let level = power(block);
            let mut high = 0.;
            for &v in block {
                high += (v - self.last_sample).powi(2);
                self.last_sample = v;
            }
            // Compare with a short running background. Both energy and high
            // frequency content must jump. Update the background even on veto.
            if (!protect || sharp_only) && high > 0.0005 {
                let contrast = high / (self.brightness + 0.000002);
                let tilt = high / (level + 1e-14);
                let partial = if sharp_only {
                    0.52 * rise(tilt, 0.044, 0.135)
                        * rise(high, 0.003, 0.018)
                        * rise(contrast, 4., 12.)
                } else {
                    0.
                };
                let gain = if protect {
                    partial
                } else {
                    strength.max(partial)
                };
                let amount = gain
                    * rise(high, 0.0005, 0.006)
                    * rise(contrast, 2., 6.)
                    * rise(level / (self.energy + 0.00008), 1.2, 2.9)
                    * rise(tilt, 0.011, 0.049);
                if amount > 0. {
                    for (j, mix) in desired.iter_mut().enumerate().skip(i.saturating_sub(1)) {
                        *mix = mix.max(amount * (1. - rise(j as f32 - i as f32, 1., 10.)));
                    }
                }
            }
            self.brightness += 0.065 * (high - self.brightness);
            self.energy += 0.065 * (level - self.energy);
        }
        self.smooth(dry, &desired, protect && !sharp_only);
        // A ringing switch can also leave a short, lower-frequency peak.
        // Require persistent keyboard evidence in a voice-free gap before
        // touching that band. Missing separator output resets both counters.
        let confident = self.quiet_hops >= 14
            && self.speech_hold == 0
            && ratio < 0.001
            && scores.keyboard > 0.69
            && scores.unvoiced > 0.5
            && scores.voice < 0.9
            && share < 0.12
            && raw > 0.00015;
        self.typing_streak = if confident {
            self.typing_streak.saturating_add(1).min(24)
        } else if self.speech_hold > 0 || ratio > 0.005 || scores.unvoiced < 0.25 {
            0
        } else {
            self.typing_streak.saturating_sub(2)
        };
        let target = if self.typing_streak > 4
            && self.speech_hold == 0
            && ratio < 0.0001
            && scores.unvoiced > 0.5
            && scores.keyboard > 0.52
            && share < 0.35
            && scores.voice < 0.82
        {
            let peak = input.iter().fold(0f32, |m, x| m.max(x.abs()));
            let crest = peak / (raw / H as f32 + 1e-12).sqrt();
            0.9 * rise(self.typing_streak as f32, 4., 9.)
                * (1. - rise(share, 0.13, 0.35))
                * rise(crest, 3.8, 5.8)
        } else {
            0.
        };
        self.damp_transient(dry, target);
    }

    fn damp_transient(&mut self, dry: &mut Hop, target: f32) {
        let start = self.transient_cut;
        if target == 0. && start == 0. {
            return;
        }
        // Fade over ~1.7 ms on attack, recover within 1.5 ms on a veto.
        // Smaller changes inside a typing run can relax over the whole hop.
        let ramp = if target > start {
            80
        } else if target == 0. {
            72
        } else {
            H
        };
        for (i, sample) in dry.iter_mut().enumerate() {
            let t = ((i + 1) as f32 / ramp as f32).min(1.);
            *sample *= 1. - (start + (target - start) * t);
        }
        self.transient_cut = target;
    }

    fn smooth(&mut self, dry: &mut Hop, desired: &[f32; STEPS], veto: bool) {
        if self.mix < 0.0001 && desired.iter().all(|&s| s == 0.) {
            self.mix = 0.;
            return;
        }
        let source = *dry;
        for (i, block) in dry.chunks_exact_mut(SLICE).enumerate() {
            let target = if veto {
                0.
            } else {
                desired[i].max(self.mix * 0.78)
            };
            if target == 0. && self.mix == 0. {
                continue;
            }
            for (j, y) in block.iter_mut().enumerate() {
                let pos = i * SLICE + j;
                // Taper at hop boundaries. Clamp indices within this hop.
                let edge = pos.min(H - 1 - pos);
                if edge == 0 {
                    continue;
                }
                let ramp = (j + 1) as f32 / SLICE as f32;
                let mix = (self.mix + (target - self.mix) * ramp) * rise(edge as f32, 0., 12.);
                let mut low = source[pos] * KERNEL[0];
                for (k, &weight) in KERNEL.iter().enumerate().skip(1) {
                    low += weight * (source[pos.saturating_sub(k)] + source[(pos + k).min(H - 1)]);
                }
                *y += mix * (low - *y);
            }
            self.mix = target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const QUIET: Hop = [0.; H];
    const KEYS: Scores = Scores {
        keyboard: 0.96,
        voice: 0.15,
        unvoiced: 1.,
        base_playing: false,
        texture_mix: 1.,
    };

    fn primed() -> Residual {
        let mut p = Residual::default();
        for _ in 0..5 {
            p.apply(&QUIET, &mut [0.; H], Some(&QUIET), Scores::default());
        }
        p
    }
    fn tick() -> Hop {
        let mut x = QUIET;
        x[3 * SLICE + 10] = 0.25;
        x[3 * SLICE + 11] = -0.22;
        x
    }
    #[test]
    fn isolated_attack_softens_before_a_full_burst() {
        let x = tick();
        let mut y = x;
        primed().apply(&x, &mut y, Some(&QUIET), KEYS);
        let peak = |v: &Hop| v.iter().map(|s| s.abs()).fold(0f32, f32::max);
        assert!(peak(&y) < peak(&x) * 0.4);
        assert_eq!(y[..2 * SLICE], x[..2 * SLICE]);
        assert_eq!(y[5 * SLICE..], x[5 * SLICE..]);
    }

    #[test]
    fn speech_protection_and_low_level_bypass() {
        let x = tick();
        for (scores, df, gain) in [
            (KEYS, x, 1.),
            (
                Scores {
                    voice: 0.95,
                    unvoiced: 0.,
                    ..KEYS
                },
                QUIET,
                1.,
            ),
            (
                Scores {
                    keyboard: 0.,
                    ..KEYS
                },
                QUIET,
                1.,
            ),
            (KEYS, QUIET, 0.01),
        ] {
            let mut dry = x.map(|v| v * gain);
            let original = dry;
            primed().apply(&x, &mut dry, Some(&df), scores);
            assert_eq!(dry, original);
        }
    }

    #[test]
    fn ambiguous_attacks_need_a_quiet_history_and_stay_partially_audible() {
        let ringing = Scores {
            voice: 1.,
            unvoiced: 0.,
            ..KEYS
        };
        let x = tick();
        let mut y = x;
        let mut p = primed();
        p.apply(&x, &mut y, Some(&QUIET), ringing);
        assert_eq!(y, x);
        for _ in 0..15 {
            p.apply(&QUIET, &mut [0.; H], Some(&QUIET), Scores::default());
        }
        p.apply(&x, &mut y, Some(&QUIET), ringing);
        let i = 3 * SLICE + 10;
        assert!(y[i] < x[i] && y[i] > x[i] * 0.40);
        p.apply(&x, &mut y, Some(&x), ringing);
        assert_eq!(p.quiet_hops, 0);
        y = x;
        p.apply(&x, &mut y, Some(&QUIET), ringing);
        assert_eq!(y, x);
    }

    #[test]
    fn speech_resumes_and_missing_worker_cannot_carry_a_mask() {
        let x = tick();
        let mut p = primed();
        let mut dry = x;
        p.apply(&x, &mut dry, Some(&QUIET), KEYS);
        assert!(p.mix > 0.);
        let voiced = std::array::from_fn(|i| 0.04 * (i as f32 * 0.3).sin());
        dry = voiced;
        p.apply(&voiced, &mut dry, Some(&voiced), KEYS);
        assert_eq!(dry[SLICE..], voiced[SLICE..]);
        for _ in 0..16 {
            let mut dry = x;
            p.apply(&x, &mut dry, Some(&QUIET), KEYS);
            assert_eq!(dry, x);
        }
        p = primed();
        p.apply(&x, &mut dry, Some(&QUIET), KEYS);
        dry = x;
        p.apply(&x, &mut dry, None, KEYS);
        assert_eq!(dry, x);
        assert_eq!((p.warmup, p.mix, p.typing), (0, 0., 0.));
    }

    #[test]
    fn symmetric_filter_preserves_dc_and_boundaries_without_extra_delay() {
        let mut p = primed();
        let mut dc = [0.012; H];
        p.smooth(&mut dc, &[1.; STEPS], false);
        assert!(dc.iter().all(|s| (*s - 0.012).abs() < 1e-7));
        let mut x = QUIET;
        x[0] = 0.25;
        x[H / 2] = 0.5;
        x[H - 1] = -0.25;
        p.smooth(&mut x, &[1.; STEPS], false);
        assert_eq!((x[0], x[H - 1]), (0.25, -0.25));
        for i in 1..KERNEL.len() {
            assert_eq!(x[H / 2 - i], x[H / 2 + i]);
            assert!(x[H / 2] > x[H / 2 + i]);
        }
    }

    #[test]
    fn low_band_needs_a_run_and_a_peak_and_releases_on_voice() {
        let mut p = primed();
        let x = tick();
        let residual = x.map(|v| v * 0.2);
        for _ in 0..12 {
            p.apply(&x, &mut residual.clone(), Some(&QUIET), KEYS);
            assert_eq!(p.transient_cut, 0.);
        }
        let steady = [0.02; H];
        for _ in 0..12 {
            let mut y = steady.map(|v| v * 0.2);
            p.apply(&steady, &mut y, Some(&QUIET), KEYS);
            assert_eq!(p.transient_cut, 0.);
        }
        p.apply(&x, &mut residual.clone(), Some(&QUIET), KEYS);
        assert!(p.transient_cut > 0.8);
        let mut y = steady;
        p.apply(&steady, &mut y, Some(&steady), KEYS);
        assert_eq!((p.transient_cut, p.typing_streak), (0., 0));
        assert_eq!(y[72..], steady[72..]);
    }

    #[test]
    fn missing_frame_clears_transient_and_run_before_reentry() {
        let mut p = primed();
        let x = tick();
        let mut y = x;
        for _ in 0..25 {
            y = x.map(|v| v * 0.2);
            p.apply(&x, &mut y, Some(&QUIET), KEYS);
        }
        assert!(p.transient_cut > 0.);
        let before = y;
        p.apply(&x, &mut y, None, KEYS);
        assert_eq!(before, y);
        assert_eq!((p.transient_cut, p.typing_streak), (0., 0));
        p.apply(&x, &mut y, Some(&QUIET), KEYS);
        assert_eq!(before, y);
    }
}
