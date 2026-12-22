//! Causal estimate of speech content in overlapping audio. Inputs stop at
//! 7.5 kHz so a public 16 kHz voice does not create a codec shortcut.
use super::{read, Layer, EDGES};
const LAGS: [usize; 12] = [32, 25, 19, 14, 10, 7, 5, 4, 3, 2, 1, 0];
const BANDS: usize = 54;
pub(super) struct Speech {
    mean: Vec<f32>,
    scale: Vec<f32>,
    enc: Layer,
    h1: Layer,
    h2: Layer,
    out: Layer,
    history: [[f32; 80]; 33],
    last: [f32; BANDS],
    last_mean: f32,
    last_energy: f32,
    cursor: usize,
    started: bool,
}

pub(super) struct Estimate {
    pub bands: [f32; BANDS],
    pub voice: f32,
    pub keyboard: f32,
}

impl Speech {
    pub fn new() -> Self {
        let bytes = include_bytes!("../voice.bin");
        assert_eq!(&bytes[..8], b"KVSPK001");
        let mut it = bytes[8..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
        let s = Self {
            mean: read(&mut it, 112),
            scale: read(&mut it, 112),
            enc: Layer::load(&mut it, 112, 80),
            h1: Layer::load(&mut it, 960, 160),
            h2: Layer::load(&mut it, 160, 128),
            out: Layer::load(&mut it, 128, 56),
            history: [[0.; 80]; 33],
            last: [0.; BANDS],
            last_mean: 0.,
            last_energy: 0.,
            cursor: 0,
            started: false,
        };
        assert!(it.next().is_none());
        s
    }
    pub fn reset(&mut self) {
        self.started = false;
        self.cursor = 0;
    }
    pub fn estimate(&mut self, logs: &[f32; 64], powers: &[f32; 64]) -> Estimate {
        let mut features = [0.; 112];
        let mean = logs[..BANDS].iter().sum::<f32>() / BANDS as f32;
        let mut energy = 1e-8;
        for j in 0..BANDS {
            features[j] = logs[j] - mean;
            if self.started {
                features[BANDS + j] = logs[j] - self.last[j];
            }
            self.last[j] = logs[j];
            energy += powers[j] * (EDGES[j + 1] - EDGES[j]) as f32;
        }
        let energy = energy.ln();
        features[108] = mean;
        features[109] = energy;
        if self.started {
            features[110] = mean - self.last_mean;
            features[111] = energy - self.last_energy;
        }
        self.last_energy = energy;
        self.last_mean = mean;
        for (i, f) in features.iter_mut().enumerate() {
            *f = (*f - self.mean[i]) * self.scale[i];
        }
        self.enc
            .run(&features, &mut self.history[self.cursor], true);
        if !self.started {
            let first = self.history[self.cursor];
            self.history.fill(first);
            self.started = true;
        }
        let mut x = [0.; 960];
        for (row, lag) in x.chunks_exact_mut(80).zip(LAGS) {
            row.copy_from_slice(&self.history[(self.cursor + 33 - lag) % 33]);
        }
        self.cursor = (self.cursor + 1) % 33;
        let mut a = [0.; 160];
        let mut b = [0.; 128];
        let mut y = [0.; 56];
        self.h1.run(&x, &mut a, true);
        self.h2.run(&a, &mut b, true);
        self.out.run(&b, &mut y, false);
        let prob = y.map(|v| 1. / (1. + (-v).exp()));
        Estimate {
            bands: std::array::from_fn(|i| prob[i]),
            voice: prob[54],
            keyboard: prob[55],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_numpy_before_and_after_history_wrap_and_reset() {
        // Batch reference from checks/voice_reference.py with the shipped weights.
        let mut model = Speech::new();
        for _ in 0..2 {
            for t in 0..48 {
                let powers = std::array::from_fn(|j| {
                    let level = ((t * 19 + j * 13 + t * j) % 37) as f32 - 32. - (j / 2) as f32;
                    (level / 5.).exp()
                });
                let y = model.estimate(&powers.map(|p| (p + 1e-8).ln()), &powers);
                let reference = match t {
                    0 => [0.7591932, 0.8624569, 0.9516636, 0.9888837, 0.9464580],
                    13 => [0.9298663, 0.9134989, 0.9160009, 0.9895809, 0.8243570],
                    47 => [0.9669427, 0.9960586, 0.9916015, 0.9886507, 0.6985772],
                    _ => continue,
                };
                let actual = [y.bands[0], y.bands[17], y.bands[53], y.voice, y.keyboard];
                for (a, b) in actual.into_iter().zip(reference) {
                    assert!((a - b).abs() < 1e-5, "frame {t}: {a} vs {b}");
                }
            }
            model.reset();
        }
    }
}
