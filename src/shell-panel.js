// 終端機面板：檔案／Git 模式下，終端機區上方多一排分頁，第一個是這個 session 的 Claude，其他是自己開的普通 shell（像 VS Code 下面的終端機）。
// - shell 不是辦公室角色、不經過 pixel-agents：Rust（shells.rs）直接開 PTY，輸出用事件送過來，這裡用 xterm 畫出來。
// - xterm 不另外內建：從 Claude 那個終端機的實例拿到 Terminal 與 FitAddon 的類別再 new 一個，外觀（字型、配色）就跟 Claude 的一樣。
// - 每個 session 各有自己的一組 shell，開在它的專案資料夾；切到別的 session 就看到那個 session 的；session 關掉時一起收掉。
// - 一個分頁是一「組」：按「分割」會在目前這一組的右邊再開一個 shell，左右並排，中間的線可以拖曳調整比例。
//   Claude 那個分頁不能分割（它的終端機是 pixel-agents 的，大小由 pixel-agents 管）。
// - 排版由 git.js 的停靠區每次同步時呼叫 place()：給分頁列的位置與目前顯示的 Claude 終端機；不在檔案／Git 模式就 place(null)。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const STRIP_ID = 'pa-shell-strip';
  const HOST_CLASS = 'pa-shell-host';
  const DIVIDER_CLASS = 'pa-shell-divider';
  // 分頁列的高度：git-dock.js 會在終端機上方留出這麼高
  const STRIP_HEIGHT = 32;
  const DIVIDER_SIZE = 4;
  // 並排時每一個至少佔這一組寬度的幾成
  const MIN_RATIO = 0.12;
  // 一組最多並排幾個
  const MAX_PANES = 4;
  const CLAUDE = 'claude';
  const CLAUDE_TAB = { command: 'claude', title: '✦ Claude' };
  const DATA_EVENT = 'shell-data';
  const EXIT_EVENT = 'shell-exit';
  const DEFAULT_COLS = 80;
  const DEFAULT_ROWS = 24;
  const KEY_C = 'c';
  const KEY_V = 'v';

  const app = () => window.__pixelAgentsApp;

  const css = `
    #${STRIP_ID} {
      position: fixed; z-index: 40; display: none; align-items: stretch; gap: 2px; box-sizing: border-box; height: ${STRIP_HEIGHT}px; padding: 3px 6px 0;
      background: var(--color-bg-dark, #181828); border-bottom: 1px solid var(--color-border, #4a4a6a); overflow: hidden;
      font-size: 14px; color: var(--color-text, #ffffffe6); user-select: none;
    }
    /* 頁面對所有元素都設了像素字型，分頁列要連子元素一起改回一般字型，分頁名稱才看得清楚 */
    #${STRIP_ID}, #${STRIP_ID} * { font-family: "Segoe UI Variable Text", "Segoe UI", "SF Pro Text", -apple-system, "PingFang TC", "Microsoft JhengHei UI", "Noto Sans TC", system-ui, sans-serif !important; }
    #${STRIP_ID} .pa-sh-tab {
      flex: 0 1 190px; min-width: 56px; display: flex; align-items: center; gap: 4px; padding: 0 4px 0 10px; cursor: pointer; opacity: .7;
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); border-bottom: 0;
    }
    #${STRIP_ID} .pa-sh-tab[aria-selected="true"] { opacity: 1; background: var(--color-bg, #1e1e2e); border-color: var(--color-accent-bright, #8b7bff); }
    #${STRIP_ID} .pa-sh-tab[data-exited="true"] span { text-decoration: line-through; opacity: .6; }
    #${STRIP_ID} .pa-sh-tab span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${STRIP_ID} button { flex: none; width: 22px; height: 20px; padding: 0; border: 0; cursor: pointer; background: transparent; color: inherit; font-size: 13px; align-self: center; }
    #${STRIP_ID} button:hover:not(:disabled) { background: var(--color-panel-hover, #ffffff14); }
    #${STRIP_ID} button:disabled { opacity: .3; cursor: default; }
    #${STRIP_ID} .pa-sh-error { align-self: center; padding: 0 8px; font-size: 12px; color: var(--color-status-error, #ff6b6b); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
    .${HOST_CLASS} {
      position: fixed; z-index: 39; display: none; box-sizing: border-box; padding: 4px 0 0 6px; overflow: hidden;
      background: var(--color-bg, #1e1e2e); border-top: 2px solid transparent;
    }
    /* 透出背景（ticker.js 的 __paDockBackground）：分頁列與 shell 的底色改半透明，xterm 自己的底也要透明 */
    :root[data-pa-dock-bg="on"] #${STRIP_ID} { background: color-mix(in srgb, var(--color-bg-dark, #181828) 72%, transparent); }
    :root[data-pa-dock-bg="on"] .${HOST_CLASS} { background: color-mix(in srgb, var(--color-bg, #1e1e2e) 66%, transparent); }
    :root[data-pa-dock-bg="on"] .${HOST_CLASS} .xterm, :root[data-pa-dock-bg="on"] .${HOST_CLASS} .xterm .xterm-viewport,
    :root[data-pa-dock-bg="on"] .${HOST_CLASS} .xterm .xterm-screen { background-color: transparent !important; }
    /* 並排時標出目前在打字的是哪一個 */
    .${HOST_CLASS}[data-split="true"][data-focused="true"] { border-top-color: var(--color-accent-bright, #8b7bff); }
    .${HOST_CLASS} .pa-sh-pane-close {
      position: absolute; z-index: 5; top: 2px; right: 14px; display: none; width: 20px; height: 20px; padding: 0; border: 0; cursor: pointer;
      background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6); font-size: 12px; opacity: .55;
    }
    .${HOST_CLASS}[data-split="true"] .pa-sh-pane-close { display: block; }
    .${HOST_CLASS} .pa-sh-pane-close:hover { opacity: 1; }
    .${DIVIDER_CLASS} { position: fixed; z-index: 41; display: none; width: ${DIVIDER_SIZE}px; cursor: col-resize; background: color-mix(in srgb, var(--color-text, #e0e0f0) 30%, transparent); }
    .${DIVIDER_CLASS}:hover, .${DIVIDER_CLASS}[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); box-shadow: 0 0 0 1px var(--color-accent-bright, #8b7bff); }
    /* 看的是 shell 時，終端機右下角那排按鈕（語音、送出、HTML、BMAD、ask-me）是給 Claude 用的，先藏起來 */
    body[data-pa-shell-active="true"] #pa-voice-fab, body[data-pa-shell-active="true"] #pa-voice-send,
    body[data-pa-shell-active="true"] #pa-html-ask,
    body[data-pa-shell-active="true"] #pa-ask-me, body[data-pa-shell-active="true"] #pa-bmad-ask, body[data-pa-shell-active="true"] #pa-browser-ask { display: none !important; }
  `;

  // agentId → { groups: [{ id, panes: [{ id, title, term, fit, host, isExited, size }], ratios, focus }], active: 'claude' | 組 id, error }
  const sessions = new Map();
  const counter = { group: 0 };
  const sessionOf = (agentId) => {
    if (!sessions.has(agentId)) sessions.set(agentId, { groups: [], active: CLAUDE, error: '' });
    return sessions.get(agentId);
  };
  const panesOf = (session) => session.groups.flatMap((group) => group.panes);
  const findPane = (id) => [...sessions.values()].flatMap(panesOf).find((pane) => pane.id === id) ?? null;
  const activeGroupOf = (session) => session.groups.find((group) => group.id === session.active) ?? null;
  const equalRatios = (count) => Array.from({ length: count }, () => 1 / count);
  // 目前排版的對象（place 給的）；stripKey 用來判斷分頁列要不要重畫
  const shown = { agentId: null, xterm: null, dir: null, strip: null, stripKey: '', hidden: null };
  const dividers = [];

  // ---- Rust 來的資料 ----

  const bytesOf = (base64) => Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
  const listen = (event, handler) => invoke('plugin:event|listen', { event, target: { kind: 'Any' }, handler: window.__TAURI_INTERNALS__.transformCallback((message) => handler(message.payload)) });
  const startListening = () => {
    listen(DATA_EVENT, ({ id, data }) => findPane(id)?.term.write(bytesOf(data)));
    listen(EXIT_EVENT, ({ id }) => {
      const pane = findPane(id);
      if (!pane) return;
      pane.isExited = true;
      pane.term.write('\r\n\x1b[2m[已結束]\x1b[0m\r\n');
      shown.stripKey = '';
    });
  };

  // ---- 建立、關閉 ----

  // 從 Claude 的終端機實例拿類別與外觀設定
  const blueprintOf = (xterm) => {
    const claude = app().terminalOf?.(xterm);
    const fitAddon = claude?._addonManager?._addons?.map((entry) => entry.instance).find((instance) => typeof instance?.fit === 'function');
    if (!claude || !fitAddon) return null;
    const { fontFamily, fontSize, lineHeight, letterSpacing, theme, cursorBlink, cursorStyle, scrollback } = claude.options;
    // allowTransparency：透出背景時 xterm 的底要能透明（跟 Claude 的終端機一樣）
    const options = { fontFamily, fontSize, lineHeight, letterSpacing, theme: { ...theme, background: '#00000000' }, allowTransparency: true, cursorBlink, cursorStyle, scrollback };
    return { Terminal: claude.constructor, FitAddon: fitAddon.constructor, options };
  };

  // Ctrl+C：有選取就複製（沒有選取照常送中斷給 shell）；Ctrl+V：貼上剪貼簿文字。都走原生剪貼簿，不必跟網頁要權限
  const handleKey = ({ event, term }) => {
    const isPlainCtrl = event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    if (event.type !== 'keydown' || !isPlainCtrl) return true;
    const key = event.key.toLowerCase();
    if (key === KEY_C && term.hasSelection()) {
      invoke('clipboard_set_text', { text: term.getSelection() }).catch(() => {});
      term.clearSelection();
      return false;
    }
    if (key === KEY_V) {
      invoke('clipboard_text').then((text) => text && term.paste(text), () => {});
      return false;
    }
    return true;
  };

  const numberedTitle = ({ session, name }) => {
    const taken = new Set(panesOf(session).map((pane) => pane.title));
    const candidates = Array.from({ length: taken.size + 1 }, (_, index) => `${name} ${index + 1}`);
    return candidates.find((title) => !taken.has(title));
  };

  // 開一個 shell。group 給了就並排加進那一組（分割），沒給就開成新的分頁。
  // startWith：開好後先替使用者打的指令（例如 claude）；指令結束後還是留在同一個 shell
  const openShell = async ({ group = null, startWith = null } = {}) => {
    const { agentId, xterm, dir } = shown;
    if (agentId == null || !xterm) return;
    const session = sessionOf(agentId);
    const blueprint = blueprintOf(xterm);
    if (!blueprint || !dir) {
      session.error = !dir ? '不知道這個 session 的資料夾，開不了終端機' : '拿不到終端機元件，開不了終端機';
      shown.stripKey = '';
      return;
    }
    // 開成功之後畫面這一段才出錯的話，要把已經開好的 shell 與 DOM 收掉，不然 Rust 端留著沒人用的 shell
    const opened = { id: null, host: null };
    try {
      const { id, name } = await invoke('shell_open', { dir, cols: DEFAULT_COLS, rows: DEFAULT_ROWS });
      opened.id = id;
      const host = Object.assign(document.createElement('div'), { className: HOST_CLASS });
      opened.host = host;
      const close = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-sh-pane-close', textContent: '✕', title: '關閉這一個（並排的其他終端機留著）' });
      host.append(close);
      document.body.append(host);
      const term = new blueprint.Terminal(blueprint.options);
      const fit = new blueprint.FitAddon();
      term.loadAddon(fit);
      term.open(host);
      // 輸入法選好的字送出後清掉 xterm 的輸入框，不然輸入法回頭改字時整段會重送（前端的 imeInput.ts）
      window.__pixelAgents?.fixImeInput?.(term);
      // page-links.js 從 .xterm 找終端機實例：shell 不是 React 元件，terminalOf 找不到，掛在容器上讓它拿
      host.__paTerminal = term;
      term.attachCustomKeyEventHandler((event) => handleKey({ event, term }));
      term.onData((data) => invoke('shell_write', { id, data }).catch(() => {}));
      term.onResize(({ cols, rows }) => invoke('shell_resize', { id, cols, rows }).catch(() => {}));
      // GPU 繪製（跟 Claude 的終端機一樣，前端的 gpuRenderer）：只有顯示中的才掛，見 syncGpu
      const gpu = window.__pixelAgents?.createGpuRenderer?.(term) ?? null;
      const pane = { id, title: numberedTitle({ session, name: startWith?.title ?? name }), term, fit, gpu, host, isExited: false, size: '' };
      if (startWith) invoke('shell_write', { id, data: `${startWith.command}\r` }).catch((error) => term.write(`\r\n${error}\r\n`));
      const target = group ?? { id: `group-${++counter.group}`, panes: [], ratios: [], focus: 0 };
      if (!group) session.groups.push(target);
      target.panes.push(pane);
      target.ratios = equalRatios(target.panes.length);
      target.focus = target.panes.length - 1;
      // 並排的每一個都要重新計算欄列
      target.panes.forEach((other) => (other.size = ''));
      close.addEventListener('click', () => {
        closePane({ session, group: target, pane });
        render();
      });
      host.addEventListener('focusin', () => {
        target.focus = target.panes.indexOf(pane);
        markFocus(target);
      });
      session.active = target.id;
      session.error = '';
      shown.stripKey = '';
      render();
      term.focus();
    } catch (error) {
      if (opened.id != null) invoke('shell_close', { id: opened.id }).catch(() => {});
      opened.host?.remove();
      session.error = String(error);
      shown.stripKey = '';
      render();
    }
  };

  function closePane({ session, group, pane }) {
    invoke('shell_close', { id: pane.id }).catch(() => {});
    pane.gpu?.detach();
    pane.term.dispose();
    pane.host.remove();
    group.panes = group.panes.filter((other) => other !== pane);
    group.ratios = equalRatios(group.panes.length);
    group.focus = Math.min(group.focus, Math.max(0, group.panes.length - 1));
    group.panes.forEach((other) => (other.size = ''));
    if (group.panes.length === 0) {
      const index = session.groups.indexOf(group);
      session.groups = session.groups.filter((other) => other !== group);
      // 關掉正在看的那一組：切到左邊那一組，沒有就回 Claude
      if (session.active === group.id) session.active = session.groups[Math.max(0, index - 1)]?.id ?? CLAUDE;
    }
    shown.stripKey = '';
  }
  const closeGroup = ({ session, group }) => [...group.panes].forEach((pane) => closePane({ session, group, pane }));

  // session 被關掉了：它的 shell 一起收掉
  const closeOrphans = () => {
    const alive = new Set(app().terminalState().agentIds);
    [...sessions].filter(([agentId]) => !alive.has(agentId)).forEach(([agentId, session]) => {
      [...session.groups].forEach((group) => closeGroup({ session, group }));
      sessions.delete(agentId);
    });
  };

  // ---- 畫面 ----

  const stripOf = () => {
    const existing = document.getElementById(STRIP_ID);
    if (existing) return existing;
    const strip = Object.assign(document.createElement('div'), { id: STRIP_ID });
    strip.setAttribute('role', 'tablist');
    document.body.append(strip);
    return strip;
  };

  const tabOf = ({ label, isSelected, isExited = false, onSelect, onClose }) => {
    const tab = Object.assign(document.createElement('div'), { className: 'pa-sh-tab', title: label });
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-selected', String(isSelected));
    tab.dataset.exited = String(isExited);
    tab.append(Object.assign(document.createElement('span'), { textContent: label }));
    tab.addEventListener('click', onSelect);
    if (onClose) {
      const close = Object.assign(document.createElement('button'), { type: 'button', textContent: '✕', title: '關閉這個分頁（並排的終端機一起關）' });
      close.addEventListener('click', (event) => {
        event.stopPropagation();
        onClose();
      });
      tab.append(close);
    }
    return tab;
  };

  const select = ({ session, active }) => {
    session.active = active;
    shown.stripKey = '';
    render();
    const group = activeGroupOf(session);
    if (group) group.panes[group.focus]?.term.focus();
    else app().terminalOf?.(shown.xterm)?.focus();
  };

  // 放大終端機：檔案／Git 面板開著時，終端機佔滿右邊整個區塊（等於按面板上的「▭ 檢視」收合鈕，像 VS Code 的最大化面板）。
  // 純 Claude 模式沒有那顆鈕，回傳 null 就不顯示放大鈕
  const maximizeState = () => {
    const toggle = document.querySelector('#pa-git-panel .pa-git-viewtoggle');
    if (!toggle || toggle.getClientRects().length === 0) return null;
    return { toggle, isMaximized: toggle.getAttribute('aria-pressed') === 'true' };
  };

  const renderStrip = (session) => {
    const shareCount = window.__paShare?.count() ?? 0;
    const maximize = maximizeState();
    const key = JSON.stringify([shown.agentId, session.active, session.error, shareCount, maximize?.isMaximized ?? null, session.groups.map((group) => [group.id, group.panes.map((pane) => [pane.id, pane.title, pane.isExited])])]);
    if (key === shown.stripKey) return;
    shown.stripKey = key;
    const group = activeGroupOf(session);
    const add = Object.assign(document.createElement('button'), { type: 'button', textContent: '＋', title: '開一個新的終端機分頁（在這個 session 的專案資料夾）' });
    add.addEventListener('click', () => openShell());
    // 純 Claude 的分頁：在同一個資料夾開一個全新的 claude 對話（跟上面的 Claude 分頁各自獨立）
    const addClaude = Object.assign(document.createElement('button'), { type: 'button', textContent: '✦ Claude', title: '開一個新分頁跑全新的 Claude 對話（在這個 session 的專案資料夾）' });
    addClaude.addEventListener('click', () => openShell({ startWith: CLAUDE_TAB }));
    const split = Object.assign(document.createElement('button'), { type: 'button', textContent: '◫' });
    split.disabled = !group || group.panes.length >= MAX_PANES;
    split.title = !group ? '分割：先切到一個 shell 分頁（Claude 的終端機不能分割）' : group.panes.length >= MAX_PANES ? `一個分頁最多並排 ${MAX_PANES} 個` : '分割：在右邊再開一個終端機，左右並排';
    split.addEventListener('click', () => group && openShell({ group }));
    const maximizeButton = maximize
      ? Object.assign(document.createElement('button'), {
          type: 'button',
          textContent: maximize.isMaximized ? '❐' : '⛶',
          title: maximize.isMaximized ? '還原：把上面的檢視（檔案內容、diff）顯示回來' : '放大：終端機佔滿右邊整個區塊（再按一次還原）',
        })
      : null;
    maximizeButton?.addEventListener('click', () => maximize.toggle.click());
    // 只收起下方終端機區塊（跟 Ctrl+` 一樣），終端機與分頁都還在、檔案面板留著；跟 maximize 一樣只在面板開著時出現
    const closeDockButton = maximize
      ? Object.assign(document.createElement('button'), { type: 'button', textContent: '✕', title: '收起終端機（Ctrl+`），檔案面板留著；終端機與分頁都不會關' })
      : null;
    closeDockButton?.addEventListener('click', () => window.__paToggleTerminal?.());
    stripOf().replaceChildren(
      tabOf({ label: `✦ ${app().agentNameOf?.(shown.agentId) || 'Claude'}`, isSelected: session.active === CLAUDE, onSelect: () => select({ session, active: CLAUDE }) }),
      ...session.groups.map((candidate) =>
        tabOf({
          label: candidate.panes.map((pane) => pane.title).join(' | '),
          isSelected: session.active === candidate.id,
          isExited: candidate.panes.every((pane) => pane.isExited),
          onSelect: () => select({ session, active: candidate.id }),
          onClose: () => {
            closeGroup({ session, group: candidate });
            render();
          },
        }),
      ),
      add,
      addClaude,
      split,
      // 公開網址（Cloudflare 通道）：轉送連接埠、分享的頁面、訪客留言；按了浮出 share-panel.js 的視窗，不佔終端機位置
      ...(window.__paShare
        ? [
            Object.assign(
              tabOf({
                label: `🔌 公開網址${shareCount > 0 ? ` ${shareCount}` : ''}`,
                isSelected: false,
                onSelect: () => window.__paShare.toggleFloating(),
              }),
              { style: 'margin-left: auto; flex: 0 0 auto;' },
            ),
          ]
        : []),
      // 放在最右邊（跟 VS Code 一樣）；沒有公開網址分頁時由它自己推到右邊
      ...(maximizeButton ? [Object.assign(maximizeButton, { style: window.__paShare ? '' : 'margin-left: auto;' })] : []),
      ...(closeDockButton ? [closeDockButton] : []),
      ...(session.error ? [Object.assign(document.createElement('div'), { className: 'pa-sh-error', textContent: session.error, title: session.error })] : []),
    );
  };

  // Claude 的終端機：看 shell 時藏起來（只是看不見，大小與內容都不動），回到 Claude 再顯示
  const setClaudeHidden = (isHidden) => {
    const target = shown.xterm?.parentElement ?? shown.xterm ?? null;
    if (shown.hidden && shown.hidden !== target) shown.hidden.style.visibility = '';
    if (target) target.style.visibility = isHidden ? 'hidden' : '';
    shown.hidden = isHidden ? target : null;
    // 每次同步都會到這裡：值沒變就不寫，寫了會叫醒整頁的監看器
    if (document.body.dataset.paShellActive !== String(isHidden)) document.body.dataset.paShellActive = String(isHidden);
  };

  const hideAllHosts = () => sessions.forEach((session) => panesOf(session).forEach((pane) => (pane.host.style.display = 'none')));
  // 一頁能開的 WebGL context 有上限，看不到的也不必畫：顯示中的那幾個才掛 GPU 繪製，其他卸掉（掛、卸重複呼叫都沒有作用）
  const syncGpu = (visiblePanes) =>
    sessions.forEach((session) => panesOf(session).forEach((pane) => (visiblePanes.includes(pane) ? pane.gpu?.attach() : pane.gpu?.detach())));

  function markFocus(group) {
    group.panes.forEach((pane, index) => {
      pane.host.dataset.split = String(group.panes.length > 1);
      pane.host.dataset.focused = String(index === group.focus);
    });
  }

  // 並排之間的分隔線：拖曳時改相鄰兩個的比例（兩個加起來不變）
  const dividerAt = (index) => {
    if (dividers[index]) return dividers[index];
    const divider = Object.assign(document.createElement('div'), { className: DIVIDER_CLASS, title: '拖曳調整左右比例（雙擊還原成平均）' });
    divider.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      divider.setPointerCapture(event.pointerId);
      divider.dataset.dragging = 'true';
    });
    divider.addEventListener('pointermove', (event) => {
      const group = shown.agentId == null ? null : activeGroupOf(sessionOf(shown.agentId));
      if (divider.dataset.dragging !== 'true' || !group || !shown.xterm) return;
      const rect = (shown.xterm.parentElement ?? shown.xterm).getBoundingClientRect();
      const before = group.ratios.slice(0, index).reduce((sum, ratio) => sum + ratio, 0);
      const pair = group.ratios[index] + group.ratios[index + 1];
      const wanted = (event.clientX - rect.left) / rect.width - before;
      const left = Math.max(MIN_RATIO, Math.min(pair - MIN_RATIO, wanted));
      group.ratios = group.ratios.map((ratio, position) => (position === index ? left : position === index + 1 ? pair - left : ratio));
      render();
    });
    const stop = () => delete divider.dataset.dragging;
    divider.addEventListener('pointerup', stop);
    divider.addEventListener('pointercancel', stop);
    divider.addEventListener('dblclick', () => {
      const group = shown.agentId == null ? null : activeGroupOf(sessionOf(shown.agentId));
      if (!group) return;
      group.ratios = equalRatios(group.panes.length);
      render();
    });
    document.body.append(divider);
    dividers[index] = divider;
    return divider;
  };
  const hideDividers = (from = 0) => dividers.slice(from).forEach((divider) => (divider.style.display = 'none'));

  function render() {
    const { agentId, xterm, strip } = shown;
    if (agentId == null || !xterm || !strip) return;
    const session = sessionOf(agentId);
    Object.assign(stripOf().style, { display: 'flex', left: `${strip.left}px`, top: `${strip.top}px`, width: `${strip.width}px` });
    renderStrip(session);
    const group = activeGroupOf(session);
    hideAllHosts();
    const rect = (xterm.parentElement ?? xterm).getBoundingClientRect();
    setClaudeHidden(Boolean(group));
    syncGpu(group?.panes ?? []);
    if (!group) return hideDividers();
    const usable = rect.width - DIVIDER_SIZE * (group.panes.length - 1);
    markFocus(group);
    group.panes.reduce((left, pane, index) => {
      const width = usable * group.ratios[index];
      Object.assign(pane.host.style, { display: 'block', left: `${left}px`, top: `${rect.top}px`, width: `${width}px`, height: `${rect.height}px` });
      // 大小變了才重新計算欄列（fit 會觸發 onResize 通知 Rust）
      const size = `${Math.round(width)}x${Math.round(rect.height)}`;
      if (pane.size !== size && width > 0 && rect.height > 0) {
        pane.size = size;
        pane.fit.fit();
      }
      if (index < group.panes.length - 1) Object.assign(dividerAt(index).style, { display: 'block', left: `${left + width}px`, top: `${rect.top}px`, height: `${rect.height}px` });
      return left + width + DIVIDER_SIZE;
    }, rect.left);
    hideDividers(group.panes.length - 1);
  }

  // git.js 每次同步呼叫：next = { agentId, xterm, dir, strip: { left, top, width } }；不在檔案／Git 模式（或終端機被收起來）給 null
  const place = (next) => {
    closeOrphans();
    if (!next) {
      const strip = document.getElementById(STRIP_ID);
      if (strip) strip.style.display = 'none';
      hideAllHosts();
      syncGpu([]);
      hideDividers();
      setClaudeHidden(false);
      Object.assign(shown, { agentId: null, xterm: null, dir: null, strip: null, stripKey: '' });
      return;
    }
    if (shown.agentId !== next.agentId) shown.stripKey = '';
    Object.assign(shown, next);
    render();
  };

  // 這個 session 有沒有開 shell（純 Claude 模式下有才顯示分頁列）
  const hasShells = (agentId) => (sessions.get(agentId)?.groups.length ?? 0) > 0;
  // 從外面（上方的「⌨ 終端機」鈕）開一個 shell：先記下對象，分頁列的位置等下一次同步由 place() 給
  const openFor = ({ agentId, xterm, dir }) => {
    if (shown.agentId !== agentId) shown.stripKey = '';
    Object.assign(shown, { agentId, xterm, dir });
    return openShell();
  };

  window.__paShellPanel = { STRIP_HEIGHT, place, hasShells, openFor };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    startListening();
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
