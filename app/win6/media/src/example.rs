//! First-run A/B example made entirely from synthetic key sounds.
use super::SR; use keyboard_mask::{Processor,DELAY};

const FRAMES: usize = SR * 24 / 10;
const TAP_LEN: usize = 4608;
const BANK: &[u8; 32 * TAP_LEN * 2] = include_bytes!("../../../model5/engine/taps.bin");

/// Same wire format as compare_clip: two consecutive mono s16le runs at 48 kHz.
pub fn typing_example() -> Vec<u8> {
    let mut original = vec![0.0; FRAMES];
    // Three bursts of presses. The last eight entries in the bank are releases.
    let times_ms = [
        85, 192, 287, 446, 550, 839, 959, 1047, 1182, 1454, 1581, 1695, 1780, 1913, 2077,
    ];
    for (i, ms) in times_ms.into_iter().enumerate() {
        let release = ms + 55 + (i % 5) * 5;
        for (at, tap, gain) in [(ms, i, 0.079), (release, 24 + i % 8, 0.026)] {
            let start = at * SR / 1000;
            let bytes = &BANK[tap * TAP_LEN * 2..(tap + 1) * TAP_LEN * 2];
            for (x, b) in original[start..].iter_mut().zip(bytes.chunks_exact(2)) {
                *x += gain * i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
            }
        }
    }
    let mut processor = Processor::new(true);
    let mut changed: Vec<_> = original
        .iter()
        .copied()
        .chain(std::iter::repeat_n(0.0, DELAY))
        .map(|x| processor.process_sample(x))
        .skip(DELAY)
        .collect();
    // Replacement taps may continue beyond the final release. Fade that tail.
    let fade = SR / 8;
    for (i, x) in changed.iter_mut().rev().take(fade).enumerate() {
        *x *= i as f32 / fade as f32;
    }
    let mut pcm = Vec::with_capacity(FRAMES * 4);
    for samples in [original, changed] {
        // Match playback levels so the rhythm, not a volume jump, stands out.
        let rms = (samples.iter().map(|x| x * x).sum::<f32>() / FRAMES as f32).sqrt();
        let peak = samples.iter().fold(0.0f32, |p, x| p.max(x.abs()));
        let gain = (0.032 / rms.max(0.001)).min(0.68 / peak.max(0.001));
        for x in samples {
            pcm.extend_from_slice(&((x * gain * 32767.0).round() as i16).to_le_bytes());
        }
    }
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audible_matched_pair_with_no_clipping() {
        let pcm = typing_example();
        assert_eq!(pcm.len(), 460_800);
        let (a, b) = pcm.split_at(pcm.len() / 2);
        assert_ne!(a, b);
        for run in [a, b] {
            let mut energy = 0.0;
            for bytes in run.chunks_exact(2) {
                let x = i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.0;
                assert!(x.abs() <= 0.681);
                energy += x * x;
            }
            let rms = (energy / FRAMES as f32).sqrt();
            assert!((0.015..0.033).contains(&rms), "RMS {rms}");
            assert_eq!(&run[run.len() - 2..], &[0, 0]);
        }
    }
}
