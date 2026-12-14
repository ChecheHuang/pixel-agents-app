// 最先載入的小工具，給其他腳本共用：
// - window.__paEvery(task, ms)：像 setInterval，但視窗看不到（最小化、被切到背景分頁）時不跑，省下閒置時的 CPU。
//   視窗不在也必須跑的事（等待通知、把名字同步給 MCP）不要用它，照舊用 setInterval。
// - window.__paPowerSave：省電模式（關掉天氣動畫與辦公室小怪獸的動畫迴圈），記在 localStorage；isOn()、set(isOn)、onChange(listener)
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
})();
