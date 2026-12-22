//! A second causal estimate using relative spectral shape and its first difference.
//! History spans 160 ms and contains encoded features, never future audio.
use super::{read, Layer};

pub(super) struct Context {
    mu: Vec<f32>,
    inv: Vec<f32>,
    enc: Layer,
    h1: Layer,
    h2: Layer,
    out: Layer,
    previous: [f32; 64],
    history: [[f32; 80]; 17],
    cursor: usize,
    started: bool,
}

impl Context {
    pub fn new() -> Self {
        let bytes = include_bytes!("../context.bin");
        assert_eq!(&bytes[..8], b"RGKM02LE");
        let mut it = bytes[8..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
        let this = Self {
            mu: read(&mut it, 128),
            inv: read(&mut it, 128),
            enc: Layer::load(&mut it, 128, 80),
            h1: Layer::load(&mut it, 560, 128),
            h2: Layer::load(&mut it, 128, 96),
            out: Layer::load(&mut it, 96, 64),
            previous: [0.; 64],
            history: [[0.; 80]; 17],
            cursor: 0,
            started: false,
        };
        assert!(it.next().is_none());
        this
    }
    pub fn reset(&mut self) {
        self.started = false;
        self.cursor = 0;
        self.previous.fill(0.);
        self.history.fill([0.; 80]);
    }
    pub fn estimate(&mut self, logs: &[f32; 64]) -> [f32; 64] {
        let mut input = [0.; 128];
        let mean = logs.iter().sum::<f32>() / 64.;
        for j in 0..64 {
            let change = if self.started {
                logs[j] - self.previous[j]
            } else {
                0.
            };
            input[j] = (logs[j] - mean - self.mu[j]) * self.inv[j];
            input[j + 64] = (change - self.mu[j + 64]) * self.inv[j + 64];
        }
        self.previous = *logs;
        self.enc.run(&input, &mut self.history[self.cursor], true);
        if !self.started {
            let first = self.history[self.cursor];
            self.history.fill(first);
            self.started = true;
        }
        let mut features = [0.; 560];
        for (chunk, lag) in features.chunks_exact_mut(80).zip([16, 10, 6, 3, 2, 1, 0]) {
            chunk.copy_from_slice(&self.history[(self.cursor + 17 - lag) % 17]);
        }
        self.cursor = (self.cursor + 1) % 17;
        let mut a = [0.; 128];
        let mut b = [0.; 96];
        let mut result = [0.; 64];
        self.h1.run(&features, &mut a, true);
        self.h2.run(&a, &mut b, true);
        self.out.run(&b, &mut result, false);
        result
    }
}
