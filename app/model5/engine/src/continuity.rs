//! Voiced sounds are often periodic over a few consecutive cycles.
//! Use this as a veto on additional attenuation, never as the sole speech mask.
use super::H;
#[derive(Default)]
pub(super) struct Continuity {
    history: [[f32; 30]; 12],
    voiced: u8,
    uncertain: u8,
    elapsed: u8,
}

impl Continuity {
    pub fn update(&mut self, block: &[f32; H]) -> f32 {
        self.history.copy_within(4.., 0);
        for (chunk, target) in block
            .chunks_exact(4)
            .zip(self.history[8..].iter_mut().flatten())
        {
            *target = chunk.iter().sum::<f32>() * 0.25;
        }
        let frames = self.history.as_flattened();
        let mean = frames.iter().sum::<f32>() / 360.;
        let mut x = [0.; 360];
        let mut energy = [0.; 361];
        for i in 0..360 {
            x[i] = frames[i] - mean;
            energy[i + 1] = energy[i] + x[i] * x[i];
        }
        let mut best = 0.0_f32;
        if energy[360] > 1e-9 {
            for lag in 30..162 {
                let mut sums = [0.; 8];
                let len = 360 - lag;
                for (a, b) in x[..len].chunks_exact(8).zip(x[lag..].chunks_exact(8)) {
                    for i in 0..8 {
                        sums[i] += a[i] * b[i];
                    }
                }
                let mut corr = sums.iter().sum::<f32>();
                for i in len / 8 * 8..len {
                    corr += x[i] * x[i + lag];
                }
                best = best.max(2. * corr / (energy[len] + energy[360] - energy[lag] + 1e-12));
            }
        }
        if best > 0.72 {
            self.voiced = 26;
        } else {
            self.voiced = self.voiced.saturating_sub(1);
        }
        if best < 0.64 && energy[360] > 1e-7 {
            self.uncertain = (self.uncertain + 1).min(16);
        } else {
            self.uncertain = self.uncertain.saturating_sub(2);
        }
        self.elapsed = (self.elapsed + 1).min(40);
        let warm = ((self.elapsed as f32 - 12.) / 12.).clamp(0., 1.);
        let weak = (self.uncertain as f32 / 12.).min(1.) * warm;
        let recent = (self.voiced as f32 / 6.).min(1.);
        weak * (1. - recent)
    }
}
