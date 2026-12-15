// 最先載入的小工具，給其他腳本共用：
// - window.__paEvery(task, ms)：像 setInterval，但視窗看不到（最小化、被切到背景分頁）時不跑，省下閒置時的 CPU。
//   視窗不在也必須跑的事（等待通知、把名字同步給 MCP）不要用它，照舊用 setInterval。
// - window.__paPowerSave：省電模式（關掉天氣動畫與辦公室小怪獸的動畫迴圈），記在 localStorage；isOn()、set(isOn)、onChange(listener)
// - window.__paSmooth：流暢動畫（60 fps）開關，預設關；沒開時整頁的 requestAnimationFrame 限制在 30 fps，視窗沒焦點或省電模式再降到 15 fps
(() => {
  if (window.__paEvery) return;
  window.__paEvery = (task, ms) =>
    setInterval(() => {
      if (!document.hidden) task();
    }, ms);

  // 檔案／Git 面板（含下面的終端機面板）要不要透出這個 session 的背景圖與天氣：預設開，設定面板可以關；記在 localStorage，
  // 用 <html data-pa-dock-bg> 讓樣式（git-style.js、shell-panel.js）跟著切換
  const DOCK_BG_KEY = 'pixel-agents-app:dock-background';
  const readDockBackground = () => {
    try {
      return localStorage.getItem(DOCK_BG_KEY) !== '0';
    } catch {
      return true;
    }
  };
  const dockBackground = { isOn: readDockBackground() };
  // 這支腳本在頁面一開始就跑，那時候 <html> 可能還不存在：等它出現再標上去
  const applyDockBackground = () => {
    if (document.documentElement) document.documentElement.dataset.paDockBg = dockBackground.isOn ? 'on' : 'off';
    else document.addEventListener('DOMContentLoaded', applyDockBackground, { once: true });
  };
  applyDockBackground();
  window.__paDockBackground = {
    isOn: () => dockBackground.isOn,
    set: (isOn) => {
      dockBackground.isOn = Boolean(isOn);
      applyDockBackground();
      try {
        localStorage.setItem(DOCK_BG_KEY, isOn ? '1' : '0');
      } catch {
        // 存不進去就只在這次開著的時候有效
      }
    },
  };

  const KEY = 'pixel-agents-app:power-save';
  const read = () => {
    try {
      return localStorage.getItem(KEY) === '1';
    } catch {
      return false;
    }
  };
  const state = { isOn: read() };
  const listeners = [];
  window.__paPowerSave = {
    isOn: () => state.isOn,
    set: (isOn) => {
      state.isOn = Boolean(isOn);
      try {
        localStorage.setItem(KEY, state.isOn ? '1' : '0');
      } catch {
        // 存不進去就只在這次開著的時候有效
      }
      listeners.forEach((listener) => listener(state.isOn));
    },
    onChange: (listener) => listeners.push(listener),
  };

  // ---- 幀率上限 ----
  // 量測（2026-12-15，主視窗閒置）：頁面 60 fps 重繪辦公室畫布，GPU＋渲染程序約 0.35 核；限 30 fps 約 0.22、15 fps 約 0.14。
  // 辦公室的遊戲迴圈用時間差算移動，且單格時間差上限 0.1 秒，所以 10 fps 以上動畫速度不變；下限不可低於 15。
  const SMOOTH_KEY = 'pixel-agents-app:smooth-60fps';
  const FPS_SMOOTH = 60;
  const FPS_DEFAULT = 30;
  const FPS_IDLE = 15;
  // 螢幕 60Hz 時每格約 16.7ms，抖動時差 1～2ms 不能讓 30 fps 變成 20 fps，所以留一點容錯
  const FRAME_JITTER_MS = 5;
  const readSmooth = () => {
    try {
      return localStorage.getItem(SMOOTH_KEY) === '1';
    } catch {
      return false;
    }
  };
  const smooth = { isOn: readSmooth() };
  const targetFps = () => {
    const base = smooth.isOn ? FPS_SMOOTH : FPS_DEFAULT;
    return state.isOn || !document.hasFocus() ? Math.min(base, FPS_IDLE) : base;
  };
  window.__paSmooth = {
    isOn: () => smooth.isOn,
    set: (isOn) => {
      smooth.isOn = Boolean(isOn);
      try {
        localStorage.setItem(SMOOTH_KEY, smooth.isOn ? '1' : '0');
      } catch {
        // 存不進去就只在這次開著的時候有效
      }
    },
  };

  // 自己排一份佇列、只用一條原生 requestAnimationFrame 驅動：還沒到下一格的時間就再等一格，不呼叫任何回呼。
  // 取消用自己發的編號，行為跟原生一樣（回呼裡再登記的，下一格才跑）
  const nativeRaf = window.requestAnimationFrame.bind(window);
  const queue = new Map();
  let nextHandle = 0;
  let lastRunAt = -Infinity;
  let isPumping = false;
  const pump = (now) => {
    if (now - lastRunAt < 1000 / targetFps() - FRAME_JITTER_MS) {
      nativeRaf(pump);
      return;
    }
    lastRunAt = now;
    const due = [...queue];
    queue.clear();
    // 回呼裡再登記的不能自己排原生 rAF（這一格跑完由下面統一排），isPumping 維持 true
    due.forEach(([, callback]) => {
      try {
        callback(now);
      } catch (error) {
        // 跟原生一樣：一個回呼丟錯不能擋住同一格的其他回呼
        setTimeout(() => {
          throw error;
        });
      }
    });
    isPumping = queue.size > 0;
    if (isPumping) nativeRaf(pump);
  };
  window.requestAnimationFrame = (callback) => {
    nextHandle += 1;
    queue.set(nextHandle, callback);
    if (!isPumping) {
      isPumping = true;
      nativeRaf(pump);
    }
    return nextHandle;
  };
  window.cancelAnimationFrame = (handle) => {
    queue.delete(handle);
  };
})();
