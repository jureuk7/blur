const $ = (s) => document.querySelector(s);
const play = $("#play"),
  seek = $("#seek"),
  rail = $("#rail"),
  elapsed = $("#elapsed"),
  toggle = $("#toggle"),
  wave = $("#rail canvas");
const samples = [],
  cache = [],
  sound = $("#sound"),
  volume = $("#volume"),
  scene = $("#scene");
async function loadSample(i) {
  const response = await fetch("/demo-" + i + ".pcm");
  if (!response.ok) throw Error("Audio unavailable");
  const pcm = new Int16Array(await response.arrayBuffer());
  if (pcm.length !== 1307520) throw Error("Invalid demo");
  samples[i] = [pcm.subarray(0, 653760), pcm.subarray(653760)];
}
async function initPlayer() {
  await loadSample(0);
  let ctx,
    master,
    buffers,
    channels = [],
    at = 0,
    start = 0,
    mode = 0,
    playing = false,
    selected = 0,
    previous = 0.8,
    frame;
  function decode(i) {
    return (cache[i] ??= samples[i].map((x) =>
      Float32Array.from(x, (v) => v / 32768),
    ));
  }
  let data = decode(0);
  const duration = data[0].length / 48000;
  const stamp = (s) => "0:" + String(Math.floor(s)).padStart(2, "0");
  $("#total").textContent = stamp(duration);
  seek.max = duration;
  let bars = [],
    analyser,
    frequencies;
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const equalizer = $("#equalizer"),
    eqBars = Array.from({ length: 16 }, () =>
      equalizer.appendChild(document.createElement("i")),
    );
  function spectrum() {
    if (motion.matches) return;
    analyser.getByteFrequencyData(frequencies);
    const binsPerHz = analyser.fftSize / ctx.sampleRate;
    let low = 0,
      mid = 0,
      high = 0;
    for (let i = 0; i < eqBars.length; i++) {
      const a = Math.round(70 * 2 ** (i * 0.5) * binsPerHz);
      const b = Math.min(
        frequencies.length,
        Math.round(70 * 2 ** ((i + 1) * 0.5) * binsPerHz),
      );
      let peak = 0;
      for (let j = a; j < b; j++) peak = Math.max(peak, frequencies[j]);
      const level = (peak / 255) ** 1.8;
      eqBars[i].style.transform = "scaleY(" + (0.1 + 0.9 * level) + ")";
      if (i < 5) low += level / 5;
      else if (i < 11) mid += level / 6;
      else high += level / 5;
    }
    window.setSpectrum(low, mid, high);
  }
  motion.addEventListener("change", () => window.setSpectrum(0, 0, 0));
  const hoverTime = $("#hoverTime");
  rail.addEventListener("pointermove", (e) => {
    const r = rail.getBoundingClientRect(),
      f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    hoverTime.textContent = stamp(f * duration);
    hoverTime.style.left =
      Math.min(r.width - 20, Math.max(20, r.width * f)) + "px";
    hoverTime.classList.add("show");
  });
  for (const type of ["pointerleave", "pointercancel", "pointerup"])
    rail.addEventListener(type, () => hoverTime.classList.remove("show"));
  let morph,
    tones = [],
    railShown = false,
    hasEntered = false;
  function analyze(animate = false) {
    const w = rail.clientWidth,
      h = rail.clientHeight,
      r = Math.min(devicePixelRatio || 1, 3);
    if (!w || !h) return;
    const n = Math.max(1, Math.floor(w / 4.6)),
      x = data[mode];
    const levels = Array.from({ length: n }, (_, i) => {
      const a = Math.floor((i * x.length) / n),
        b = Math.floor(((i + 1) * x.length) / n);
      let power = 0;
      for (let j = a; j < b; j++) power += x[j] * x[j];
      return Math.sqrt(power / Math.max(1, b - a));
    });
    const peak = Math.max(0.00001, ...levels);
    const goal = levels.map((v, i) => {
      const local =
        0.78 * v + 0.11 * ((levels[i - 1] ?? v) + (levels[i + 1] ?? v));
      return Math.max(1.1, (h - 5) * 0.5 * (local / peak) ** 0.79);
    });
    const old = bars,
      colors = tones;
    cancelAnimationFrame(morph);
    if (wave.width !== Math.round(w * r) || wave.height !== Math.round(h * r)) {
      wave.width = Math.round(w * r);
      wave.height = Math.round(h * r);
    }
    if (motion.matches || !railShown || !animate) {
      bars = goal;
      tones = goal.map(() => mode);
      draw();
      return;
    }
    const entering = animate === "enter";
    const spread = entering ? 315 : 165,
      settle = entering ? 235 : 185;
    const started = performance.now();
    bars = new Array(n);
    tones = new Array(n);
    function transition(now) {
      const elapsed = now - started;
      for (let i = 0; i < n; i++) {
        const t = Math.max(
          0,
          Math.min(1, (elapsed - (spread * i) / n) / settle),
        );
        const f = t * t * (3 - 2 * t);
        const from = entering ? 0 : (old[i] ?? goal[i]);
        bars[i] = from + (goal[i] - from) * f;
        tones[i] = entering ? mode : (colors[i] ?? mode) * (1 - f) + mode * f;
      }
      draw();
      if (elapsed < spread + settle) morph = requestAnimationFrame(transition);
    }
    transition(started);
  }
  const waveColors = Array.from({ length: 33 }, (_, i) => {
    const f = i / 32;
    return (
      "rgb(" +
      Math.round(185 - 29 * f) +
      "," +
      Math.round(183 - 47 * f) +
      "," +
      Math.round(201 + 21 * f) +
      ")"
    );
  });
  // Preserve the recorded envelope and cursor while the demo is idle.
  let idleFrame,
    idleTime = 0,
    idleAmount = 0;
  function wakeWave() {
    if (
      !idleFrame &&
      railShown &&
      !playing &&
      !motion.matches &&
      !document.hidden
    )
      idleFrame = requestAnimationFrame(idleWave);
  }
  function idleWave(now) {
    idleFrame = 0;
    if (!railShown || playing || motion.matches || document.hidden) return;
    if (now - idleTime >= 30) {
      idleTime = now;
      idleAmount = Math.min(1, idleAmount + 0.11);
      draw();
    }
    wakeWave();
  }
  document.addEventListener("visibilitychange", wakeWave);
  function draw() {
    const w = rail.clientWidth,
      h = rail.clientHeight,
      g = wave.getContext("2d"),
      f = at / duration;
    if (!w) return;
    g.setTransform(wave.width / w, 0, 0, wave.height / h, 0, 0);
    g.clearRect(0, 0, w, h);
    g.lineWidth = 2.5;
    g.lineCap = "round";
    bars.forEach((y, i) => {
      if (y < 0.08) return;
      const px = ((i + 0.5) * w) / bars.length;
      if (idleAmount) {
        const phase = idleTime * 0.003;
        const drift =
          0.13 * Math.sin(i * 0.24 - phase) +
          0.08 * Math.sin(i * 0.44 - phase * 1.54);
        y = Math.min(h / 2 - 2, y * (1 + idleAmount * drift));
      }
      g.strokeStyle =
        px <= w * f ? "#6954ce" : waveColors[Math.round(tones[i] * 32)];
      g.beginPath();
      g.moveTo(px, h / 2 - y);
      g.lineTo(px, h / 2 + y);
      g.stroke();
    });
    $("#cursor").style.transform = "translateX(" + w * f + "px)";
  }
  new ResizeObserver(() => analyze()).observe(rail);
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) {
      railShown = false;
      return;
    }
    if (railShown) return;
    railShown = true;
    wakeWave();
    if (!hasEntered) {
      hasEntered = true;
      analyze(playing || at > 0 ? false : "enter");
    }
  }).observe(rail);
  motion.addEventListener("change", () => {
    idleAmount = 0;
    analyze();
    wakeWave();
  });
  function update() {
    seek.value = at;
    elapsed.textContent = stamp(at);
    seek.setAttribute("aria-valuetext", stamp(at));
    draw();
  }
  function stop() {
    playing = false;
    wakeWave();
    cancelAnimationFrame(frame);
    window.setSpectrum(0, 0, 0);
    equalizer.classList.remove("live");
    channels.forEach(([s, g]) => {
      s.stop();
      s.disconnect();
      g.disconnect();
    });
    channels = [];
    play.classList.remove("active");
    play.setAttribute("aria-label", play.dataset.play);
  }
  function tick() {
    if (!playing) return;
    at = Math.max(0, ctx.currentTime - start);
    spectrum();
    if (at >= duration) {
      at = duration;
      stop();
    } else frame = requestAnimationFrame(tick);
    update();
  }
  function run() {
    const t = ctx.currentTime + 0.018;
    start = t - at;
    buffers ??= data.map((d) => {
      let b = ctx.createBuffer(1, d.length, 48000);
      b.copyToChannel(d, 0);
      return b;
    });
    channels = buffers.map((b, i) => {
      let s = ctx.createBufferSource(),
        g = ctx.createGain();
      s.buffer = b;
      g.gain.value = +(mode === i);
      s.connect(g).connect(analyser);
      s.start(t, at);
      return [s, g];
    });
    playing = true;
    idleAmount = 0;
    equalizer.classList.add("live");
    play.classList.add("active");
    play.setAttribute("aria-label", play.dataset.pause);
    frame = requestAnimationFrame(tick);
  }
  play.onclick = async () => {
    if (playing) {
      at = Math.max(0, ctx.currentTime - start);
      stop();
      update();
      return;
    }
    try {
      if (!ctx) {
        ctx = new AudioContext();
        master = ctx.createGain();
        master.gain.value = +volume.value;
        master.connect(ctx.destination);
        analyser = ctx.createAnalyser();
        analyser.fftSize = 2048;
        analyser.smoothingTimeConstant = 0.66;
        analyser.minDecibels = -86;
        analyser.maxDecibels = -26;
        frequencies = new Uint8Array(analyser.frequencyBinCount);
        analyser.connect(master);
      }
      await ctx.resume();
      if (at >= duration) at = 0;
      if (!playing) run();
    } catch {
      $("#error").hidden = false;
    }
  };
  toggle.querySelectorAll("button").forEach(
    (b, i) =>
      (b.onclick = () => {
        mode = i;
        toggle.dataset.mode = i;
        toggle
          .querySelectorAll("button")
          .forEach((x, j) => x.setAttribute("aria-pressed", j === mode));
        channels.forEach(([, g], j) => {
          const p = g.gain,
            t = ctx.currentTime;
          p.cancelScheduledValues(t);
          p.setValueAtTime(p.value, t);
          p.linearRampToValueAtTime(+(j === mode), t + 0.018);
        });
        analyze(true);
      }),
  );
  seek.oninput = () => {
    at = +seek.value;
    if (playing) {
      stop();
      if (at < duration) run();
    }
    update();
  };
  volume.oninput = () => {
    const v = +volume.value;
    if (v) previous = v;
    if (master) master.gain.setTargetAtTime(v, ctx.currentTime, 0.01);
    sound.classList.toggle("muted", !v);
    sound.setAttribute(
      "aria-label",
      v ? sound.dataset.mute : sound.dataset.unmute,
    );
    volume.style.setProperty("--v", v * 100 + "%");
  };
  sound.onclick = () => {
    volume.value = +volume.value ? 0 : previous;
    volume.oninput();
  };
  volume.oninput();
  const loading = {};
  const list = $("#scenes"),
    options = [...list.children];
  let active = 0,
    requested = 0;
  function highlight(i) {
    active = i;
    options.forEach((option, j) =>
      option.classList.toggle("highlight", i === j),
    );
    scene.setAttribute("aria-activedescendant", options[i].id);
  }
  function showChoices(open) {
    list.hidden = !open;
    scene.setAttribute("aria-expanded", open);
    if (open) highlight(requested);
    else scene.removeAttribute("aria-activedescendant");
  }
  function setChoice(i) {
    requested = i;
    scene.querySelector("span").textContent = options[i].textContent;
    options.forEach((option, j) =>
      option.setAttribute("aria-selected", i === j),
    );
  }
  scene.onclick = () => {
    scene.focus({ preventScroll: true });
    showChoices(list.hidden);
  };
  scene.onkeydown = (e) => {
    const key = e.key;
    if (key === "Tab" || key === "Escape") {
      showChoices(false);
      return;
    }
    if (["Enter", " "].includes(key)) {
      e.preventDefault();
      if (list.hidden) showChoices(true);
      else choose(active);
    } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(key)) {
      e.preventDefault();
      if (list.hidden) showChoices(true);
      highlight(
        key === "Home"
          ? 0
          : key === "End"
            ? options.length - 1
            : Math.max(
                0,
                Math.min(
                  options.length - 1,
                  active + (key === "ArrowDown" ? 1 : -1),
                ),
              ),
      );
    }
  };
  options.forEach((option, i) => {
    option.onpointermove = () => highlight(i);
    option.onclick = () => choose(i);
  });
  document.addEventListener("pointerdown", (e) => {
    if (!list.hidden && !scene.parentNode.contains(e.target))
      showChoices(false);
  });
  scene.onblur = () => {
    if (!list.hidden) showChoices(false);
  };
  list.onmousedown = (e) => e.preventDefault();
  async function choose(i) {
    showChoices(false);
    scene.focus({ preventScroll: true });
    setChoice(i);
    try {
      if (!samples[i]) await (loading[i] ??= loadSample(i));
      if (requested !== i) return;
      const resume = playing;
      stop();
      selected = i;
      data = decode(i);
      buffers = null;
      if (at >= duration) at = 0;
      analyze(true);
      update();
      if (resume) run();
      $("#error").hidden = true;
    } catch {
      delete loading[i];
      if (requested !== i) return;
      setChoice(selected);
      $("#error").hidden = false;
    }
  }
}
initPlayer().catch(() => {
  $("#error").hidden = false;
  play.disabled = true;
});
$("#sources").onclick = () => $("#credits").showModal();
const credits = $("#credits");
credits.onclick = (e) => {
  if (e.target === credits) credits.close();
};
credits.querySelector(".dismiss").onclick = () => credits.close();
const menu = $("#menu");
menu.onclick = () => {
  let open = $("nav").classList.toggle("open");
  menu.setAttribute("aria-expanded", open);
};
document.addEventListener("click", (e) => {
  if (!menu.contains(e.target)) {
    $("nav").classList.remove("open");
    menu.setAttribute("aria-expanded", false);
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && $("nav").classList.contains("open")) {
    menu.click();
    menu.focus();
  }
});
// Vary the spacing and envelope of the illustrative tracks, separate from the PCM player.
document.querySelectorAll(".mini-wave").forEach((el, i) => {
  const count = el.closest(".filter")
    ? 23
    : el.closest(".privacy-art")
      ? 40
      : 67;
  for (let j = 0; j < count; j++) {
    const x = j / count;
    const envelope = Math.sin(Math.PI * x) ** 0.55;
    const energy = Math.abs(
      Math.sin(j * 0.38 + i * 8) * 0.5 +
        Math.sin(j * 0.13 - i) * 0.36 +
        Math.cos(j * 2.19 + i) * 0.26,
    );
    const bar = document.createElement("i");
    bar.style.height = Math.min(98, 5 + envelope * (10 + energy * 85)) + "%";
    bar.style.setProperty("--lag", Math.round(280 * x) + "ms");
    bar.style.setProperty("--phase", -j * 0.065 - i * 0.3 + "s");
    el.append(bar);
  }
});
// Illustrate a masked input and the sound that still reaches the mic.
const signal = $(".signal"),
  dots = signal.querySelectorAll(".mask i");
const peaks = [6, 15, 27, 35, 41, 55, 63, 74, 83];
for (let n = 0; n < 90; n++) {
  const height =
    3 +
    Math.max(
      ...peaks.map(
        (p, j) =>
          Math.exp(-Math.abs(p - n) * 0.67) * (54 + 22 * Math.sin(j * 8)),
      ),
    );
  const bar = document.createElementNS("http://www.w3.org/2000/svg", "rect");
  for (const [key, value] of Object.entries({
    x: 4 * n,
    y: 44 - height / 2,
    width: 2.5,
    height,
    rx: 1.25,
  }))
    bar.setAttribute(key, value);
  bar.style.setProperty("--phase", -n * 0.055 + "s");
  $(".trace").append(bar);
}
