//! A phase-coherent fallback for quiet speech inside a louder impact.
//! Recently established speech can recover a narrow band when its phase
//! slope is stable. If the main score collapses, a smaller fallback still
//! requires support from the overlap model and two preceding power samples.
use super::{rise, voice::Estimate, C, N};

pub(super) struct Bridge {
    last: [C; 24],
    slope: [C; 24],
    level: [f32; 24],
    bed: [f32; 54],
    established: f32,
    typing: f32,
}

impl Bridge {
    pub fn new() -> Self {
        Self {
            typing: 0.,
            bed: [0.; 54],
            last: [C::default(); 24],
            slope: [C::default(); 24],
            level: [0.; 24],
            established: 0.,
        }
    }

    pub fn refine(
        &mut self,
        est: &Estimate,
        base: f32,
        avg: f32,
        power: &[f32; 64],
        bins: &[C; N],
        gains: &mut [f32; 64],
    ) {
        let body =
            rise(est.voice, 0.74, 0.94) * rise(base, 0.36, 0.56) * rise(est.keyboard, 0.65, 0.93);
        self.established = (self.established * 0.978 + 0.275 * body).min(1.);
        if self.established < 1e-4 {
            self.established = 0.;
        }
        let overlap = rise(est.keyboard, 0.81, 0.98)
            * rise(est.voice, 0.25, 0.68)
            * rise(avg, 0.24, 0.46)
            * rise(self.established, 0.55, 0.79);
        // When typing is very likely use the underlying energy envelope to
        // trim only sudden rises where the speech estimator sees little voice.
        self.typing += 0.10 * (rise(est.keyboard, 0.85, 0.99) - self.typing);
        if self.typing < 1e-6 {
            self.typing = 0.;
        }
        let impact = rise(est.keyboard, 0.93, 0.995) * rise(self.typing, 0.58, 0.86);
        let overlap = overlap * rise(self.typing, 0.42, 0.72);
        for j in 2..54 {
            let p = power[j];
            let bed = self.bed[j];
            let change = rise(p / (bed + 1e-12), 1.5, 6.);
            let confidence = 1. - rise(est.bands[j], 0.10, 0.65);
            gains[j] *= 1. - 0.48 * impact * change * confidence;
            let next = bed + (p - bed) * if p > bed { 0.12 } else { 0.35 };
            self.bed[j] = if next < 1e-20 { 0. } else { next };
        }
        // These are individual bins at 150–1,150 Hz. Above this range the
        // estimator groups bins, so individual phases cannot be compared.
        for j in 3..24 {
            let x = bins[j];
            let phase = x * self.last[j].conj();
            if overlap > 0. {
                let s = self.slope[j];
                let coherence =
                    (s * phase.conj()).re / (1e-24 + s.norm_sqr() * phase.norm_sqr()).sqrt();
                let near = 0.5 * est.bands[j] + 0.25 * (est.bands[j - 1] + est.bands[j + 1]);
                let tonal = rise(coherence, 0.69, 0.97);
                let quiet = 1. - rise(base, 0.05, 0.22);
                let trust = tonal.max(0.40 * quiet) * rise(near, 0.065, 0.19);
                let cap = (1.1 * self.level[j] / (1e-14 + power[j])).min(1.).sqrt();
                let restore = (1.30 * near.sqrt()).min(cap);
                gains[j] += overlap * trust * (restore - gains[j]).max(0.);
            }
            self.level[j] = self.last[j].norm_sqr().min(power[j] * 2.);
            self.last[j] = x;
            self.slope[j] = phase;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(voice: f32, keyboard: f32, band: f32) -> Estimate {
        Estimate {
            voice,
            keyboard,
            bands: [band; 54],
        }
    }

    #[test]
    fn no_lift_during_typing_or_a_single_false_alarm() {
        let mut b = Bridge::new();
        for i in 0..90 {
            let mut gains = [0.03; 64];
            let voice = if i == 40 { 1. } else { 0. };
            b.refine(
                &fixture(voice, 1., 0.4),
                voice,
                1.,
                &[1.; 64],
                &[C::new(1., 0.); N],
                &mut gains,
            );
            assert!(gains.iter().all(|x| *x <= 0.03));
        }
    }

    #[test]
    fn no_change_to_clean_speech_or_unsupported_high_bands() {
        let mut b = Bridge::new();
        for _ in 0..50 {
            let mut gains = [0.33; 64];
            b.refine(
                &fixture(1., 0., 0.8),
                1.,
                1.,
                &[1.; 64],
                &[C::new(1., 0.); N],
                &mut gains,
            );
            assert_eq!(gains, [0.33; 64]);
        }
        for _ in 0..50 {
            let mut gains = [0.03; 64];
            b.refine(
                &fixture(1., 1., 0.8),
                1.,
                1.,
                &[1.; 64],
                &[C::new(1., 0.); N],
                &mut gains,
            );
            assert_eq!(gains[24..], [0.03; 40]);
        }
        let mut gains = [0.03; 64];
        b.refine(
            &fixture(1., 1., 0.45),
            0.1,
            1.,
            &[100.; 64],
            &[C::new(10., 0.); N],
            &mut gains,
        );
        assert!(gains[10] > 0.03 && gains[10] < 0.11);
    }
}
