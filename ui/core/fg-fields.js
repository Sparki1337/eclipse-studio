// Общие допустимые значения параметров [FrameGen] для модуля OptiScaler и умного меню Проводника.
window.cgsFgFields = (unity = false) => [
  ["fgInput", "FG Input", "opti-fg-input", {
    upscaler: "Upscaler",
    ...(!unity && { dlssg: "DLSS-G", nvngxfg: "NvngxFG" }),
  }],
  ["fgOutput", "FG Output", "opti-fg-output", {
    dlssg: "DLSS-G",
    ...(!unity && { flipmeter: "Flip Meter" }),
  }],
  ["fgNvgx", "FG Nvngx", "opti-fg-nvgx", { MFGUnlocker: "MFGUnlocker" }],
];

// Сравнение semver-тегов Scene Feed (поддерживает префикс «Scene Feed »).
window.cgsSceneUpdate = (installed, latest) => {
  const parse = (tag) => /^(?:Scene Feed )?v(\d+)\.(\d+)\.(\d+)$/.exec(tag || "")?.slice(1).map(Number);
  const a = parse(installed);
  const b = parse(latest);
  if (!a || !b) return false;
  const i = a.findIndex((part, idx) => part !== b[idx]);
  return i >= 0 && b[i] > a[i];
};
