// 整頁縮放：Ctrl/⌘＋滾輪、Ctrl/⌘ ＋ = − 0。比例記在 localStorage，下次開啟沿用。
// 滑鼠在辦公室畫布上時 Ctrl＋滾輪留給 pixel-agents 縮放辦公室，不搶。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const STORAGE_KEY = 'pixel-agents-app:page-zoom';
  const STEPS = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
  const DEFAULT_ZOOM = 1;
  // 滾輪累積到這個量才跳一級，觸控板捏合才不會一下跳到底
  const WHEEL_STEP_DELTA = 50;

  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const readZoom = () => {
    const stored = Number(localStorage.getItem(STORAGE_KEY));
    return STEPS.includes(stored) ? stored : DEFAULT_ZOOM;
  };

  let zoom = readZoom();
  let wheelAccumulated = 0;

  const apply = (next) => {
    zoom = next;
    localStorage.setItem(STORAGE_KEY, String(next));
    invoke('set_page_zoom', { factor: next });
  };

  const step = (direction) => {
    const index = STEPS.indexOf(zoom);
    const next = STEPS[Math.min(STEPS.length - 1, Math.max(0, index + direction))];
    if (next !== zoom) apply(next);
  };

  const isOfficeCanvas = (target) =>
    target instanceof HTMLCanvasElement && target.dataset.testid === 'office-canvas';

  window.addEventListener(
    'wheel',
    (e) => {
      if (!(e.ctrlKey || e.metaKey) || isOfficeCanvas(e.target)) return;
      // capture 階段先攔，終端機才不會把它當成捲動
      e.preventDefault();
      e.stopPropagation();
      wheelAccumulated += e.deltaY;
      if (Math.abs(wheelAccumulated) < WHEEL_STEP_DELTA) return;
      step(wheelAccumulated < 0 ? 1 : -1);
      wheelAccumulated = 0;
    },
    { capture: true, passive: false },
  );

  const KEY_ACTIONS = {
    '=': () => step(1),
    '+': () => step(1),
    '-': () => step(-1),
    _: () => step(-1),
    0: () => apply(DEFAULT_ZOOM),
  };

  window.addEventListener(
    'keydown',
    (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const action = KEY_ACTIONS[e.key];
      if (!action) return;
      e.preventDefault();
      e.stopPropagation();
      action();
    },
    true,
  );

  if (zoom !== DEFAULT_ZOOM) invoke('set_page_zoom', { factor: zoom });
})();
