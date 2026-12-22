// 終端機右下角的「捲到最下面」按鈕：往上捲看舊內容時才出現，點了直接回到最底。
// 是否在最底用 xterm 的 buffer 判斷：viewportY（畫面第一行）＝ baseY（最底時的第一行）就是在最底。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const BUTTON_CLASS = 'pa-scroll-bottom';
  // 終端機內容會一直長，用定時同步就好；捲動當下另外由 onScroll 立即更新
  const SYNC_MS = 200;
  const IDLE_MS = 1500;

  const style = `
    .${BUTTON_CLASS} {
      position: absolute; right: 18px; bottom: 6px; z-index: 16; width: 32px; height: 32px; padding: 0;
      display: flex; align-items: center; justify-content: center; cursor: pointer; font-size: 18px; line-height: 1;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 2px 2px 0 var(--color-shadow, #0008);
    }
    .${BUTTON_CLASS}:hover { color: var(--color-accent-bright, #746fff); border-color: var(--color-accent-bright, #746fff); }
    .${BUTTON_CLASS}[hidden] { display: none; }
  `;

  const isAtBottom = (terminal) => {
    const buffer = terminal.buffer.active;
    return buffer.viewportY >= buffer.baseY;
  };

  const decorate = ({ xtermEl, terminal }) => {
    // .xterm → 裁切容器 → absolute inset-4（終端機實際的框）
    const host = xtermEl.parentElement?.parentElement;
    if (!host || host.querySelector(`:scope > .${BUTTON_CLASS}`)) return null;
    const button = document.createElement('button');
    button.type = 'button';
    button.className = BUTTON_CLASS;
    button.title = '捲到最下面';
    button.setAttribute('aria-label', '捲到最下面');
    button.textContent = '↓';
    button.addEventListener('click', (event) => {
      event.stopPropagation();
      terminal.scrollToBottom();
      terminal.focus();
    });
    host.append(button);
    const repaint = () => {
      button.hidden = isAtBottom(terminal);
    };
    terminal.onScroll(repaint);
    return repaint;
  };

  const repaints = new WeakMap();

  const sync = () => {
    const terminalOf = window.__pixelAgentsApp.terminalOf;
    if (!terminalOf) return;
    document.querySelectorAll('.xterm').forEach((xtermEl) => {
      if (xtermEl.getBoundingClientRect().width === 0) return;
      const existing = repaints.get(xtermEl);
      if (existing) return existing();
      const terminal = terminalOf(xtermEl);
      if (!terminal) return;
      const repaint = decorate({ xtermEl, terminal });
      if (!repaint) return;
      repaints.set(xtermEl, repaint);
      repaint();
    });
  };

  const start = () => {
    const el = document.createElement('style');
    el.textContent = style;
    document.head.append(el);
    // 按鈕的顯示由 terminal.onScroll 自己更新；這裡只是找新出現的終端機掛上去
    window.__paOnUiChange({ task: sync, pollMs: SYNC_MS, idleMs: IDLE_MS });
  };

  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
