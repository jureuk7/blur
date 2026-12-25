// A scene uses ten beats. Each cue has a start and an end on the same clock.
(() => {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  if (!("IntersectionObserver" in window) || !Element.prototype.animate) return;
  const ease = "cubic-bezier(.22,.82,.24,1)";
  const scenes = new Map();
  function play(root) {
    if (reduced.matches || scenes.has(root)) return;
    const animations = [];
    scenes.set(root, animations);
    root.classList.add("in-view");
    const beat = root.matches(".hero")
      ? 194
      : root.matches("#faq,.final,#demo")
        ? 99
        : 165;
    const find = (selector) => root.querySelector(selector);
    const each = (selector, fn) => root.querySelectorAll(selector).forEach(fn);
    function cue(el, start, end, frames, easing = ease) {
      if (!el) return;
      animations.push(
        el.animate(frames, {
          delay: start * beat,
          duration: (end - start) * beat,
          easing,
          fill: "backwards",
        }),
      );
    }
    function rise(el, start, end, distance = 16) {
      cue(el, start, end, [
        { opacity: 0, transform: "translateY(" + distance + "px)" },
        { opacity: 1, transform: "none" },
      ]);
    }
    function wipe(el, start, end, reverse = false, easing = ease) {
      cue(
        el,
        start,
        end,
        [
          { clipPath: reverse ? "inset(0 0 0 100%)" : "inset(0 100% 0 0)" },
          { clipPath: "inset(0 0 0 0)" },
        ],
        easing,
      );
    }
    function pulse(el, start, end) {
      cue(
        el,
        start,
        end,
        [{ scale: 1 }, { scale: 1.13, offset: 0.38 }, { scale: 1 }],
        "ease-in-out",
      );
    }
    if (root.matches(".hero")) {
      const starts = [0, 1, 1.9, 3.1, 4, 4.9, 5.65, 6.4];
      each(".phrase>*", (el, i) => {
        const t = starts[i];
        if (el.matches("span")) {
          cue(el, t, t + 2.45, [
            {
              opacity: 0,
              transform: "translateY(.38em) rotateX(-32deg)",
              filter: "blur(6px)",
            },
            { opacity: 1, transform: "none", filter: "blur(0px)" },
          ]);
        } else {
          cue(el, t, t + 2.6, [
            { opacity: 0, scale: 0.36, rotate: "-25deg" },
            { opacity: 1, scale: 1.1, rotate: "4deg", offset: 0.66 },
            { opacity: 1, scale: 1, rotate: "0deg" },
          ]);
        }
      });
      cue(
        find(".lid"),
        1.3,
        3.35,
        [
          { transform: "rotate(-26deg)" },
          { transform: "rotate(11deg)", offset: 0.62 },
          { transform: "rotate(0deg)" },
        ],
        "ease-in-out",
      );
      cue(find(".heart path"), 4, 5.9, [
        { strokeDasharray: "1", strokeDashoffset: "1", fillOpacity: 0 },
        { strokeDasharray: "1", strokeDashoffset: "0", fillOpacity: 1 },
      ]);
      pulse(find(".heart"), 6.6, 8.35);
      rise(find("p"), 6.7, 9);
      rise(find(".actions"), 7.1, 9.65);
      rise(find(".platform-note"), 7.5, 10);
      return;
    }
    if (root.id === "demo") {
      rise(find(".demohead"), 0, 4);
      rise(find("#play"), 1.5, 5);
      rise(find(".timing"), 4, 8);
      rise(find(".demofoot"), 5.5, 10);
      return;
    }
    if (root.id === "results") {
      rise(find(".results-intro"), 0, 2.5, 10);
      rise(find(".scores > div:first-child"), 0.65, 3, 9);
      rise(find(".scores > div:last-child"), 2.6, 5, 9);
      rise(find("details"), 3, 5.6, 6);
      const dots = root.querySelectorAll(".results-wave use");
      dots.forEach((column, i) => {
        const start = 1.35 + (3.8 * i) / (dots.length - 1);
        cue(column, start, start + 1.9, [
          { opacity: 0, transform: "scale(.5) translateY(8px)" },
          { transform: "scale(1.05)", offset: 0.72 },
          { transform: "none" },
        ]);
      });
      return;
    }
    if (root.id === "faq" || root.matches(".final")) {
      each("h2,details,.builds>a,.download-note,.security-link", (el, i) =>
        rise(el, i * 1.25, i * 1.25 + 5),
      );
      return;
    }
    // Show the original signal first, then sweep the change across the illustration.
    function reshape(selector, start, spread, fromEdges = false) {
      const bars = root.querySelectorAll(selector);
      if (!bars.length) return;
      const paint = bars[0].tagName === "rect" ? "fill" : "backgroundColor";
      const color = getComputedStyle(bars[0])[paint];
      bars.forEach((bar, i) => {
        const x = i / (bars.length - 1);
        const t = start + spread * (fromEdges ? 1 - Math.abs(2 * x - 1) : x);
        const initial = 0.76 + 0.47 * Math.sin(i * 1.79);
        cue(bar, t, t + 1.25, [
          { [paint]: "#9895aa", transform: "scaleY(" + initial + ")" },
          { [paint]: "#aa94ff", transform: "scaleY(1.15)", offset: 0.48 },
          { [paint]: color, transform: "none" },
        ]);
      });
    }
    each(".story-copy .section-name,h2 span", (el, i) =>
      rise(el, i * 0.82, i * 0.82 + 3.5),
    );
    rise(find(".story-copy p span:first-child"), 1.9, 4.5, 9);
    rise(find(".story-copy p span:last-child"), 5.3, 8.5, 9);
    const art = find(".signal,.studio,.stems,.personal-art,.privacy-art");
    rise(art, 1, 4.5, 12);
    if (find(".signal")) {
      wipe(find(".trace"), 1.8, 6.3, false, "linear");
      pulse(find(".mask svg"), 6.5, 10);
      reshape(".trace rect", 6.3, 2.45);
      each(".mask i", (dot, i) => {
        const t = 1.8 + ([6, 15, 27, 35, 41, 55, 63, 74, 83][i] * 4.5) / 90;
        cue(dot, t, t + 0.8, [
          { opacity: 0, scale: 0.25 },
          { opacity: 1, scale: 1.2 },
          { opacity: 1, scale: 1 },
        ]);
      });
    } else if (root.id === "live") {
      rise(find(".mixer"), 2, 5);
      each(".meter", (el, i) =>
        cue(
          el,
          3 + i * 0.18,
          9.8 + i * 0.18,
          [0, 0.62, 0.41, 0.91, 0.8, 0.97, 0.71, 1].map((v) => ({
            clipPath: "inset(0 " + (100 - v * 100) + "% 0 0)",
          })),
          "ease-in-out",
        ),
      );
      cue(find(".filter > i"), 2, 7.5, [
        { backgroundColor: "#63626c" },
        { backgroundColor: "#63626c", offset: 0.69 },
        { backgroundColor: "#7662d2" },
      ]);
      cue(find(".filter b"), 5.8, 7.5, [
        { transform: "translateX(-13px)" },
        { transform: "none" },
      ]);
      reshape(".filter .mini-wave i", 6.5, 2.25);
      pulse(find(".filter img"), 7.4, 10);
    } else if (root.id === "recording") {
      reshape(".stems > div:first-child .mini-wave i", 5.2, 3.25);
      cue(find(".stems > div:first-child"), 5, 7, [
        { backgroundColor: "transparent", color: "#535b69" },
        { backgroundColor: "#f6f4fd", color: "#6954ce" },
      ]);
      each(".stems>div", (row, i) => {
        rise(row, 1.8 + i * 0.65, 4.3 + i * 0.65);
        row.style.setProperty("--wave-start", 320 + i * 80 + "ms");
        rise(
          row.querySelector("small"),
          i ? 5 + i * 0.6 : 7.4,
          i ? 7.6 + i * 0.6 : 10,
          6,
        );
      });
    } else if (root.id === "personal") {
      reshape(".model .mini-wave i", 6, 2.7, true);
      rise(find(".model .mic"), 2, 4.5);
      rise(find(".model .keys"), 4.6, 7);
      pulse(find(".model .keys"), 6, 8);
      pulse(find(".model .mic"), 8, 10);
    } else if (root.id === "security") {
      rise(find(".lock"), 1.5, 4);
      cue(
        find(".shackle"),
        1,
        7,
        [
          { transform: "rotate(-29deg)" },
          { transform: "rotate(-29deg)", offset: 0.54 },
          { transform: "rotate(-32deg)", offset: 0.64 },
          { transform: "rotate(0deg)", offset: 0.88 },
          { transform: "rotate(-2deg)", offset: 0.94 },
          { transform: "rotate(0deg)" },
        ],
        "linear",
      );
      cue(
        find(".lock svg"),
        6.2,
        8.45,
        [
          { transform: "none" },
          { transform: "translateY(3px) scale(.94)" },
          { transform: "none" },
        ],
        "ease-out",
      );
    }
  }
  // Entrances run once per page load. Only pause ambient motion off screen.
  const observer = new IntersectionObserver(
    (entries) => {
      for (const {
        target,
        isIntersecting,
        intersectionRatio,
        boundingClientRect: r,
      } of entries) {
        target.classList.toggle("offscreen", !isIntersecting);
        if (!isIntersecting || scenes.has(target)) continue;
        if (intersectionRatio < 0.13 && !(r.top < 0 && r.bottom > innerHeight))
          continue;
        if (reduced.matches || target.contains(document.activeElement)) {
          scenes.set(target, []);
        } else {
          play(target);
        }
      }
    },
    { threshold: [0, 0.13] },
  );
  function finish(root) {
    scenes.get(root)?.forEach((animation) => animation.finish());
    scenes.set(root, []);
  }
  document
    .querySelectorAll(".hero,#demo,.story,#results,#security,#faq,.final")
    .forEach((root) => {
      observer.observe(root);
      root.addEventListener("focusin", () => finish(root));
    });
  reduced.addEventListener("change", () => {
    if (reduced.matches) scenes.forEach((_, root) => finish(root));
  });
})();
