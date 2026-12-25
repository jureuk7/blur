//! Shared inference and speech fusion for file processing and OBS. In files
//! inference is synchronous; in OBS the separate worker observes a deadline.
use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::{ArrayView2, ArrayViewMut2};
pub const H: usize = 480;
pub const DELAY: usize = super::DELAY + H;
pub type Hop = [f32; H];
pub fn model() -> Result<DfTract, String> {
    let m = DfTract::new(DfParams::default(), &RuntimeParams::default())
        .map_err(|_| "음성 분리 모델을 열 수 없어요.")?;
    if (m.lookahead, m.sr, m.hop_size) != (0, 48000, H) {
        return Err("음성 분리 모델의 설정을 확인해 주세요.".into());
    }
    Ok(m)
}
pub fn infer(m: &mut DfTract, x: &Hop) -> Option<Hop> {
    let mut y = [0.; H];
    m.process(
        ArrayView2::from_shape((1, H), x).ok()?,
        ArrayViewMut2::from_shape((1, H), &mut y).ok()?,
    )
    .ok()?;
    y.iter().all(|a| a.is_finite()).then_some(y)
}
fn power(x: &Hop) -> f32 {
    x.iter().map(|a| a * a).sum::<f32>()
}
pub fn fuse(orig: &Hop, dry: &mut Hop, df: Option<&Hop>, mix: &mut f32) {
    let Some(z) = df else {
        *mix = 0.;
        return;
    };
    let p = power(orig) + 1e-12;
    let diff = orig
        .iter()
        .zip(dry.iter())
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>();
    let support = (power(z).min(power(dry)) / p).sqrt();
    let target =
        0.5 * super::rise((diff / p).sqrt(), 0.10, 0.48) * super::rise(support, 0.04, 0.20);
    let next = *mix + 0.45 * (target - *mix);
    for i in 0..H {
        let g = *mix + (next - *mix) * ((i + 1) as f32 / H as f32);
        dry[i] = (dry[i] + (z[i] - dry[i]) * g).clamp(-1., 1.);
    }
    *mix = next;
}
/// Pass the classifier results through the same queue as their mic hop.
#[derive(Clone, Copy, Default)]
pub struct Scores {
    pub(super) keyboard: f32,
    pub(super) voice: f32,
    pub(super) unvoiced: f32,
    pub(super) texture_mix: f32,
    pub(super) base_playing: bool,
}

impl super::Processor {
    /// Read before the last sample advances the overlap-add window.
    #[inline]
    pub fn ready_scores(&self) -> Scores {
        Scores {
            texture_mix: self.mix,
            base_playing: (self.hold > 0 && self.speech_linger == 0)
                || (self.bed_hold > 0 && self.mix > 0.5),
            ..self.scores
        }
    }

    /// Shared final stage for file rendering and the OBS worker.
    pub fn finish_hop(
        &mut self,
        original: &Hop,
        dry: &mut Hop,
        df: Option<&Hop>,
        mix: &mut f32,
        scores: Scores,
        bed: &mut Hop,
    ) {
        fuse(original, dry, df, mix);
        if self.model.is_none() {
            self.burst.process(original, dry, df, scores, bed);
        }
        // Personal profiles supply their own texture, but their retained mic
        // needs the same cleanup. Run after detection, never on the tap layer.
        self.impact.apply(original, dry, df, scores);
    }
}
pub struct Processor {
    kv: super::Processor,
    overlap: super::overlap::Overlap,
    net: DfTract,
    input: Hop,
    prev: Hop,
    orig: Hop,
    dry: Hop,
    bed: Hop,
    ready: Hop,
    added: Hop,
    df: Option<Hop>,
    mix: f32,
    at: usize,
    failed: bool,
}
impl Processor {
    pub fn with_active_profile(texture: bool) -> Result<Self, String> {
        Self::with_model(texture, super::profile::active())
    }
    pub fn with_model(
        texture: bool,
        personal: Option<super::PersonalModel>,
    ) -> Result<Self, String> {
        Ok(Self {
            overlap: Default::default(),
            kv: super::Processor::with_model(texture, personal),
            net: model()?,
            input: [0.; H],
            prev: [0.; H],
            orig: [0.; H],
            dry: [0.; H],
            bed: [0.; H],
            ready: [0.; H],
            added: [0.; H],
            df: None,
            mix: 0.,
            at: 0,
            failed: false,
        })
    }
    pub fn check(&self) -> Result<(), String> {
        if self.failed {
            Err("음성 분리 중 오류가 발생했어요.".into())
        } else {
            Ok(())
        }
    }
    pub fn process_sample(&mut self, x: f32) -> f32 {
        self.process_split(x).0
    }
    pub fn process_split(&mut self, x: f32) -> (f32, f32) {
        let i = self.at;
        let out = (
            (self.ready[i] + self.added[i]).clamp(-1., 1.),
            self.ready[i],
        );
        let x = if x.is_finite() { x.clamp(-4., 4.) } else { 0. };
        let scores = self.kv.ready_scores();
        let (wet, dry) = self.kv.process_split(x);
        self.input[i] = x;
        self.dry[i] = dry;
        self.bed[i] = wet - dry;
        self.at += 1;
        if self.at == H {
            self.at = 0;
            self.kv.finish_hop(
                &self.orig,
                &mut self.dry,
                self.df.as_ref(),
                &mut self.mix,
                scores,
                &mut self.bed,
            );
            if self.kv.uses_sampled_taps() {
                self.overlap.apply(&self.dry, &mut self.bed);
            }
            self.ready = self.dry;
            self.added = self.bed;
            self.orig = self.prev;
            self.prev = self.input;
            self.df = infer(&mut self.net, &self.input);
            self.failed |= self.df.is_none();
        }
        out
    }
}
