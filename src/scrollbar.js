// 整個介面的捲軸：細、圓角、平常淡淡的，滑過才變明顯；顏色跟著主題的文字色，淺色與深色主題都看得清楚。
// 同時寫標準的 scrollbar-width／scrollbar-color（新版 WebView2、Safari）與 ::-webkit-scrollbar（舊版 WebKit）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const STYLE_ID = 'pa-scrollbar';
  const THUMB_PERCENT = 26;
  const THUMB_HOVER_PERCENT = 48;
  const SIZE = '8px';

  const css = `
    * {
      scrollbar-width: thin;
      scrollbar-color: color-mix(in srgb, var(--color-text, #ffffffe6) ${THUMB_PERCENT}%, transparent) transparent;
    }
    *::-webkit-scrollbar { width: ${SIZE}; height: ${SIZE}; background: transparent; }
    *::-webkit-scrollbar-track { background: transparent; }
    *::-webkit-scrollbar-corner { background: transparent; }
    *::-webkit-scrollbar-thumb {
      border-radius: ${SIZE};
      background: color-mix(in srgb, var(--color-text, #ffffffe6) ${THUMB_PERCENT}%, transparent);
    }
    *::-webkit-scrollbar-thumb:hover {
      background: color-mix(in srgb, var(--color-text, #ffffffe6) ${THUMB_HOVER_PERCENT}%, transparent);
    }
  `;

  const start = () => {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement('style');
    style.id = STYLE_ID;
    style.textContent = css;
    document.head.append(style);
  };

  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
