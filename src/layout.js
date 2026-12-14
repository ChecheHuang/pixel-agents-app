// 終端機打開時改成全寬：pixel-agents 桌面版的終端機只是右側 520px 的面板、不好讀。
// 版面由左到右是「對話側欄｜辦公室｜agent 頭像列｜終端機面板」。終端機開著時收起側欄與辦公室，
// 只留頭像列（切換 agent、隱藏終端機的按鈕都在那）；關掉終端機就恢復，格局編輯與音樂維持桌面版。
// 找不到面板（官方改版）時什麼都不做，只會回到原本的右側面板。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const FULL_CLASS = 'pa-terminal-full';
  // 拖曳把手的 title 會被 zh-tw.js 翻成中文，兩種都要認
  const RESIZE_HANDLE = '[title="Drag to resize"], [title="拖曳調整大小"]';

  const css = `
    .${FULL_CLASS} > :nth-child(1),
    .${FULL_CLASS} > :nth-child(2) {
      flex: 0 0 0 !important;
      width: 0 !important;
      min-width: 0 !important;
      overflow: hidden !important;
      border: 0 !important;
    }
    /* 頭像列平常用負 margin 疊在辦公室右緣，辦公室收起後要歸零，否則會被推出畫面 */
    .${FULL_CLASS} > :nth-child(3) { margin-left: 0 !important; }
    /* 終端機面板是第 4 欄。不用 :last-child：設定等跳出視窗（position: fixed 的 div）會接在它後面，
       變成最後一個，結果設定被撐成滿版、背後的終端機縮回 320px */
    .${FULL_CLASS} > :nth-child(4) { flex: 1 1 auto !important; }
    .${FULL_CLASS} > :nth-child(4) > div,
    .${FULL_CLASS} > :nth-child(4) > div > div { width: 100% !important; }
    /* 用量條長在辦公室裡，辦公室收起就跟著不見；改成固定在終端機上方工具列的中間（左邊是名字、右邊是背景選單）。
       fixed 不受收起的辦公室 overflow: hidden 裁切 */
    .${FULL_CLASS} > :nth-child(2) .absolute.z-10.cursor-default.top-8 {
      position: fixed !important;
      top: 4px !important;
      left: 50% !important;
      transform: translateX(-50%);
      z-index: 40 !important;
    }
  `;

  // 回傳整列版面的根節點：把手 → 面板內層 → 面板 → 面板外框 → 根
  const findLayoutRoot = () => {
    const handle = document.querySelector(RESIZE_HANDLE);
    const panelOuter = handle?.parentElement?.parentElement?.parentElement;
    return panelOuter?.parentElement ?? null;
  };

  const isTerminalOpen = () => {
    const handle = document.querySelector(RESIZE_HANDLE);
    if (!handle) return false;
    const panel = handle.parentElement;
    return getComputedStyle(panel).opacity !== '0' && panel.getBoundingClientRect().width > 0;
  };

  const sync = () => {
    const root = findLayoutRoot();
    document.querySelectorAll(`.${FULL_CLASS}`).forEach((el) => {
      if (el !== root) el.classList.remove(FULL_CLASS);
    });
    if (!root) return;
    root.classList.toggle(FULL_CLASS, isTerminalOpen());
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.appendChild(style);

    let scheduled = false;
    const scheduleSync = () => {
      if (scheduled) return;
      scheduled = true;
      requestAnimationFrame(() => {
        scheduled = false;
        sync();
        // 面板開關有動畫，結束後再對一次
        setTimeout(sync, 400);
      });
    };
    new MutationObserver(scheduleSync).observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['style', 'class'],
    });
    window.addEventListener('resize', scheduleSync);
    scheduleSync();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
