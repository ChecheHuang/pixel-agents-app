// 把檔案「拉」到終端機：在檔案樹、Git 變更清單、圖譜的檔案清單的每一列按住往終端機拖，放開就把路徑貼進終端機。
// - Claude agent 貼 @相對路徑（Claude Code 的檔案引用語法），普通終端機貼相對路徑；有空白的加雙引號；
//   放開時按住 Alt 改貼絕對路徑
// - 用指標事件自己做拖曳（不是瀏覽器的 HTML5 拖放），所以不會跟 file-drop.js 處理的作業系統檔案拖放互相干擾
// - 貼上用 xterm 的 paste（會依終端機的 bracketed paste 模式包裝，跟 file-drop.js 一樣）
// 掛在 window.__paDockDrag：pathText（純計算）、create({ app, visibleXterm }) → { attach(row, getEntry) }
(() => {
  const DRAG_THRESHOLD_PX = 6;
  const GHOST_ID = 'pa-drag-ghost';
  const ZONE_ID = 'pa-drag-zone';
  const STYLE_ID = 'pa-drag-style';
  // 點擊後立刻是拖曳結束時不要再觸發那一列的 click（選取、展開）
  const CLICK_SUPPRESS_MS = 300;
  // 自己的「終端機」角色（shell-terminal.js）取名「終端機」「終端機 2」…；其他 agent 都當成 Claude
  const SHELL_NAME = /^終端機( \d+)?$/;

  // 要貼進終端機的文字：相對或絕對路徑，Claude agent 的相對路徑前面加 @，有空白就整段加引號，最後留一個空白讓使用者接著打字
  const pathText = ({ relative, absolute, isClaude, wantsAbsolute }) => {
    const target = wantsAbsolute ? absolute : relative;
    const quoted = /\s/.test(target) ? `"${target}"` : target;
    return `${isClaude && !wantsAbsolute ? '@' : ''}${quoted} `;
  };

  const css = `
    #${GHOST_ID} {
      position: fixed; z-index: 2000; pointer-events: none; padding: 4px 10px; max-width: 60vw; overflow: hidden; text-overflow: ellipsis;
      white-space: nowrap; font: 13px system-ui, sans-serif; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 1px solid var(--color-accent-bright, #8b7bff); box-shadow: 0 2px 8px #0008;
    }
    #${ZONE_ID} {
      position: fixed; z-index: 1999; pointer-events: none; box-sizing: border-box; display: none; align-items: center; justify-content: center;
      border: 3px dashed var(--color-accent-bright, #8b7bff); background: color-mix(in srgb, var(--color-accent, #5b4bd5) 16%, transparent);
      color: var(--color-text, #ffffffe6); font: 18px system-ui, sans-serif; text-shadow: 0 1px 3px #000a;
    }
  `;

  const create = ({ app, visibleXterm }) => {
    const state = { entry: null, startX: 0, startY: 0, isDragging: false, ghost: null, zone: null, suppressUntil: 0 };

    const ensureStyle = () => {
      if (document.getElementById(STYLE_ID)) return;
      const style = document.createElement('style');
      style.id = STYLE_ID;
      style.textContent = css;
      document.head.append(style);
    };

    const isClaudeAgent = (agentId) => Boolean(app().sessionOf(agentId)) || !SHELL_NAME.test(app().agentNameOf?.(agentId) ?? '');
    const terminalRect = () => (visibleXterm()?.parentElement ?? visibleXterm())?.getBoundingClientRect() ?? null;
    const isInside = ({ rect, x, y }) => rect != null && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;

    const textFor = ({ wantsAbsolute }) =>
      pathText({
        relative: state.entry.relative,
        absolute: state.entry.absolute,
        isClaude: isClaudeAgent(app().terminalState().shownAgentId),
        wantsAbsolute,
      });

    const finish = () => {
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', cancel, true);
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('blur', cancel);
      state.ghost?.remove();
      state.zone?.remove();
      document.body.style.userSelect = '';
      Object.assign(state, { entry: null, isDragging: false, ghost: null, zone: null });
    };
    const cancel = () => finish();
    const onKey = (event) => {
      if (event.key === 'Escape') cancel();
    };

    const startDragging = () => {
      ensureStyle();
      state.isDragging = true;
      document.body.style.userSelect = 'none';
      state.ghost = Object.assign(document.createElement('div'), { id: GHOST_ID });
      state.zone = Object.assign(document.createElement('div'), { id: ZONE_ID });
      document.body.append(state.zone, state.ghost);
    };

    const onMove = (event) => {
      if (!state.entry) return;
      if (!state.isDragging) {
        if (Math.hypot(event.clientX - state.startX, event.clientY - state.startY) < DRAG_THRESHOLD_PX) return;
        startDragging();
      }
      const rect = terminalRect();
      const over = isInside({ rect, x: event.clientX, y: event.clientY });
      const preview = textFor({ wantsAbsolute: event.altKey }).trim();
      Object.assign(state.ghost.style, { left: `${event.clientX + 14}px`, top: `${event.clientY + 14}px` });
      state.ghost.textContent = over ? `放開貼上：${preview}` : state.entry.relative;
      if (over) {
        Object.assign(state.zone.style, { display: 'flex', left: `${rect.left}px`, top: `${rect.top}px`, width: `${rect.width}px`, height: `${rect.height}px` });
        state.zone.textContent = event.altKey ? '放開貼上絕對路徑' : '放開貼上路徑（按住 Alt 改貼絕對路徑）';
      } else {
        state.zone.style.display = 'none';
      }
    };

    const onUp = (event) => {
      if (!state.entry) return;
      const wasDragging = state.isDragging;
      const shouldPaste = wasDragging && isInside({ rect: terminalRect(), x: event.clientX, y: event.clientY });
      const text = shouldPaste ? textFor({ wantsAbsolute: event.altKey }) : null;
      finish();
      if (!wasDragging) return;
      // 拖曳結束的那次 click 不要讓列當成「點了一下」
      state.suppressUntil = Date.now() + CLICK_SUPPRESS_MS;
      if (!text) return;
      const xtermEl = visibleXterm();
      const terminal = xtermEl && app().terminalOf?.(xtermEl);
      terminal?.paste(text);
      terminal?.focus?.();
    };

    // 捕獲階段擋掉拖曳結束後的 click
    document.addEventListener(
      'click',
      (event) => {
        if (Date.now() >= state.suppressUntil) return;
        event.stopPropagation();
        event.preventDefault();
      },
      true,
    );

    // row：要能拖的那一列；getEntry() 在按下時呼叫，回傳 { relative, absolute }（相對於 agent 工作資料夾的路徑、絕對路徑）
    const attach = (row, getEntry) => {
      row.addEventListener('pointerdown', (event) => {
        if (event.button !== 0 || (event.target instanceof Element && event.target.closest('button, input, textarea, a'))) return;
        const entry = getEntry();
        if (!entry) return;
        Object.assign(state, { entry, startX: event.clientX, startY: event.clientY, isDragging: false });
        window.addEventListener('pointermove', onMove, true);
        window.addEventListener('pointerup', onUp, true);
        window.addEventListener('pointercancel', cancel, true);
        window.addEventListener('keydown', onKey, true);
        window.addEventListener('blur', cancel);
      });
    };

    return { attach };
  };

  window.__paDockDrag = { pathText, create };
})();
