//! Supplement the shared model only when repeated transients leak through.
//! A tap generator with a separate clock keeps this layer independent of the
//! primary bed. Both its gain and the mic gain use the aligned separator hop.
use super::{
    hybrid::{Hop, Scores, H},
    rise, Texture,
};

const HOPS_PER_BLOCK: u8 = 10; // 100 ms at 48 kHz
const SPEECH_HOLD_BLOCKS: u8 = 26;
const QUIET_HOPS: u8 = 22;
const START_WINDOW_HOPS: u8 = 110;
const DIGITAL_SILENCE_HOPS: u8 = 3;

#[derive(Default)]
struct Block {
    hops: u8,
    veto: bool,
    energy: f32,
    speech: f32,
    residual: f32,
    peak: f32,
    keyboard: f32,
    voice: f32,
    unvoiced: f32,
}

#[derive(Default)]
struct Evidence {
    block: Block,
    // One bit per 100 ms block. Loudness never schedules a tap.
    recent: u8,
    strong: u8,
    quick: u8,
    // Texture votes survive brief, ambiguous openings of the mic.
    // Clear them on periodic speech or a positive separator result.
    texture_votes: u8,
    quiet: u8, // consecutive eligible blocks
    speech_hold: u8,
    remaining: u8, // confirmed, in 10 ms hops
    early: u8,     // texture-only, in 10 ms hops
    target: f32,
    voice: f32,
    passthrough: f32,
    silence: u8,
    open: u8,
    room: u8,
    start_window: u8,
}

impl Evidence {
    fn cancel(&mut self) {
        self.texture_votes = 0;
        self.cancel_mask();
    }

    fn cancel_mask(&mut self) {
        self.quiet = 0;
        self.recent = 0;
        self.strong = 0;
        self.quick = 0;
        self.remaining = 0;
        self.early = 0;
        self.target = 0.;
    }

    fn vote(&mut self) {
        let b = std::mem::take(&mut self.block);
        let n = HOPS_PER_BLOCK as f32;
        let rms = (b.energy / (n * H as f32)).sqrt();
        self.speech_hold = self.speech_hold.saturating_sub(1);
        if b.veto || b.speech > 0.025 * b.energy || rms < 0.00018 {
            if b.speech > 0.055 * b.energy && rms > 0.00018 {
                self.speech_hold = SPEECH_HOLD_BLOCKS;
            }
            self.cancel();
            return;
        }
        let residual = b.residual / b.energy;
        // The separator can miss a quiet speaker under louder keys. Don't
        // reuse earlier votes when the primary speech mask has reopened.
        let voice = b.voice / n;
        let keyboard = b.keyboard / n;
        let impact = residual > 0.002
            && residual < 0.45
            && b.peak > 5.2 * rms
            && b.speech < 0.003 * b.energy
            && keyboard > 0.78
            && b.unvoiced > n * 0.8
            && voice < 0.91;
        self.texture_votes = (self.texture_votes << 1) | u8::from(impact);
        if (residual > 0.55 && voice > 0.65) || voice > 0.94 {
            self.cancel_mask();
            return;
        }
        self.quiet = self.quiet.saturating_add(1);
        let transient = rms > 0.00032
            && residual > 0.001
            && b.speech < 0.008 * b.energy
            && b.peak > 3.7 * rms
            && keyboard > 0.54
            && b.unvoiced > 0.75 * n;
        let typing = transient && residual < 0.4 && voice < 0.9;
        let strong = typing && b.peak > 7.5 * rms && keyboard > 0.70 && b.speech < 0.003 * b.energy;
        let quick = transient
            && residual > 0.007
            && residual < 0.55
            && b.peak > 4.3 * rms
            && keyboard > 0.64
            && b.speech < 0.005 * b.energy
            && voice < 0.92;
        self.recent = (self.recent << 1) | u8::from(typing);
        self.strong = (self.strong << 1) | u8::from(strong);
        self.quick = (self.quick << 1) | u8::from(quick);
        // A short burst can restore a little texture, never attenuate the mic.
        let early = quick && (self.quick & 0b111).count_ones() >= 2 && self.start_window > 0;
        let repeated = self.speech_hold == 0 && self.recent.count_ones() >= 6;
        let confirmed = typing && self.quiet >= 12 && (repeated || self.strong.count_ones() >= 5);
        // Until the mic vote is conclusive, sustained transients can
        // only add a subdued texture. Never suppress speech on this path.
        let sustained =
            quick && self.speech_hold == 0 && self.texture_votes.count_ones() >= 4 && impact;
        if early || sustained || confirmed {
            if confirmed {
                self.remaining = 22;
            } else {
                self.early = 14;
            }
            let uncertainty = rise(residual, 0.04, 0.40);
            let level = (rms * 145.).min(4.) * (1. - 0.62 * uncertainty);
            self.target = if self.target == 0. {
                level
            } else {
                self.target + 0.28 * (level - self.target)
            };
        }
    }

    fn observe(&mut self, input: &Hop, dry: &Hop, df: &Hop, scores: Scores) -> f32 {
        let energy = |x: &Hop| x.iter().map(|s| s * s).sum::<f32>();
        let original = energy(input);
        let speech = energy(df);
        let ratio = speech / (original + 1e-12);
        // Arm the short path only after 220 ms below roughly -54 dBFS.
        // The shorter digital-silence threshold is for gating tails only.
        self.room = if original < 0.002 {
            self.room.saturating_add(1)
        } else {
            0
        };
        self.start_window = if self.room >= QUIET_HOPS {
            START_WINDOW_HOPS
        } else {
            self.start_window.saturating_sub(1)
        };
        self.remaining = self.remaining.saturating_sub(1);
        self.early = self.early.saturating_sub(1);
        self.silence = if original < 1e-6 {
            self.silence.saturating_add(1)
        } else {
            0
        };
        self.voice += 0.28 * (scores.voice - self.voice);
        let b = &mut self.block;
        b.hops += 1;
        b.energy += original;
        b.speech += speech;
        let residual = energy(dry);
        // The separator can return silence over soft speech. A high, sustained
        // voice score with an open primary mask is independent contrary evidence.
        let fraction = (residual / (original + 1e-12)).min(1.);
        self.passthrough += 0.18 * (fraction - self.passthrough);
        b.residual += residual;
        b.peak = input.iter().fold(b.peak, |m, x| m.max(x.abs()));
        b.keyboard += scores.keyboard;
        b.voice += scores.voice;
        b.unvoiced += scores.unvoiced;
        if b.hops == HOPS_PER_BLOCK {
            self.vote();
        }

        let passes_speech = residual > 0.45 * original && scores.voice > 0.78;
        self.open = if passes_speech {
            self.open.saturating_add(1)
        } else {
            0
        };
        let speech_now = ratio > 0.12 && speech > 0.00008;
        if speech_now {
            self.speech_hold = SPEECH_HOLD_BLOCKS;
        }
        if speech_now || scores.unvoiced < 0.25 {
            if self.block.hops > 0 && original > 0.002 {
                self.block.veto = true;
            }
            if speech_now && self.open >= 3 {
                self.start_window = 0;
                self.room = 0;
            }
            self.cancel();
            return 1.;
        }
        if self.open >= 3 {
            self.cancel_mask();
            return 1.;
        }
        if self.silence >= DIGITAL_SILENCE_HOPS {
            self.cancel();
            return 1.;
        }
        if self.remaining == 0 && self.early == 0 {
            self.target = 0.;
        }
        let ambiguous = rise(self.voice, 0.66, 0.82) * rise(self.passthrough, 0.09, 0.24);
        rise(ratio, 0.008, 0.08).max(ambiguous)
    }
}

pub(super) struct Burst {
    evidence: Evidence,
    texture: Texture,
    attenuation: f32,
    gain: f32,
    tail: f32,
}
impl Default for Burst {
    fn default() -> Self {
        Self {
            evidence: Evidence::default(),
            texture: Texture::new(),
            attenuation: 0.,
            gain: 0.,
            tail: 1.,
        }
    }
}

impl Burst {
    pub(super) fn reset(&mut self) {
        self.evidence = Evidence::default();
        self.texture.reset();
        self.attenuation = 0.;
        self.gain = 0.;
        self.tail = 1.;
    }

    pub(super) fn process(
        &mut self,
        input: &Hop,
        dry: &mut Hop,
        df: Option<&Hop>,
        scores: Scores,
        bed: &mut Hop,
    ) {
        let Some(voice) = df else {
            self.reset();
            return;
        };
        let speech = self.evidence.observe(input, dry, voice, scores);
        let confirmed = self.evidence.remaining != 0;
        let protect = speech.max(rise(self.evidence.voice.max(scores.voice), 0.64, 0.88));
        let target = if confirmed { 0.66 * (1. - protect) } else { 0. };
        let next = if target > self.attenuation {
            self.attenuation + 0.45 * (target - self.attenuation)
        } else {
            target
        };
        if next > 0. || self.attenuation > 0. {
            // Give the leading consonant back within 2 ms on a speech veto.
            let ramp = if protect >= 0.95 { 96. } else { H as f32 };
            for (i, x) in dry.iter_mut().enumerate() {
                let t = ((i + 1) as f32 / ramp).min(1.);
                *x *= 1. - (self.attenuation + (next - self.attenuation) * t);
            }
        }
        self.attenuation = next;
        let target = if scores.base_playing || self.evidence.target == 0. {
            0.
        } else {
            // Longer typing is heard only intermittently once the speech gate
            // is applied. Recover level on confident, strongly masked blocks.
            let strength = if confirmed {
                1. + 1.5 * (1. - rise(self.evidence.passthrough, 0.08, 0.30))
            } else {
                // Limit extra taps when the speech mask is undecided, even
                // if separated speech is near zero.
                0.72 * (1. - 0.75 * rise(self.evidence.voice, 0.57, 0.81))
            };
            let caution = rise(self.evidence.voice, 0.78, 0.98);
            (self.evidence.target * strength).min(4.)
                * (1. - speech)
                * (1. - 0.96 * caution)
                * scores.texture_mix
        };
        // Stop a previously scheduled release tap from sounding on silence.
        let tail = if self.evidence.silence >= DIGITAL_SILENCE_HOPS {
            0.
        } else {
            1.
        };
        if self.tail != tail || tail == 0. {
            for (i, x) in bed.iter_mut().enumerate() {
                *x *= self.tail + (tail - self.tail) * (i + 1) as f32 / H as f32;
            }
            self.tail = tail;
        }
        if self.gain == 0. && target == 0. {
            return;
        }
        let speed = if target > self.gain {
            0.001
        } else if speech >= 0.95 {
            0.018
        } else {
            0.002
        };
        for (out, mic) in bed.iter_mut().zip(dry.iter()) {
            self.gain += speed * (target - self.gain);
            let tap = self.texture.sample(target > 0., false) * self.gain;
            let headroom = (0.985 - (*out + *mic).abs()).clamp(0., 0.18);
            *out += tap.clamp(-headroom, headroom);
        }
        if target == 0. && self.gain < 1e-7 {
            self.gain = 0.;
            self.texture.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SILENCE: Hop = [0.; H];
    const TYPING: Scores = Scores {
        keyboard: 0.95,
        voice: 0.1,
        unvoiced: 1.,
        texture_mix: 1.,
        base_playing: false,
    };

    fn click() -> Hop {
        let mut x = SILENCE;
        x[..4].fill(0.1);
        x
    }
    fn setup() -> Burst {
        let mut b = Burst::default();
        b.texture = Texture::seeded(17);
        b
    }
    fn typing_hop(b: &mut Burst, x: Hop) -> (Hop, Hop) {
        let mut dry = x.map(|s| s * 0.25);
        let mut bed = SILENCE;
        b.process(&x, &mut dry, Some(&SILENCE), TYPING, &mut bed);
        (dry, bed)
    }
    fn started() -> Burst {
        let mut b = setup();
        let x = click();
        for i in 0..119 {
            let (dry, bed) = typing_hop(&mut b, x);
            assert_eq!(dry, x.map(|s| s * 0.25));
            if i < 39 {
                assert_eq!(bed, SILENCE);
            }
        }
        let (dry, _) = typing_hop(&mut b, x);
        assert!(dry[3] < x[3] * 0.25 && dry[3] > 0.);
        assert!(b.attenuation > 0. && b.gain > 0.);
        b
    }

    #[test]
    fn short_burst_after_quiet_adds_texture_without_attenuating_the_mic() {
        let mut b = setup();
        for _ in 0..30 {
            typing_hop(&mut b, SILENCE);
        }
        let mut audible = false;
        for i in 0..60 {
            let (dry, bed) = typing_hop(&mut b, click());
            assert_eq!(dry, click().map(|s| s * 0.25));
            if i < 19 {
                assert_eq!(bed, SILENCE);
            }
            audible |= bed != SILENCE;
        }
        assert!(audible);
    }

    #[test]
    fn speech_cancels_burst_at_every_phase_and_does_not_reuse_votes() {
        for phase in 0..HOPS_PER_BLOCK {
            let mut b = started();
            for _ in 0..phase {
                typing_hop(&mut b, click());
            }
            let spoken = [0.01; H];
            let mut dry = spoken;
            b.process(&spoken, &mut dry, Some(&spoken), TYPING, &mut [0.; H]);
            assert_eq!(b.attenuation, 0.);
            assert_eq!(dry[95..], spoken[95..]);
            for _ in 0..100 {
                assert_eq!(typing_hop(&mut b, click()).0, click().map(|s| s * 0.25));
            }
        }
    }

    #[test]
    fn periodic_speech_and_a_reopened_mic_stop_recovery_even_when_df_misses_them() {
        for (scores, hops) in [
            (
                Scores {
                    unvoiced: 0.,
                    ..TYPING
                },
                1,
            ),
            (
                Scores {
                    voice: 0.86,
                    ..TYPING
                },
                3,
            ),
        ] {
            let mut b = started();
            for _ in 0..hops {
                b.process(&click(), &mut click(), Some(&SILENCE), scores, &mut [0.; H]);
            }
            assert_eq!(b.evidence.remaining, 0);
            assert_eq!(b.attenuation, 0.);
        }
    }

    #[test]
    fn weak_transients_must_wait_after_speech() {
        let mut b = setup();
        b.process(&click(), &mut click(), Some(&click()), TYPING, &mut [0.; H]);
        let mut x = SILENCE;
        x[..20].fill(0.1);
        for _ in 0..240 {
            typing_hop(&mut b, x);
            assert_eq!(b.attenuation, 0.);
        }
        for _ in 0..40 {
            typing_hop(&mut b, x);
        }
        assert!(b.attenuation > 0.);
    }

    #[test]
    fn missing_worker_keeps_both_base_signals_and_drops_stale_votes() {
        let mut b = started();
        let mut dry = click();
        let mut bed = [0.002; H];
        b.process(&click(), &mut dry, None, TYPING, &mut bed);
        assert_eq!(dry, click());
        assert_eq!(bed, [0.002; H]);
        assert_eq!(b.gain, 0.);
        for i in 0..100 {
            let (mic, bed) = typing_hop(&mut b, click());
            assert_eq!(mic, click().map(|s| s * 0.25));
            if i < 39 {
                assert_eq!(bed, SILENCE);
            }
        }
    }

    #[test]
    fn requires_transients_and_both_estimators() {
        for (input, voice, scores) in [
            (SILENCE, SILENCE, TYPING),
            ([0.01; H], SILENCE, TYPING),
            (click(), click(), TYPING),
            (
                click(),
                SILENCE,
                Scores {
                    unvoiced: 0.,
                    ..TYPING
                },
            ),
            (
                click(),
                SILENCE,
                Scores {
                    keyboard: 0.1,
                    ..TYPING
                },
            ),
            (
                click(),
                SILENCE,
                Scores {
                    voice: 0.99,
                    ..TYPING
                },
            ),
        ] {
            let mut b = setup();
            for _ in 0..350 {
                let mut dry = input.map(|s| s * 0.25);
                let mut bed = SILENCE;
                b.process(&input, &mut dry, Some(&voice), scores, &mut bed);
                assert_eq!(dry, input.map(|s| s * 0.25));
                assert_eq!(bed, SILENCE);
            }
        }
    }

    #[test]
    fn already_suppressed_typing_and_active_base_taps_do_not_trigger_a_second_layer() {
        for (scale, base_playing) in [(0.01, false), (0.25, true)] {
            let mut b = setup();
            for _ in 0..350 {
                let quiet = click().map(|s| s * scale);
                let mut dry = quiet;
                let mut bed = SILENCE;
                b.process(
                    &click(),
                    &mut dry,
                    Some(&SILENCE),
                    Scores {
                        base_playing,
                        ..TYPING
                    },
                    &mut bed,
                );
                assert_eq!(bed, SILENCE);
                if !base_playing {
                    assert_eq!(dry, quiet);
                }
            }
        }
    }

    #[test]
    fn silence_fades_the_release_and_restores_the_primary_layer_smoothly() {
        let mut b = setup();
        for n in 0..5 {
            let mut bed = [0.01; H];
            b.process(&SILENCE, &mut [0.; H], Some(&SILENCE), TYPING, &mut bed);
            if n < 2 {
                assert_eq!(bed, [0.01; H]);
            }
            if n == 2 {
                assert!(bed[0] > 0.009 && bed[H - 1] == 0.);
            }
            if n > 2 {
                assert_eq!(bed, SILENCE);
            }
        }
        let mut bed = [0.01; H];
        b.process(&click(), &mut click(), Some(&SILENCE), TYPING, &mut bed);
        assert!(bed[0] < 0.001 && bed[H - 1] == 0.01);
    }

    #[test]
    fn modes_share_the_same_mic_and_reset_clears_recovery() {
        let mut modes = [crate::Processor::new(true), crate::Processor::new(false)];
        for p in &mut modes {
            p.burst.texture = Texture::seeded(17);
        }
        let mut energy = [0.; 2];
        let mut mix = [0.; 2];
        for _ in 0..200 {
            let mut mic = [click().map(|s| s * 0.25); 2];
            for (i, p) in modes.iter_mut().enumerate() {
                let scores = Scores {
                    texture_mix: p.ready_scores().texture_mix,
                    ..TYPING
                };
                let mut bed = SILENCE;
                p.finish_hop(
                    &click(),
                    &mut mic[i],
                    Some(&SILENCE),
                    &mut mix[i],
                    scores,
                    &mut bed,
                );
                energy[i] += bed.iter().map(|s| s * s).sum::<f32>();
            }
            assert_eq!(mic[0], mic[1]);
        }
        assert!(energy[0] > energy[1] && energy[1] > 0.);
        modes[0].reset();
        let b = &mut modes[0].burst;
        assert_eq!(b.gain, 0.);
        assert_eq!(typing_hop(b, click()), (click().map(|s| s * 0.25), SILENCE));
    }
}
