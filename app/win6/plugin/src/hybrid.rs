//! Experimental 48 kHz bridge. Two hops in the base path plus one for
//! asynchronous inference. Workers never publish results across resets.
use keyboard_mask::hybrid::{infer, model, Hop, Scores, H};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
type Block = (u64, Hop);
struct Worker {
    tx: Producer<Block>,
    rx: Consumer<Block>,
    exit: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}
impl Worker {
    fn new() -> Self {
        let (tx, mut read) = RingBuffer::<Block>::new(4);
        let (mut write, rx) = RingBuffer::<Block>::new(4);
        let exit = Arc::new(AtomicBool::new(false));
        let done = exit.clone();
        let (ready, wait) = std::sync::mpsc::sync_channel(0);
        let join = thread::spawn(move || {
            #[cfg(target_os = "macos")]
            {
                extern "C" {
                    fn pthread_set_qos_class_self_np(qos: u32, relative: i32) -> i32;
                }
                // USER_INITIATED. Never request a realtime scheduling policy.
                unsafe {
                    pthread_set_qos_class_self_np(0x19, 0);
                }
            }
            let pristine = model().expect("DF init");
            let mut net = pristine.clone();
            let _ = infer(&mut net, &[0.001; H]);
            net = pristine.clone();
            let mut last = None;
            ready.send(()).unwrap();
            while !done.load(Ordering::Acquire) {
                let Ok((id, x)) = read.pop() else {
                    thread::sleep(Duration::from_micros(450));
                    continue;
                };
                if last.is_some() && last != Some(id) {
                    net = pristine.clone();
                }
                last = Some(id + 1);
                if let Some(y) = infer(&mut net, &x) {
                    let _ = write.push((id, y));
                } else {
                    net = pristine.clone();
                }
            }
        });
        wait.recv().expect("DF not ready");
        Self {
            tx,
            rx,
            exit,
            join: Some(join),
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.exit.store(true, Ordering::Release);
        let _ = self.join.take().unwrap().join();
    }
}
pub struct Hybrid {
    kv: keyboard_mask::Processor,
    overlap: keyboard_mask::overlap::Overlap,
    worker: Option<Worker>,
    // Buffer two extra hops for hosts that batch more than 480 samples.
    extra: usize,
    fifo: [(Hop, Hop, Hop, Scores); 2],
    warm: usize,
    input: Hop,
    orig: Hop,
    prev: Hop,
    dry: Hop,
    bed: Hop,
    out: Hop,
    id: u64,
    at: usize,
    mix: f32,
    wet: bool,
}
impl Hybrid {
    pub fn new() -> Self {
        Self {
            overlap: Default::default(),
            kv: keyboard_mask::Processor::with_active_profile(true),
            worker: Some(Worker::new()),
            extra: 0,
            fifo: [([0.; H], [0.; H], [0.; H], Scores::default()); 2],
            warm: 0,
            input: [0.; H],
            orig: [0.; H],
            prev: [0.; H],
            dry: [0.; H],
            bed: [0.; H],
            out: [0.; H],
            id: 0,
            at: 0,
            mix: 0.,
            wet: true,
        }
    }
    pub fn has_personal_profile(&self) -> bool {
        self.kv.has_personal_profile()
    }
    // Choose once, including after a discontinuity. Never change the clock
    // mid-stream in response to jitter or a late inference.
    pub fn configure(&mut self, packet: usize) {
        if self.at == 0 && self.warm == 0 && packet > 0 {
            self.extra = ((packet - 1) / H).min(2);
        }
    }
    #[cfg(test)]
    pub fn base_only(&mut self) {
        self.kv = keyboard_mask::Processor::new(true);
        self.worker = None;
        self.wet = false;
    }
    pub fn set_texture(&mut self, x: bool) {
        self.kv.set_texture(x)
    }
    pub fn reset(&mut self) {
        self.kv.reset();
        self.overlap = Default::default();
        self.at = 0;
        self.id += 10;
        self.warm = 0;
        self.fifo
            .fill(([0.; H], [0.; H], [0.; H], Scores::default()));
        self.mix = 0.;
        self.out.fill(0.);
        self.orig.fill(0.);
        self.prev.fill(0.);
    }
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let i = self.at;
        let y = self.out[i];
        let x = if x.is_finite() { x.clamp(-4., 4.) } else { 0. };
        self.input[i] = x;
        let scores = self.kv.ready_scores();
        let (wet, dry) = self.kv.process_split(x);
        self.dry[i] = dry;
        self.bed[i] = wet - dry;
        self.at += 1;
        if self.at == H {
            self.at = 0;
            self.hop(scores);
        }
        y
    }
    fn hop(&mut self, scores: Scores) {
        let mut df = None;
        let current = (self.orig, self.dry, self.bed, scores);
        let (orig, mut dry, mut bed, scores) = if self.extra != 0 {
            let idx = self.id as usize % self.extra;
            std::mem::replace(&mut self.fifo[idx], current)
        } else {
            current
        };
        if let Some(w) = self.worker.as_mut() {
            while let Ok(&(id, _)) = w.rx.peek() {
                if id + self.extra as u64 + 1 > self.id {
                    break;
                }
                let (_, y) = w.rx.pop().unwrap();
                if id + self.extra as u64 + 1 == self.id {
                    df = Some(y);
                    break;
                }
            }
            // Never stall audio on an overrun. The sequence gap resets
            // the worker and missing results retain the aligned base signal.
            let _ = w.tx.push((self.id, self.input));
        }
        self.id += 1;
        self.warm += 1;
        self.kv.finish_hop(
            &orig,
            &mut dry,
            df.as_ref(),
            &mut self.mix,
            scores,
            &mut bed,
        );
        if self.kv.uses_sampled_taps() {
            self.overlap.apply(&dry, &mut bed);
        }
        for i in 0..H {
            self.out[i] = (dry[i] + if self.wet { bed[i] } else { 0. }).clamp(-1., 1.);
        }
        self.orig = self.prev;
        self.prev = self.input;
    }
}
#[cfg(test)]
mod checks {
    use super::*;
    #[test]
    fn packet_delay_and_reset() {
        let mut p = Hybrid::new();
        p.base_only();
        for (size, hops) in [(128, 3), (480, 3), (512, 4), (1024, 5)] {
            p.reset();
            p.configure(size);
            for n in 0..H * hops {
                if n == H {
                    p.configure(128);
                }
                assert_eq!(p.process_sample((n as f32 * 0.027).sin() * 0.1), 0.);
            }
            assert_eq!(p.extra + 3, hops);
            let peak = (0..H)
                .map(|i| p.process_sample((i as f32 * 0.027).sin() * 0.1).abs())
                .fold(0f32, f32::max);
            assert!(peak > 1e-6);
            p.reset();
            p.configure(size);
            for _ in 0..H * 10 {
                assert_eq!(p.process_sample(0.), 0.);
            }
        }
    }
}
