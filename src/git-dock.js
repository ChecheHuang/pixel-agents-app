// 「檔案」與「Git」的停靠區（像 VS Code）：左邊一整排側欄（從頂端到終端機底部），右上是檢視，右下是終端機。
// 做法：把這個 agent 的終端機容器（pixel-agents 的 .absolute.inset-4）加上 margin-top 與 margin-left 讓它縮小；
// pixel-agents 看到容器大小變了，會自己重新計算欄列並通知 PTY，面板就放在騰出來的位置。
// 面板本身蓋滿整個區域但不吃滑鼠（pointer-events: none），只有側欄、檢視、標題列接滑鼠，終端機所在的空洞點得到。
// 檢視與終端機之間一條可以上下拖曳的線調高度，高度記在 localStorage；側欄寬度由呼叫端決定（sideWidth）。
// 掛在 window.__paGitDock.create({ element, onResize }) → { layout, release }。
(() => {
  const TERMINAL_CONTAINER = '.absolute.inset-4';
  const SPLITTER_ID = 'pa-dock-splitter';
  const SPLITTER_SIZE = 4;
  const MIN_VIEW_HEIGHT = 160;
  const MIN_TERMINAL_HEIGHT = 140;
  // 第一次開時，標題列＋檢視佔終端機容器高度的幾成
  const DEFAULT_RATIO = 0.5;
  const HEIGHT_KEY = 'pixel-agents-app:dock-height';

  const clamp = ({ value, min, max }) => Math.max(min, Math.min(max, value));

  const readHeight = () => {
    try {
      const stored = Number(localStorage.getItem(HEIGHT_KEY));
      return Number.isFinite(stored) && stored > 0 ? stored : null;
    } catch {
      return null;
    }
  };
  const saveHeight = (height) => {
    try {
      localStorage.setItem(HEIGHT_KEY, String(Math.round(height)));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };

  // xterm → 要縮小的終端機容器
  const containerOf = (xterm) => xterm.closest(TERMINAL_CONTAINER) ?? xterm.parentElement?.parentElement ?? null;

  const create = ({ element, onResize }) => {
    // height：標題列＋檢視的總高度
    const state = { height: readHeight(), baseTop: 0, maxHeight: 0 };

    // 分隔線第一次用到才建（腳本載入時 document.body 還不存在）
    const splitterOf = () => document.getElementById(SPLITTER_ID) ?? buildSplitter();
    const buildSplitter = () => {
      const splitter = element({ tag: 'div', attributes: { id: SPLITTER_ID, role: 'separator', title: '拖曳調整檢視高度（雙擊還原）' } });
      splitter.style.display = 'none';
      document.body.append(splitter);
      splitter.addEventListener('pointerdown', (event) => {
        event.preventDefault();
        splitter.setPointerCapture(event.pointerId);
        splitter.dataset.dragging = 'true';
        document.body.style.userSelect = 'none';
      });
      splitter.addEventListener('pointermove', (event) => {
        if (splitter.dataset.dragging !== 'true') return;
        state.height = clamp({ value: event.clientY - state.baseTop, min: MIN_VIEW_HEIGHT, max: state.maxHeight });
        onResize();
      });
      const stop = () => {
        if (splitter.dataset.dragging !== 'true') return;
        delete splitter.dataset.dragging;
        document.body.style.userSelect = '';
        if (state.height) saveHeight(state.height);
      };
      splitter.addEventListener('pointerup', stop);
      splitter.addEventListener('pointercancel', stop);
      splitter.addEventListener('dblclick', () => {
        state.height = null;
        saveHeight(0);
        onResize();
      });
      return splitter;
    };

    // 把面板放好並讓終端機縮到右下；只有數值變了才寫 margin（寫了就會觸發 pixel-agents 重新計算欄列）
    // isTerminalHidden：檢視拉滿整個高度蓋住終端機（終端機大小不變、PTY 不受影響，再顯示出來就是原樣）
    // isViewCollapsed：檢視收起來，只剩標題列，終端機往上拉到標題列正下方（跟 isTerminalHidden 是相反的；呼叫端不會同時給兩個）
    // stripHeight：終端機上方再留一條給終端機面板的分頁列（shell-panel.js）；回傳的 strip 是那一條的位置
    const layout = ({ xterm, panel, sideWidth, isTerminalHidden, isViewCollapsed = false, stripHeight = 0 }) => {
      const container = containerOf(xterm);
      if (!container) return null;
      const style = getComputedStyle(container);
      const marginTop = parseFloat(style.marginTop) || 0;
      const marginLeft = parseFloat(style.marginLeft) || 0;
      const rect = (xterm.parentElement ?? xterm).getBoundingClientRect();
      // 終端機容器原本（沒縮小）的位置與大小
      const fullHeight = rect.height + marginTop;
      const fullWidth = rect.width + marginLeft;
      const baseLeft = rect.left - marginLeft;
      state.baseTop = rect.top - marginTop;
      state.maxHeight = Math.max(MIN_VIEW_HEIGHT, fullHeight - MIN_TERMINAL_HEIGHT - SPLITTER_SIZE - stripHeight);
      const headerHeight = panel.querySelector('.pa-git-header')?.offsetHeight ?? 0;
      // 收合時高度就是標題列（檢視 0）；不動 state.height，展開後回到原本拖的高度
      const height = isViewCollapsed ? headerHeight : clamp({ value: state.height ?? fullHeight * DEFAULT_RATIO, min: MIN_VIEW_HEIGHT, max: state.maxHeight });
      const wantedTop = `${Math.round(height + SPLITTER_SIZE + stripHeight)}px`;
      const wantedLeft = `${Math.round(sideWidth + SPLITTER_SIZE)}px`;
      if (container.style.marginTop !== wantedTop) container.style.marginTop = wantedTop;
      if (container.style.marginLeft !== wantedLeft) container.style.marginLeft = wantedLeft;
      // 終端機收起來（檢視拉滿蓋住它）時連它本身一起藏起來：面板是半透明的，不藏會從檢視後面透出來
      const wantedVisibility = isTerminalHidden ? 'hidden' : '';
      if (container.style.visibility !== wantedVisibility) container.style.visibility = wantedVisibility;
      panel.style.setProperty('--pa-view-h', `${Math.round((isTerminalHidden ? fullHeight : height) - headerHeight)}px`);
      Object.assign(panel.style, { display: 'flex', left: `${baseLeft}px`, top: `${state.baseTop}px`, width: `${fullWidth}px`, height: `${fullHeight}px` });
      Object.assign(splitterOf().style, {
        display: isTerminalHidden || isViewCollapsed ? 'none' : 'block',
        left: `${baseLeft + sideWidth + SPLITTER_SIZE}px`,
        top: `${state.baseTop + height}px`,
        width: `${Math.max(0, fullWidth - sideWidth - SPLITTER_SIZE)}px`,
        height: `${SPLITTER_SIZE}px`,
      });
      // 分頁列貼在終端機正上方、跟終端機一樣寬（終端機右邊開了工作區時會比較窄）
      return { height, strip: { left: rect.left, top: state.baseTop + height + SPLITTER_SIZE, width: rect.width } };
    };

    // 純 Claude 模式但這個 session 開了 shell：終端機滿版，只在上方留一條給終端機面板的分頁列。回傳分頁列的位置
    const layoutPure = ({ xterm, stripHeight }) => {
      const container = containerOf(xterm);
      if (!container) return null;
      const wantedTop = `${Math.round(stripHeight)}px`;
      if (container.style.marginTop !== wantedTop) container.style.marginTop = wantedTop;
      if (container.style.marginLeft) container.style.marginLeft = '';
      if (container.style.visibility) container.style.visibility = '';
      const splitter = document.getElementById(SPLITTER_ID);
      if (splitter) splitter.style.display = 'none';
      const marginTop = parseFloat(getComputedStyle(container).marginTop) || 0;
      const rect = (xterm.parentElement ?? xterm).getBoundingClientRect();
      return { left: rect.left, top: rect.top - marginTop, width: rect.width };
    };

    // 收起停靠區：終端機恢復原本大小
    const release = (xterm) => {
      const container = xterm && containerOf(xterm);
      if (container?.style.marginTop) container.style.marginTop = '';
      if (container?.style.marginLeft) container.style.marginLeft = '';
      if (container?.style.visibility) container.style.visibility = '';
      const splitter = document.getElementById(SPLITTER_ID);
      if (splitter) splitter.style.display = 'none';
    };

    return { layout, layoutPure, release };
  };

  window.__paGitDock = { create };
})();
