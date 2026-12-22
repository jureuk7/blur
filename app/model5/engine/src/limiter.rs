//! Peak control for floating-point audio including hot microphone tracks.
//! The overlap-add stage has already computed the next 10 ms, so we can
//! anticipate peaks inside that hop without adding to the engine delay.
use super::H;

// Leave headroom for peaks between the decoded samples and for texture.
const CEILING: f32 = 0.92;
const HOLD: usize = 2 * H;
const RELEASE: f32 = 1. / (0.080 * 48_000.);
const ATTACK: usize = 144;

pub(super) struct Limiter {
    gain: f32,
    hold: usize,
}

impl Limiter {
    pub fn new() -> Self {
        Self { gain: 1., hold: 0 }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn process(&mut self, ready: &mut [f32; H], tail: &[f32; H]) {
        // The first few samples of the next block are almost entirely from
        // the current window. Use them only as a warning near block edges.
        let upcoming = tail[..ATTACK].iter().fold(0f32, |p, x| p.max(x.abs()));
        let peak = ready.iter().fold(upcoming, |p, x| p.max(x.abs()));
        if peak <= CEILING && self.gain == 1. {
            return;
        }
        let mut required = [1f32; H];
        if peak > CEILING {
            // Backward ramp. A louder future peak can only lower a preceding
            // gain, so a later peak cannot invalidate an earlier bound.
            let slew = (1. - CEILING / peak) / ATTACK as f32;
            let mut target = CEILING / upcoming.max(CEILING);
            for (g, &x) in required.iter_mut().zip(ready.iter()).rev() {
                target = (target + slew).min(CEILING / x.abs().max(CEILING));
                *g = target;
            }
        }
        for (x, target) in ready.iter_mut().zip(required) {
            if target < self.gain {
                self.gain = target;
                self.hold = HOLD;
            } else if self.hold != 0 {
                self.hold -= 1;
            } else {
                self.gain = (self.gain + (1. - self.gain) * RELEASE).min(target);
                if self.gain > 0.9998 && target == 1. {
                    self.gain = 1.;
                }
            }
            *x *= self.gain;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_audio_is_transparent_and_reset_clears_release() {
        let mut p = Limiter::new();
        let x = std::array::from_fn(|i| (i as f32 * 0.03).cos() * 0.91);
        let mut y = x;
        p.process(&mut y, &x);
        assert_eq!(x, y);
        let mut loud = [1.4; H];
        p.process(&mut loud, &[0.; H]);
        assert!(loud.iter().all(|v| *v <= CEILING + 1e-6));
        p.reset();
        p.process(&mut y, &x);
        assert_eq!(x, y);
    }
    #[test]
    fn sine_keeps_its_shape_and_phase_across_hops() {
        let mut p = Limiter::new();
        let x: [f32; H] =
            std::array::from_fn(|i| (i as f32 * std::f32::consts::TAU / 48.).cos() * 1.38);
        let mut clipped = 0.;
        let mut error = 0.;
        let mut previous = x[H - 1] * CEILING / 1.38;
        for _ in 0..50 {
            let mut y = x;
            p.process(&mut y, &x);
            for (raw, got) in x.into_iter().zip(y) {
                let ideal = raw * CEILING / 1.38;
                clipped += (raw.clamp(-1., 1.) - ideal).powi(2);
                error += (got - ideal).powi(2);
                assert!(got.abs() <= CEILING + 1e-6);
                assert!((got - previous).abs() < 0.14);
                previous = got;
            }
        }
        assert!(error < clipped * 0.001);
    }
    #[test]
    fn peak_on_next_boundary_is_anticipated() {
        let mut p = Limiter::new();
        let mut x = [0.4; H];
        let mut tail = [0.; H];
        tail[0] = 1.38;
        p.process(&mut x, &tail);
        assert_eq!(x[0], 0.4);
        assert!(x[H - 1] < 0.3);
        assert!(x.windows(2).all(|w| (w[1] - w[0]).abs() < 0.002));
    }
}
