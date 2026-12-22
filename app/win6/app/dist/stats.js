'use strict';

// Input is mono PCM at 48 kHz, with 1.0 as the full-scale sample magnitude.
// All outputs are in dBFS. A sine with peak 1 has RMS -3.01, not 0.
function analyzeClip(samples) {
  const count = samples?.length;
  if (!Number.isInteger(count) || count < 1 || count > 480000) {
    throw new RangeError('Expected 1 to 480000 samples of mono audio.');
  }
  const db = power => 10 * Math.log10(Math.max(1e-12, power));
  const finite = Number.isFinite;
  const sample = i => finite(samples[i]) ? samples[i] : 0;

  let energy = 0, peakPower = 0;
  for (let i = 0; i < count; i++) {
    const x = sample(i);
    const squared = x * x;
    energy += squared;
    if (squared > peakPower) peakPower = squared;
  }
  const rms = db(energy / count), peak = db(peakPower);
  if (!energy) return {rms, peak, spectrum: Array(128).fill(-120), bands: Array(4).fill(-120)};

  const n = 4096, hop = n / 4, half = n / 2;
  const real = new Float64Array(n), imag = new Float64Array(n);
  const power = new Float64Array(half + 1);
  const rev = new Uint16Array(n), hann = new Float64Array(n);
  const cos = new Float64Array(half), sin = new Float64Array(half);
  for (let i = 0; i < half; i++) {
    const phase = -2 * Math.PI * i / n;
    cos[i] = Math.cos(phase);
    sin[i] = Math.sin(phase);
    hann[i] = 0.5 - 0.5 * cos[i];
    hann[i + half] = 0.5 + 0.5 * cos[i];
  }
  for (let i = 1; i < n; i++) {
    rev[i] = (rev[i >>> 1] >>> 1) | ((i & 1) ? half : 0);
  }

  // Include every window overlapping the clip, zero-padding both ends.
  // Four periodic Hann windows overlap at each sample. Their squared
  // weights sum to 3/2, even at the first and last sample of a short clip.
  for (let start = hop - n; start < count; start += hop) {
    real.fill(0);
    imag.fill(0);
    const end = Math.min(n, count - start);
    for (let i = Math.max(0, -start); i < end; i++) {
      real[rev[i]] = sample(start + i) * hann[i];
    }
    // Unscaled radix-2 FFT, with input in bit-reversed order.
    for (let width = 2; width <= n; width *= 2) {
      const step = n / width, offset = width / 2;
      for (let block = 0; block < n; block += width) {
        for (let a = block, k = 0; a < block + offset; a++, k += step) {
          const b = a + offset;
          const re = real[b] * cos[k] - imag[b] * sin[k];
          const im = real[b] * sin[k] + imag[b] * cos[k];
          real[b] = real[a] - re;
          imag[b] = imag[a] - im;
          real[a] += re;
          imag[a] += im;
        }
      }
    }
    for (let k = 0; k <= half; k++) power[k] += real[k] * real[k] + imag[k] * imag[k];
  }

  // Integrate a linear interpolation of power in FFT-bin coordinates.
  // Fractional bands share bins, so narrow log bands don't fall into gaps.
  // Doubling for negative frequencies and integrating half-width endpoint
  // bins gives DC and Nyquist unit weight. Parseval then recovers mean
  // square across the full clip without normalizing either A/B waveform.
  const scale = 2 / (n * 1.5 * count);
  function level(lowHz, highHz) {
    const lo = lowHz * n / 48000, hi = highHz * n / 48000;
    let total = 0;
    for (let k = Math.floor(lo); k < hi; k++) {
      const a = Math.max(0, lo - k), b = Math.min(1, hi - k);
      const t = (a + b) * 0.5;
      total += (b - a) * (power[k] * (1 - t) + power[k + 1] * t);
    }
    return db(total * scale);
  }

  // Spectrum entries are integrated power per log band, not dB/Hz.
  const edge = i => 40 * Math.pow(500, i / 128);
  const spectrum = Array.from({length: 128}, (_, i) => level(edge(i), edge(i + 1)));
  const bands = [level(0, 250), level(250, 2000), level(2000, 8000), level(8000, 24000)];
  return {rms, peak, spectrum, bands};
}
