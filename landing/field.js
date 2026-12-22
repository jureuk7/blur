// Project a continuous grid of points onto two intersecting sound waves.
(() => {
  const canvas = document.querySelector("#field"),
    output = canvas.getContext("2d"),
    source = document.createElement("canvas"),
    g = source.getContext("2d");
  let prev = "";
  function render() {
    const w = canvas.clientWidth,
      h = canvas.clientHeight,
      dpr = Math.min(2, devicePixelRatio);
    const key = [w, h, dpr].join("-");
    if (prev === key || !w) return;
    prev = key;
    canvas.width = source.width = w * dpr;
    canvas.height = source.height = h * dpr;
    g.scale(dpr, dpr);
    const mobile = w < 720;
    const S = Math.min(w / 1440, 1.4);
    const amp = mobile ? 68 : Math.max(120, Math.min(225, 183 * S));
    const step = mobile ? 4 : Math.max(4, 5.2 * S);
    const fade = (t) => Math.max(0, Math.min(1, t));
    for (let edge of [-1, 1]) {
      const right = edge > 0;
      const width = w * (mobile ? 0.48 : 0.465);
      for (let row = 0; row <= 66; row++) {
        let z = row / 66;
        for (let i = -1; i < width / step + 1; i++) {
          let u = (i * step) / width,
            x = i * step + z * step * 0.62;
          if (right) x = w - x;
          let phase = right ? -0.45 : 0.26;
          let a = (1 - u) * amp;
          let y =
            h * (mobile ? 0.63 : 0.6) +
            a *
              (0.78 * Math.sin(u * 9.6 + phase + z * 2.3 - 2.3) +
                0.44 * Math.sin(5.7 * u - z * 2.7 + phase) +
                1.84 * (z - 0.5)) +
            u * amp * 0.86;
          const strength =
            fade((1 - u) * 1.3) *
            Math.pow(Math.sin(z * Math.PI), 0.64) *
            fade((h - y) / 48);
          if (strength < 0.01) continue;
          const r =
            (0.59 + 0.72 * (1 - u) + 0.32 * Math.sin(z * 3.14)) *
            Math.min(1.22, step / 5.1);
          const tint = right ? 0.56 + 0.44 * z : 0.57 * z;
          g.fillStyle =
            "rgba(" +
            Math.round(108 + 32 * tint) +
            "," +
            Math.round(94 + 13 * tint) +
            ",209," +
            strength * 0.55 +
            ")";
          g.beginPath();
          g.arc(x, y, r, 0, Math.PI * 2);
          g.fill();
        }
      }
    }
  }
  // Warp narrow strips of the cached dot grid without redrawing thousands of circles.
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  let visible = true,
    pending = 0,
    last = 0,
    phase = 0,
    px = 0,
    py = 0,
    tx = 0,
    ty = 0;
  const bands = new Float32Array(3),
    target = new Float32Array(3);
  window.setSpectrum = (low, mid, high) => {
    target[0] = low;
    target[1] = mid;
    target[2] = high;
  };
  function paint(now) {
    pending = 0;
    if (document.hidden || !visible) return;
    const w = canvas.width,
      h = canvas.height;
    if (reduced.matches) {
      output.clearRect(0, 0, w, h);
      output.drawImage(source, 0, 0);
      return;
    }
    pending = requestAnimationFrame(paint);
    const dt = Math.min(80, now - last);
    if (dt < 32) return;
    last = now;
    phase += dt * 0.00082;
    px += (tx - px) * 0.1;
    py += (ty - py) * 0.1;
    for (let i = 0; i < 3; i++)
      bands[i] += (target[i] - bands[i]) * (target[i] > bands[i] ? 0.42 : 0.16);
    output.clearRect(0, 0, w, h);
    const size = canvas.clientWidth < 720 ? 0.018 : 0.032;
    const step = Math.max(1, Math.round(w / 540));
    for (let x = 0; x < w; x += step) {
      const u = x / w,
        edge = Math.abs(2 * u - 1),
        a = phase + u * 11;
      const drift = 0.68 * Math.sin(a) + 0.33 * Math.sin(phase * 1.4 - u * 18);
      const pulse =
        bands[0] * Math.sin(a * 2) +
        bands[1] * 0.6 * Math.cos(a * 3) +
        bands[2] * 0.32 * Math.sin(a * 5);
      const pointer = py * Math.exp(-8 * (u - 0.5 - px) ** 2);
      const dy = h * size * edge * (drift + pulse + pointer);
      output.drawImage(source, x, 0, step, h, x, dy, step, h);
    }
  }
  function wake() {
    if (!pending) pending = requestAnimationFrame(paint);
  }
  const hero = canvas.parentElement;
  hero.addEventListener("pointermove", (e) => {
    if (e.pointerType !== "mouse") return;
    const r = hero.getBoundingClientRect();
    tx = (e.clientX - r.left) / r.width - 0.5;
    ty = (e.clientY - r.top) / r.height - 0.5;
  });
  hero.addEventListener("pointerleave", () => {
    tx = ty = 0;
  });
  new ResizeObserver(() => {
    render();
    last = 0;
    wake();
  }).observe(canvas);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    wake();
  }).observe(canvas);
  document.addEventListener("visibilitychange", wake);
  reduced.addEventListener("change", wake);
  render();
  wake();
})();
