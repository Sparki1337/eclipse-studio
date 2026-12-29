(() => {
  "use strict";

  // splash — заставка запуска: анимация затмения, частицы, скорость и настройки
  const STORAGE_KEY = "cgs-splash";
  const SPEED_STORAGE_KEY = "cgs-splash-speed";
  // Длительность сцены «затмения» при скорости 1× (как в дизайне: диск, наезд тени, кольцо, подпись)
  const BASE_DURATION = 1400;
  const MIN_SPEED = 0.5;
  const MAX_SPEED = 3.0;
  const DEFAULT_SPEED = 1.0;
  const root = document.documentElement;

  const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
  const ss = (a, b, v) => {
    v = clamp((v - a) / (b - a));
    return v * v * (3 - 2 * v);
  };
  const eo = (t) => 1 - Math.pow(1 - t, 3);
  const pc = (p) => Math.floor(p * 100 + 1e-6);

  function prog(t) {
    if (t >= 1) return 1;
    if (t <= 0) return 0;
    return 1 - Math.pow(1 - t, 1.35);
  }

  function sz() {
    return Math.min(
      250,
      Math.max(
        Math.min(window.innerWidth, window.innerHeight) * 0.40,
        Math.min(window.innerWidth * 0.56, window.innerHeight * 0.30)
      )
    );
  }

  function getThemeAccentRgb() {
    try {
      const raw = getComputedStyle(root).getPropertyValue("--accent-rgb").trim();
      if (raw) {
        const parts = raw.split(",").map((s) => parseInt(s.trim(), 10));
        if (parts.length === 3 && parts.every((n) => !isNaN(n))) {
          return parts;
        }
      }
    } catch (_) {}
    return [99, 245, 194];
  }

  function fitCanvas(c, w, h) {
    const r = window.devicePixelRatio || 1;
    c.width = Math.round(w * r);
    c.height = Math.round(h * r);
    const ctx = c.getContext("2d");
    ctx.setTransform(r, 0, 0, r, 0, 0);
    return ctx;
  }

  function isEnabled() {
    try {
      if (root.classList.contains("no-motion")) return false;
      const stored = window.cgsStorage.getItem(STORAGE_KEY);
      if (stored === "0") return false;
      return true;
    } catch (_) {
      return true;
    }
  }

  function getSpeed() {
    try {
      const stored = window.cgsStorage.getItem(SPEED_STORAGE_KEY);
      if (stored !== null) {
        const val = parseFloat(stored);
        if (!isNaN(val) && val >= MIN_SPEED && val <= MAX_SPEED) {
          return Math.round(val * 4) / 4;
        }
      }
    } catch (_) {}
    return DEFAULT_SPEED;
  }

  function updateSpeedRowState(enabled) {
    const row = document.getElementById("pref-row-splash-speed");
    if (row) {
      row.classList.toggle("disabled", !enabled);
    }
  }

  function setSpeed(speed, save = true) {
    const clamped = Math.round(clamp(speed, MIN_SPEED, MAX_SPEED) * 4) / 4;
    const speedInput = document.getElementById("splash-speed");
    const speedVal = document.getElementById("splash-speed-value");

    if (speedInput) {
      speedInput.value = clamped;
      const fillPct = ((clamped - MIN_SPEED) / (MAX_SPEED - MIN_SPEED)) * 100;
      speedInput.style.setProperty("--fill", `${fillPct}%`);
    }

    if (speedVal) {
      speedVal.textContent = `${clamped.toFixed(1)}x`;
    }

    if (save) {
      try {
        window.cgsStorage.setItem(SPEED_STORAGE_KEY, String(clamped));
      } catch (_) {}
    }
    return clamped;
  }

  function setEnabled(on, save = true) {
    root.classList.toggle("no-splash", !on);
    const input = document.getElementById("splash-mode");
    if (input) input.checked = on;
    updateSpeedRowState(on);
    if (save) {
      try {
        window.cgsStorage.setItem(STORAGE_KEY, on ? "1" : "0");
      } catch (_) {}
    }
  }

  const logoImg = window.__splashLogo || new Image();
  if (!logoImg.src) {
    logoImg.src = "./assets/images/icon-loader.png";
  }

  let logoReadyPromise = null;
  function ensureLogoReady() {
    if (!logoReadyPromise) {
      logoReadyPromise = new Promise((resolve) => {
        if (logoImg.complete && logoImg.naturalWidth > 0) {
          resolve(logoImg);
        } else if (typeof logoImg.decode === "function") {
          logoImg.decode().then(() => resolve(logoImg)).catch(() => {
            logoImg.onload = () => resolve(logoImg);
            logoImg.onerror = () => resolve(logoImg);
          });
        } else {
          logoImg.onload = () => resolve(logoImg);
          logoImg.onerror = () => resolve(logoImg);
        }
      });
    }
    return logoReadyPromise;
  }
  ensureLogoReady();

  // Кэш карты точек логотипа — исключает повторное сканирование пикселей
  let cachedPixelMap = null;
  let cachedKey = "";

  let activeRaf = null;
  let activeDismissTimer = null;
  let activeFinishTimer = null;
  let isRunning = false;

  // Показываем окно ОС только после первого кадра — без чёрного экрана
  let windowRevealed = false;
  function revealWindow() {
    if (windowRevealed) return;
    windowRevealed = true;
    try {
      if (window.__TAURI__?.core?.invoke) {
        window.__TAURI__.core.invoke("show_window").catch(() => {});
      }
    } catch (_) {}
  }

  function dismiss(splash, instant = false) {
    if (!splash || splash.classList.contains("splash-dismissed")) return;
    splash.classList.add("splash-dismissed");
    isRunning = false;

    if (activeRaf) {
      cancelAnimationFrame(activeRaf);
      activeRaf = null;
    }
    clearTimeout(activeFinishTimer);
    activeFinishTimer = null;

    const shell = document.querySelector(".app-shell");

    // splash-finished — сигнал модулям начинать фоновые задачи
    try {
      window.dispatchEvent(new CustomEvent("splash-finished"));
    } catch (_) {}

    revealWindow();

    if (instant) {
      splash.classList.add("hidden");
      if (shell) {
        shell.classList.remove("shell-entering");
        shell.classList.add("shell-ready");
      }
      return;
    }

    splash.classList.add("splash-dismissing");
    if (shell) {
      shell.classList.add("shell-entering");
      setTimeout(() => {
        shell.classList.remove("shell-entering");
        shell.classList.add("shell-ready");
      }, 450);
    }

    clearTimeout(activeDismissTimer);
    activeDismissTimer = setTimeout(() => {
      splash.classList.add("hidden");
      splash.classList.remove("splash-dismissing", "done");
    }, 480);
  }

  function drawInitialGlow(ctx, W, H, accentRgb) {
    if (!ctx) return;
    ctx.clearRect(0, 0, W, H);
    const rad = Math.min(W, H) * 0.42;
    const grad = ctx.createRadialGradient(W / 2, H / 2, 4, W / 2, H / 2, rad);
    const [ar, ag, ab] = accentRgb;
    grad.addColorStop(0, `rgba(${ar},${ag},${ab},0.28)`);
    grad.addColorStop(0.5, `rgba(${ar},${ag},${ab},0.08)`);
    grad.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, W, H);
  }

  async function runSplash(options = {}) {
    const splash = document.getElementById("app-splash");
    if (!splash) return;

    const force = Boolean(options.force);
    if (!force && (!isEnabled() || root.classList.contains("no-splash"))) {
      dismiss(splash, true);
      revealWindow();
      return;
    }

    if (activeRaf) {
      cancelAnimationFrame(activeRaf);
      activeRaf = null;
    }
    clearTimeout(activeFinishTimer);
    activeFinishTimer = null;
    clearTimeout(activeDismissTimer);

    isRunning = true;
    splash.classList.remove("hidden", "splash-dismissed", "splash-dismissing", "done");
    // Сцена затмения анимируется CSS: длительность из скорости, перезапуск для повторов
    const sceneDuration = options.duration || Math.round(BASE_DURATION / getSpeed());
    splash.style.setProperty("--k-splash-dur", `${sceneDuration}ms`);
    splash.classList.remove("k-play");
    void splash.offsetWidth;
    splash.classList.add("k-play");

    const box = splash.querySelector(".s4-box");
    const canvas = splash.querySelector("canvas");
    const letters = [...splash.querySelectorAll(".s4-name span")];
    const percentEl = document.getElementById("splash-percent") || splash.querySelector("[data-pct]");

    if (!box || !canvas) {
      dismiss(splash, true);
      return;
    }

    // Частицы нужны только если холст реально показан оформлением
    const canvasStyle = getComputedStyle(canvas);
    const particles = canvasStyle.display !== "none" && canvas.offsetParent !== null;

    const r = box.getBoundingClientRect();
    const W = r.width || 480;
    const H = r.height || 300;
    const accentRgb = getThemeAccentRgb();
    let x = null;
    if (particles) {
      x = fitCanvas(canvas, W, H);
      drawInitialGlow(x, W, H, accentRgb);
    }

    try {
      window.cgsAudio?.playStartup();
    } catch (_) {}

    if (particles) {
      canvas.style.opacity = "1";
      canvas.style.transition = "";
      letters.forEach((l) => l.classList.remove("on"));
      if (percentEl) percentEl.textContent = "0%";
    }

    splash.onclick = (e) => {
      if (e.target.closest("button") || e.target.closest("input")) return;
      dismiss(splash);
    };

    if (particles) await ensureLogoReady();
    if (!isRunning) return;

    const AR = (logoImg.naturalWidth && logoImg.naturalHeight)
      ? (logoImg.naturalWidth / logoImg.naturalHeight)
      : 1;

    let P = [], L = sz();
    const lw = Math.round(L), lh = Math.round(L / AR);
    const st = Math.max(3, Math.round(L / 70));
    const [ar, ag, ab] = accentRgb;
    const isLight = root.dataset.theme === "light";
    const currentKey = `${lw}x${lh}_${st}_${ar},${ag},${ab}_${isLight ? "l" : "d"}`;

    if (!particles) {
      P.st = st;
    } else if (cachedPixelMap && cachedKey === currentKey) {
      P = cachedPixelMap.map((pt) => {
        const a = Math.random() * 6.283;
        const R = Math.max(W, H) * (0.45 + Math.random() * 0.6);
        return {
          tx: pt.tx,
          ty: pt.ty,
          sx: W / 2 + Math.cos(a) * R,
          sy: H / 2 + Math.sin(a) * R,
          th: pt.th,
          c: pt.c,
          ph: Math.random() * 6.28
        };
      });
      P.st = st;
    } else {
      const oc = document.createElement("canvas");
      oc.width = lw;
      oc.height = lh;
      const oc2 = oc.getContext("2d", { willReadFrequently: true });
      oc2.drawImage(logoImg, 0, 0, lw, lh);
      const d = oc2.getImageData(0, 0, lw, lh).data;
      const ox = (W - lw) / 2, oy = (H - lh) / 2;
      const newCache = [];
      P = [];

      for (let yy = 0; yy < lh; yy += st) {
        for (let xx = 0; xx < lw; xx += st) {
          const idx = (yy * lw + xx) * 4;
          if (d[idx + 3] > 120) {
            const origR = d[idx];
            const origG = d[idx + 1];
            const origB = d[idx + 2];
            const lum = (0.299 * origR + 0.587 * origG + 0.114 * origB) / 255;

            let pr, pg, pb;
            if (isLight) {
              const darkAccentR = Math.min(135, Math.max(14, Math.round(ar * 0.52)));
              const darkAccentG = Math.min(135, Math.max(18, Math.round(ag * 0.52)));
              const darkAccentB = Math.min(135, Math.max(28, Math.round(ab * 0.52)));
              pr = Math.round(14 + (darkAccentR - 14) * lum);
              pg = Math.round(18 + (darkAccentG - 18) * lum);
              pb = Math.round(30 + (darkAccentB - 30) * lum);
            } else {
              if (lum > 0.65) {
                const t = (lum - 0.65) / 0.35;
                pr = Math.min(255, Math.round(ar + (255 - ar) * t * 0.85));
                pg = Math.min(255, Math.round(ag + (255 - ag) * t * 0.85));
                pb = Math.min(255, Math.round(ab + (255 - ab) * t * 0.85));
              } else {
                const t = lum / 0.65;
                pr = Math.min(255, Math.round(ar * (0.22 + 0.78 * t)));
                pg = Math.min(255, Math.round(ag * (0.22 + 0.78 * t)));
                pb = Math.min(255, Math.round(ab * (0.22 + 0.78 * t)));
              }
            }

            const th = Math.random() * 0.7 + ((yy / lh) * 0.12);
            const colorStr = `rgb(${pr},${pg},${pb})`;
            const tx = ox + xx;
            const ty = oy + yy;

            newCache.push({ tx, ty, th, c: colorStr });

            const a = Math.random() * 6.283;
            const R = Math.max(W, H) * (0.45 + Math.random() * 0.6);
            P.push({
              tx,
              ty,
              sx: W / 2 + Math.cos(a) * R,
              sy: H / 2 + Math.sin(a) * R,
              th,
              c: colorStr,
              ph: Math.random() * 6.28
            });
          }
        }
      }
      P.st = st;
      cachedPixelMap = newCache;
      cachedKey = currentKey;
    }

    function update(p, now, done) {
      if (!particles || !x) return;
      x.clearRect(0, 0, W, H);
      const stSize = P.st;
      const lightTheme = root.dataset.theme === "light";
      for (let i = 0; i < P.length; i++) {
        const q = P[i];
        const k = done ? 1 : eo(clamp((p - q.th) / 0.25));
        const wob = done ? 0 : (1 - k) * 14;
        const px = done ? q.tx : q.sx + (q.tx - q.sx) * k + Math.cos(now * 0.002 + q.ph) * wob;
        const py = done ? q.ty : q.sy + (q.ty - q.sy) * k + Math.sin(now * 0.0017 + q.ph) * wob;
        x.globalAlpha = done ? 1 : (lightTheme ? 0.35 + 0.65 * k : 0.15 + 0.85 * k);
        x.fillStyle = q.c;
        const z = done ? stSize - 0.5 : (k < 1 ? stSize * 0.7 : stSize - 0.5);
        x.fillRect(px, py, z, z);
      }
      x.globalAlpha = 1;

      const n = done ? letters.length : Math.round(ss(0.1, 0.95, p) * letters.length);
      for (let j = 0; j < letters.length; j++) {
        letters[j].classList.toggle("on", j < n);
      }

      if (percentEl) {
        percentEl.textContent = pc(p) + "%";
      }
    }

    let doneFlag = false;
    const currentSpeed = getSpeed();
    const duration = options.duration || Math.round(BASE_DURATION / currentSpeed);
    const startTime = performance.now();

    if (particles) update(0, startTime, false);
    requestAnimationFrame(() => {
      revealWindow();
    });

    const finishSplash = (now) => {
      if (doneFlag) return;
      doneFlag = true;
      splash.classList.add("done");
      if (particles) update(1, now, true);
      const exitDelay = Math.max(250, Math.round(520 / currentSpeed));
      setTimeout(() => {
        dismiss(splash);
      }, exitDelay);
    };

    function frame(now) {
      if (!isRunning || splash.classList.contains("hidden")) return;
      const t = (now - startTime) / duration;
      const p = prog(t);

      if (t >= 1) {
        finishSplash(now);
        return;
      }

      update(p, now, doneFlag);
      activeRaf = requestAnimationFrame(frame);
    }

    if (!particles) {
      // Холст скрыт оформлением: сцену ведёт CSS, JS только завершает заставку по таймеру
      activeFinishTimer = setTimeout(() => {
        activeFinishTimer = null;
        if (!isRunning) return;
        finishSplash(performance.now());
      }, duration);
      return;
    }

    activeRaf = requestAnimationFrame(frame);
  }

  function bindSettings() {
    const splashCheckbox = document.getElementById("splash-mode");
    if (splashCheckbox) {
      splashCheckbox.checked = isEnabled();
      splashCheckbox.addEventListener("change", (e) => {
        e.stopPropagation();
        setEnabled(e.target.checked);
      });
      splashCheckbox.addEventListener("click", (e) => {
        e.stopPropagation();
      });
    }

    const speedInput = document.getElementById("splash-speed");
    const initialSpeed = getSpeed();
    setSpeed(initialSpeed, false);
    updateSpeedRowState(isEnabled());

    if (speedInput) {
      speedInput.addEventListener("input", (e) => {
        const val = parseFloat(e.target.value);
        setSpeed(val, true);
      });
    }

    const resetSpeedBtn = document.getElementById("splash-speed-reset");
    if (resetSpeedBtn) {
      resetSpeedBtn.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        setSpeed(DEFAULT_SPEED, true);
      });
    }

    const replayBtn = document.getElementById("replay-splash-button");
    if (replayBtn) {
      replayBtn.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        const currentSpeed = getSpeed();
        const duration = Math.round(BASE_DURATION / currentSpeed);
        runSplash({ force: true, duration });
      });
    }
  }

  runSplash();

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", bindSettings);
  } else {
    bindSettings();
  }

  window.cgsSplash = { runSplash, isEnabled, setEnabled, getSpeed, setSpeed, revealWindow };
})();
