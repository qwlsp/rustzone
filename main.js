// RustZone landing page.
// 1. Point the download buttons at the right build for the visitor's OS.
// 2. Gravity: the hero tiles hover in place at the top of the page. Scroll and
//    they drop onto the screenshots and pile up at the bottom of the screen.
//    Grab and throw them with the mouse. Scroll back to the top and they fly home.

(() => {
  "use strict";

  /* ---------- Download buttons ---------- */

  // Pick the right binary from the latest GitHub release for this OS. Without
  // JS, or if the API call fails, the buttons fall back to the releases page.
  const REPO = "qwlsp/rustzone";
  const ua = navigator.userAgent;
  const os = /Android/i.test(ua) ? "Android"
    : /iPhone|iPad|iPod/i.test(ua) ? null
    : /Mac/i.test(ua) ? "macOS"
    : /Win/i.test(ua) ? "Windows"
    : /Linux|X11|CrOS/i.test(ua) ? "Linux"
    : null;
  const ASSET = {
    macOS: /\.dmg$/i,
    Windows: /setup\.exe$/i,
    Linux: /x86_64\.tar\.gz$/i,
    Android: /arm64-v8a\.apk$/i,
  };

  const buttons = [...document.querySelectorAll("[data-download]")];
  if (os) {
    for (const b of buttons) b.querySelector("[data-download-label]").textContent = `Download for ${os}`;
    latestRelease()
      .then((rel) => {
        const asset = rel.assets.find((a) => ASSET[os].test(a.name));
        if (!asset) return;
        const mb = (asset.size / 1048576).toFixed(0);
        for (const b of buttons) {
          b.href = asset.browser_download_url;
          b.title = `${asset.name} (${mb} MB)`;
          b.removeAttribute("target");
        }
      })
      .catch(() => {});
  }

  for (const btn of document.querySelectorAll("[data-copy]")) {
    let resetTimer = 0;
    btn.addEventListener("click", () => {
      const cmd = btn.dataset.copy;
      navigator.clipboard?.writeText(cmd).catch(() => {});
      btn.dataset.copied = "true";
      clearTimeout(resetTimer);
      resetTimer = setTimeout(() => delete btn.dataset.copied, 1600);
    });
  }

  async function latestRelease() {
    const KEY = "rz-latest-release";
    try {
      const cached = JSON.parse(sessionStorage.getItem(KEY));
      if (cached && Date.now() - cached.at < 36e5) return cached.rel;
    } catch {}
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!res.ok) throw new Error(res.status);
    const { tag_name, assets } = await res.json();
    const rel = { tag_name, assets: assets.map(({ name, size, browser_download_url }) => ({ name, size, browser_download_url })) };
    try { sessionStorage.setItem(KEY, JSON.stringify({ at: Date.now(), rel })); } catch {}
    return rel;
  }

  /* ---------- Gravity ---------- */

  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  const ready = new Promise((res) => (document.readyState === "complete" ? res() : addEventListener("load", res, { once: true })));

  ready
    .then(() => document.fonts?.ready)
    .then(() => {
      const hero = document.querySelector(".hero");
      const anims = hero ? hero.getAnimations({ subtree: true }) : [];
      return Promise.allSettled(anims.map((a) => a.finished));
    })
    .then(() => window.Matter && startGravity());

  function startGravity() {
    const { Engine, Bodies, Body, Composite, Constraint, Query } = Matter;

    const TILE = 0x1;
    const SOLID = 0x2;
    const STEP = 1000 / 60;
    const MAX_SPEED = 38;
    const HOME_SCROLL = 24; // px from the top that counts as "home"

    const anchors = [...document.querySelectorAll(".tiles .tile")];
    if (!anchors.length) return;

    const engine = Engine.create({ gravity: { x: 0, y: 1.35 } });
    const world = engine.world;

    const layer = document.createElement("div");
    layer.className = "tile-layer";
    layer.setAttribute("aria-hidden", "true");

    const tiles = anchors.map((anchor, i) => ({
      anchor,
      card: anchor.querySelector(".tile-card"),
      shape: anchor.dataset.shape || "rect",
      phase: i * 1.7,
      body: null,
      w: 0,
      h: 0,
      home: { x: 0, y: 0, angle: 0 },
      prev: { x: 0, y: 0, angle: 0 },
    }));

    let solids = [];
    let walls = [];
    let floor = null;
    let docH = 0;
    let floorTop = 0;
    let wasHome = true;
    let grab = null; // { constraint, tile }

    const deg = (v) => ((parseFloat(v) || 0) * Math.PI) / 180;
    const wrap = (a) => Math.atan2(Math.sin(a), Math.cos(a));
    const atHome = () => scrollY < HOME_SCROLL;
    const viewportFloor = () => Math.min(scrollY + innerHeight, docH);

    function measureHomes() {
      for (const t of tiles) {
        const r = t.anchor.getBoundingClientRect();
        t.w = t.anchor.offsetWidth || r.width;
        t.h = t.anchor.offsetHeight || r.height;
        t.home = {
          x: r.left + scrollX + r.width / 2,
          y: r.top + scrollY + r.height / 2,
          angle: deg(getComputedStyle(t.anchor).getPropertyValue("--rot")),
        };
      }
    }

    function buildStatics() {
      Composite.remove(world, [...solids, ...walls, ...(floor ? [floor] : [])]);
      layer.style.height = "0px";
      docH = document.documentElement.scrollHeight;
      layer.style.height = `${docH}px`;
      const W = document.documentElement.clientWidth;

      // Anything marked data-solid is something the tiles can land on.
      solids = [];
      for (const el of document.querySelectorAll("[data-solid]")) {
        const w = el.offsetWidth;
        const h = el.offsetHeight;
        if (!w || !h) continue;
        const r = el.getBoundingClientRect();
        solids.push(
          Bodies.rectangle(r.left + scrollX + r.width / 2, r.top + scrollY + r.height / 2, w, h, {
            isStatic: true,
            angle: deg(getComputedStyle(el).rotate),
            chamfer: { radius: Math.min(16, w / 4, h / 4) },
            friction: 0.6,
            collisionFilter: { category: SOLID, mask: TILE },
          }),
        );
      }

      const wall = (x) =>
        Bodies.rectangle(x, docH / 2, 400, docH * 3, {
          isStatic: true,
          collisionFilter: { category: SOLID, mask: TILE },
        });
      walls = [wall(-200), wall(W + 200)];

      floorTop = viewportFloor();
      floor = Bodies.rectangle(W / 2, floorTop + 500, W * 3, 1000, {
        isStatic: true,
        friction: 0.8,
        collisionFilter: { category: SOLID, mask: TILE },
      });

      Composite.add(world, [...solids, ...walls, floor]);
    }

    function buildTiles() {
      const W = document.documentElement.clientWidth;
      for (const t of tiles) {
        const prev = t.body;
        const home = atHome() || !prev;
        const x = home ? t.home.x : Math.min(Math.max(prev.position.x, t.w / 2), W - t.w / 2);
        const y = home ? t.home.y : Math.min(prev.position.y, docH - t.h / 2);
        if (prev) Composite.remove(world, prev);

        const opts = {
          angle: home ? t.home.angle : prev.angle,
          restitution: t.shape === "circle" ? 0.48 : 0.32,
          friction: 0.5,
          frictionStatic: 0.8,
          frictionAir: 0.012,
          density: 0.002,
          collisionFilter: { category: TILE, mask: 0 },
        };

        t.body = t.shape === "circle"
          ? Bodies.circle(x, y, Math.min(t.w, t.h) / 2, opts)
          : Bodies.rectangle(x, y, t.w, t.h, { ...opts, chamfer: { radius: Math.min(t.w, t.h) * 0.28 } });
        t.prev = { x, y, angle: t.body.angle };
        Composite.add(world, t.body);

        t.card.style.width = `${t.w}px`;
        t.card.style.height = `${t.h}px`;
      }
      if (grab) {
        Composite.remove(world, grab.constraint);
        grab = null;
      }
    }

    /* --- per-step behaviour --- */

    // Spring back to the hero slot and bob gently, ignoring gravity.
    function hover(t, now) {
      const b = t.body;
      b.collisionFilter.mask = 0;
      b.force.y -= b.mass * engine.gravity.y * engine.gravity.scale;
      const bob = Math.sin(now / 900 + t.phase) * Math.min(t.w, t.h) * 0.05;
      const tilt = Math.sin(now / 1300 + t.phase) * 0.03;
      Body.setVelocity(b, {
        x: b.velocity.x * 0.86 + (t.home.x - b.position.x) * 0.016,
        y: b.velocity.y * 0.86 + (t.home.y + bob - b.position.y) * 0.016,
      });
      Body.setAngularVelocity(b, b.angularVelocity * 0.86 + wrap(t.home.angle + tilt - b.angle) * 0.016);
    }

    // Fall. Collisions switch on only once a tile is clear of whatever it
    // overlapped while hovering, so nothing gets violently shoved out.
    function fall(t) {
      const b = t.body;
      let mask = b.collisionFilter.mask | 0;
      if (!(mask & SOLID) && Query.collides(b, solids).length === 0) mask |= SOLID;
      if (!(mask & TILE)) {
        const others = tiles.filter((o) => o !== t).map((o) => o.body);
        if (Query.collides(b, others).length === 0) mask |= TILE;
      }
      b.collisionFilter.mask = mask;

      const s = b.speed;
      if (s > MAX_SPEED) Body.setVelocity(b, { x: (b.velocity.x / s) * MAX_SPEED, y: (b.velocity.y / s) * MAX_SPEED });
    }

    function kick() {
      for (const t of tiles) {
        if (grab?.tile === t) continue;
        Body.setVelocity(t.body, { x: (Math.random() - 0.5) * 6, y: -Math.random() * 3 });
        Body.setAngularVelocity(t.body, (Math.random() - 0.5) * 0.12);
      }
    }

    function step(now) {
      const home = atHome();
      if (home !== wasHome) {
        if (!home) kick();
        wasHome = home;
      }

      // The floor follows the bottom of the screen down the page, so tiles land
      // where you can see them. It never moves back up while falling.
      const target = viewportFloor();
      floorTop = home ? target : Math.max(floorTop, target);
      Body.setPosition(floor, { x: floor.position.x, y: floorTop + 500 });

      for (const t of tiles) {
        t.prev.x = t.body.position.x;
        t.prev.y = t.body.position.y;
        t.prev.angle = t.body.angle;
        if (grab?.tile === t) continue;
        if (home) hover(t, now);
        else fall(t);
      }
      Engine.update(engine, STEP);
      settle(home);
    }

    function render(alpha = 1) {
      for (const t of tiles) {
        const { position: p, angle } = t.body;
        const x = t.prev.x + (p.x - t.prev.x) * alpha;
        const y = t.prev.y + (p.y - t.prev.y) * alpha;
        const a = t.prev.angle + wrap(angle - t.prev.angle) * alpha;
        t.card.style.transform = `translate3d(${x - t.w / 2}px, ${y - t.h / 2}px, 0) rotate(${a}rad)`;
      }
    }

    let last = performance.now();
    let acc = 0;
    function frame(now) {
      acc += Math.min(now - last, 50);
      last = now;
      while (acc >= STEP) {
        step(now);
        acc -= STEP;
      }
      render(acc / STEP);
      running = calm < 40;
      if (running) requestAnimationFrame(frame);
    }

    // Once every tile has come to rest there is nothing to work out, so the
    // loop stops until something can move them again.
    let running = true;
    let calm = 0;
    function wake() {
      calm = 0;
      if (running) return;
      running = true;
      last = performance.now();
      acc = 0;
      requestAnimationFrame(frame);
    }
    function settle(home) {
      const moved = home || grab || tiles.some(({ body: b, prev: p }) =>
        Math.abs(b.position.x - p.x) + Math.abs(b.position.y - p.y) > 0.08 || Math.abs(b.angle - p.angle) > 0.001);
      calm = moved ? 0 : calm + 1;
    }
    addEventListener("scroll", () => {
      if (running) return;
      const onFloor = () => tiles.some((t) => t.body.bounds.max.y > floorTop - 6);
      if (atHome() !== wasHome || (viewportFloor() > floorTop && onFloor())) wake();
    }, { passive: true });

    /* --- dragging --- */

    function onPointerDown(e, t) {
      if (e.pointerType === "touch" || e.button !== 0) return;
      e.preventDefault();
      t.card.setPointerCapture(e.pointerId);

      const b = t.body;
      const pointA = { x: e.pageX, y: e.pageY };
      const constraint = Constraint.create({
        pointA,
        bodyB: b,
        pointB: { x: pointA.x - b.position.x, y: pointA.y - b.position.y },
        length: 0,
        stiffness: 0.14,
        damping: 0.08,
      });
      if (!atHome()) b.collisionFilter.mask = TILE | SOLID;
      Composite.add(world, constraint);
      grab = { constraint, tile: t };
      wake();

      const move = (ev) => {
        if (grab) grab.constraint.pointA = { x: ev.pageX, y: ev.pageY };
      };
      t.card.addEventListener("pointermove", move);
      t.card.addEventListener(
        "lostpointercapture",
        () => {
          if (grab) Composite.remove(world, grab.constraint);
          grab = null;
          t.card.removeEventListener("pointermove", move);
        },
        { once: true },
      );
    }

    /* --- boot --- */

    measureHomes();
    for (const t of tiles) {
      layer.append(t.card);
      t.card.addEventListener("pointerdown", (e) => onPointerDown(e, t));
      t.card.addEventListener("dragstart", (e) => e.preventDefault());
    }
    document.body.append(layer);
    buildStatics();
    buildTiles();
    render();
    requestAnimationFrame((now) => {
      last = now;
      requestAnimationFrame(frame);
    });

    // Re-measure when the layout changes (resize, late images, fonts).
    let timer = 0;
    let lastW = document.documentElement.clientWidth;
    new ResizeObserver(() => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        const W = document.documentElement.clientWidth;
        measureHomes();
        buildStatics();
        if (W !== lastW) buildTiles();
        lastW = W;
        wake();
      }, 150);
    }).observe(document.body);
  }
})();

// Let visitors inspect the original screenshots without leaving the page.
(() => {
  const viewer = document.querySelector(".viewer");
  const zoom = viewer.querySelector(".viewer-image");
  const preview = zoom.querySelector("img");

  for (const frame of document.querySelectorAll(".shot, .card-shot")) {
    const image = frame.querySelector("img");
    const expand = document.createElement("button");
    expand.className = "expand-shot";
    expand.setAttribute("aria-label", "Enlarge " + image.alt);
    expand.addEventListener("click", () => {
      viewer.querySelector("#viewer-title").textContent = image.alt;
      preview.src = matchMedia("(prefers-color-scheme: dark)").matches ? image.dataset.fullDark : image.dataset.full;
      zoom.setAttribute("aria-pressed", "false");
      viewer.showModal();
    });
    frame.append(expand);
  }

  zoom.addEventListener("click", (event) => {
    const enlarge = zoom.getAttribute("aria-pressed") !== "true";
    const rect = preview.getBoundingClientRect();
    const x = event.detail ? (event.clientX - rect.left) / rect.width : 0.5;
    const y = event.detail ? (event.clientY - rect.top) / rect.height : 0.5;
    zoom.setAttribute("aria-pressed", String(enlarge));
    if (enlarge) {
      zoom.scrollLeft = x * preview.width - zoom.clientWidth / 2;
      zoom.scrollTop = y * preview.height - zoom.clientHeight / 2;
    }
  });
  viewer.addEventListener("click", (event) => {
    if (event.target === viewer) viewer.close();
  });
})();
