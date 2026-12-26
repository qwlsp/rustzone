// Quiet shapes behind the page, which roll out of the way of the pointer.
// They are ordinary elements that scroll with the page, so scrolling costs no
// script at all. Script only runs while a shape is actually moving.

(() => {
  "use strict";

  // x is a share of the width, y a share of the screen height, r is in pixels at 1440 wide.
  const PATTERN = [
    { kind: "disc", x: 0.05, y: 0.3, r: 118, ink: "soft" },
    { kind: "half", x: 0.955, y: 0.26, r: 140, ink: "soft", turn: 0.6 },
    { kind: "bars", x: 0.96, y: 0.8, r: 84, ink: "deep" },
    { kind: "quarter", x: 0.04, y: 0.86, r: 140, ink: "soft", turn: -0.4 },
    { kind: "ring", x: 0.885, y: 0.6, r: 62, ink: "accent" },
    { kind: "triangle", x: 0.135, y: 0.63, r: 52, ink: "deep", turn: 0.3 },
    { kind: "disc", x: 0.865, y: 0.13, r: 26, ink: "soft" },
    { kind: "disc", x: 0.17, y: 0.1, r: 30, ink: "light" },
    { kind: "half", x: 0.03, y: 1.5, r: 120, ink: "soft", turn: 2.2 },
    { kind: "ring", x: 0.97, y: 1.55, r: 100, ink: "deep" },
    { kind: "quarter", x: 0.96, y: 2.1, r: 130, ink: "soft", turn: 0.8 },
    { kind: "bars", x: 0.03, y: 2.2, r: 90, ink: "deep", turn: -0.5 },
  ];
  const TALL = 2.6; // screens before the pattern repeats

  // Drawn in a box from -100 to 100, where 100 is the radius.
  const bars = Array.from({ length: 6 }, (_, i) => `M-100 ${-100 + i * 36}h200v17h-200z`).join("");
  const PATH = {
    disc: "M-100 0a100 100 0 1 0 200 0a100 100 0 1 0-200 0z",
    half: "M-100-40a100 100 0 0 0 200 0z",
    quarter: "M-50-50h120a120 120 0 0 1-120 120z",
    triangle: "M0-100L100 80H-100z",
    bars,
    ring: "M-97 0a97 97 0 1 0 194 0a97 97 0 1 0-194 0zM-63 0a63 63 0 1 1 126 0a63 63 0 1 1-126 0z",
  };

  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const layer = document.createElement("div");
  layer.className = "shapes";
  layer.setAttribute("aria-hidden", "true");
  document.body.prepend(layer);

  const pointer = { x: -1e4, y: -1e4 };
  let shapes = [];
  let width = 0;
  let height = 0;
  let running = false;

  function layout() {
    const W = document.documentElement.clientWidth;
    const page = document.body.offsetHeight;
    if (W === width && page === height) return;
    width = W;
    height = page;
    const unit = Math.min(Math.max(W / 1440, 0.5), 1.9);
    const H = Math.min(innerHeight, W * 1.9);

    layer.textContent = "";
    shapes = [];
    for (let n = 0; n * TALL * H < page; n++) {
      for (const p of PATTERN) {
        const r = p.r * unit;
        // Phones have no side margins, so the blue ring moves to the very edge.
        const x = (W < 720 && p.ink === "accent" ? 0.965 : p.x) * W;
        const y = (p.y + n * TALL) * H;
        if (y - r > page) continue;
        const ink = n && p.ink === "accent" ? "soft" : p.ink;
        const el = document.createElement("div");
        el.style.cssText = `left:${x - r}px;top:${y - r}px;width:${r * 2}px;height:${r * 2}px;color:var(--shape-${ink})`;
        el.innerHTML = `<svg viewBox="-100 -100 200 200"><path d="${PATH[p.kind]}"/></svg>`;
        layer.append(el);
        const s = { el, x, y, r, turn: p.turn || 0, angle: p.turn || 0, dx: 0, dy: 0, vx: 0, vy: 0, spin: 0, awake: false };
        place(s);
        shapes.push(s);
      }
    }
  }

  function place(s) {
    s.el.style.transform = `translate(${s.dx}px, ${s.dy}px) rotate(${s.angle}rad)`;
  }

  // The pointer shoves a shape away, and a loose spring brings it back.
  function move(s) {
    const dx = s.x + s.dx - pointer.x;
    const dy = s.y + s.dy - pointer.y;
    const d = Math.hypot(dx, dy) || 1;
    const reach = s.r + 90;
    const pushed = d < reach;
    if (!pushed && !s.awake) return;
    if (pushed) {
      s.vx += (dx / d) * (reach - d) * 0.03;
      s.vy += (dy / d) * (reach - d) * 0.03;
      s.spin += dx * 0.0004;
    }
    s.vx = (s.vx - s.dx * 0.012) * 0.92;
    s.vy = (s.vy - s.dy * 0.012) * 0.92;
    s.spin = (s.spin + (s.turn - s.angle) * 0.004) * 0.95;
    s.dx += s.vx;
    s.dy += s.vy;
    s.angle += s.spin;
    const calm = Math.abs(s.vx) + Math.abs(s.vy) < 0.02 && Math.abs(s.spin) < 0.0002;
    const awake = !calm;
    if (awake !== s.awake) s.el.style.willChange = awake ? "transform" : "";
    s.awake = awake;
    place(s);
  }

  // Fixed steps, so shapes move at the same speed on a 60 Hz and a 144 Hz screen.
  const STEP = 1000 / 60;
  let last = 0;
  let owed = 0;
  function frame(now) {
    owed += Math.min(Math.max(now - last, 0), 50);
    last = now;
    for (; owed >= STEP; owed -= STEP) shapes.forEach(move);
    running = shapes.some((s) => s.awake);
    if (running) requestAnimationFrame(frame);
  }

  function near() {
    return shapes.some((s) => Math.hypot(s.x + s.dx - pointer.x, s.y + s.dy - pointer.y) < s.r + 90);
  }

  addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" || still.matches) return;
    pointer.x = e.pageX;
    pointer.y = e.pageY;
    if (running || !near()) return;
    running = true;
    last = performance.now();
    owed = STEP;
    requestAnimationFrame(frame);
  }, { passive: true });
  document.documentElement.addEventListener("pointerleave", () => (pointer.x = pointer.y = -1e4));

  let timer = 0;
  new ResizeObserver(() => {
    clearTimeout(timer);
    timer = setTimeout(layout, 120);
  }).observe(document.body);
  layout();
})();
