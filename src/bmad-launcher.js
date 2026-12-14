// BMAD 角色啟動器：在左下「>_」旁邊多一顆「🎭」。選專案資料夾 → 偵測有沒有裝 BMAD：
// 有就列出角色（分析師、產品經理、架構師、開發、測試…），按一下開一個 Claude agent、以角色命名，等它準備好後自動送出該角色的啟動指令；
// 沒裝就提供「在這個專案安裝 BMAD」，要使用者再按一次確認才會跑 npx（會改動專案資料夾）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-bmad-button';
  const POPOVER_ID = 'pa-bmad-popover';
  // 排在內建瀏覽器按鈕（🌐）後面；兩顆都想貼著「>_」會互相搶位置、一直重建，點了沒反應
  const ANCHOR_BUTTON_ID = 'pa-browser-button';
  // 新 agent 開起來後等它「畫面不再變動」才送指令；太早送會被 Claude 的啟動畫面吃掉
  const READY_MIN_MS = 3000;
  const READY_QUIET_MS = 1500;
  const READY_MAX_MS = 45000;
  const POLL_MS = 400;
  const SUBMIT_DELAY_MS = 150;

  const app = () => window.__pixelAgentsApp;
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover, #${BUTTON_ID}[aria-expanded="true"] { background: var(--color-panel-hover, #3a3a52); }
    #${POPOVER_ID} {
      position: fixed; z-index: 1000; min-width: 240px; max-width: 380px; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: 14px; display: flex; flex-direction: column;
    }
    #${POPOVER_ID} .pa-bmad-title { color: var(--color-text-muted, #ffffff80); font-size: 12px; padding: 2px 10px 4px; }
    #${POPOVER_ID} .pa-bmad-note { font-size: 12px; padding: 4px 10px; white-space: pre-wrap; }
    #${POPOVER_ID} .pa-bmad-error { color: var(--color-status-error, #ff6b6b); }
    #${POPOVER_ID} code { font-size: 11px; word-break: break-all; }
    #${POPOVER_ID} .pa-bmad-item {
      display: block; width: 100%; padding: 4px 10px; box-sizing: border-box; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0; text-align: left;
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${POPOVER_ID} .pa-bmad-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${POPOVER_ID} .pa-bmad-sep { border-top: 1px solid var(--color-border, #4a4a6a); margin-top: 4px; padding-top: 6px; }
  `;

  const element = ({ tag = 'div', className, text, title }) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    if (title) node.title = title;
    return node;
  };
  const item = ({ text, onClick, title, isSeparated = false }) => {
    const node = element({ tag: 'button', className: `pa-bmad-item${isSeparated ? ' pa-bmad-sep' : ''}`, text, title });
    node.type = 'button';
    node.addEventListener('click', onClick);
    return node;
  };

  const closePopover = () => {
    document.getElementById(POPOVER_ID)?.remove();
    document.getElementById(BUTTON_ID)?.setAttribute('aria-expanded', 'false');
    document.getElementById('pa-bmad-ask')?.setAttribute('aria-expanded', 'false');
  };

  // 畫面文字，用來判斷 Claude 的畫面是不是穩定下來了
  const screenOf = (terminal) => {
    const buffer = terminal.buffer.active;
    return Array.from({ length: buffer.length }, (_, row) => buffer.getLine(row)?.translateToString(true) ?? '').join('\n').trim();
  };
  const waitUntilReady = (terminal) =>
    new Promise((resolve) => {
      const startedAt = Date.now();
      let last = '';
      let changedAt = startedAt;
      const poll = () => {
        const now = Date.now();
        const screen = screenOf(terminal);
        if (screen !== last) {
          last = screen;
          changedAt = now;
        }
        const isQuiet = screen !== '' && now - changedAt >= READY_QUIET_MS && now - startedAt >= READY_MIN_MS;
        if (isQuiet || now - startedAt > READY_MAX_MS) return resolve();
        setTimeout(poll, POLL_MS);
      };
      poll();
    });
  const waitForShown = (agentId) =>
    new Promise((resolve, reject) => {
      const deadline = Date.now() + READY_MAX_MS;
      const poll = () => {
        if (app().terminalState().shownAgentId === agentId && visibleXterm()) return resolve(app().terminalOf(visibleXterm()));
        if (Date.now() > deadline) return reject(new Error('等不到新 agent 的終端機'));
        setTimeout(poll, POLL_MS);
      };
      poll();
    });

  // 開一個 Claude、取名，等它準備好再送第一句話（沒給 message 就只開）；回傳 agentId
  const launchClaudeWith = async ({ directory, name, message }) => {
    const agentId = await app().launchClaude({ directory, name });
    if (!message) return agentId;
    const terminal = await waitForShown(agentId);
    await waitUntilReady(terminal);
    terminal.paste(message);
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
    return agentId;
  };
  app().launchClaudeWith = launchClaudeWith;
  const launchRole = ({ directory, role }) => launchClaudeWith({ directory, name: role.label, message: role.command });

  // ---- 選單內容：選資料夾 → 角色（或安裝）----

  const show = (popover, ...children) => popover.replaceChildren(...children);

  // ---- 在目前這個 session 裡叫角色出來討論（不開新的 session）----

  const isClaudeAgent = (agentId) => agentId != null && (Boolean(app().sessionOf?.(agentId)) || !/^(終端機|瀏覽器)( \d+)?$/.test(app().agentNameOf?.(agentId) ?? ''));
  const PARTY_COMMAND = '/bmad-party-mode';
  const sendToShownSession = (text) => {
    const shownId = app().terminalState().shownAgentId;
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return window.__paUi.notice({ title: '找不到目前的終端機' });
    // 權限確認、選項問答的畫面送字會變成選了某個選項
    if (app().waitingAgents?.().some((waiting) => waiting.agentId === shownId)) return window.__paUi.notice({ title: '這個 session 正在等你回答', lines: ['先處理完再叫角色。'] });
    terminal.paste(text);
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
    terminal.focus();
  };

  const showSession = async ({ popover, agentId, directory }) => {
    show(popover, element({ className: 'pa-bmad-note', text: '偵測中…' }));
    const scan = await invoke('bmad_scan', { path: directory.path }).catch((error) => ({ error: String(error) }));
    const otherProjects = item({ text: '＋ 其他專案／開新的 session…', isSeparated: true, onClick: () => showFolders(popover) });
    if (scan.error) return show(popover, element({ className: 'pa-bmad-note pa-bmad-error', text: scan.error }), otherProjects);
    // 這個專案還沒有 BMAD：照一般流程（安裝、設定）
    if (scan.roles.length === 0) return showInstall({ popover, directory, hasBmadFolder: scan.hasBmadFolder });
    if (!scan.hasBmadFolder) {
      show(popover, element({ className: 'pa-bmad-note', text: '正在用預設值完成 BMAD 設定…' }));
      const failure = await invoke('bmad_setup', { path: directory.path }).then(() => null, (reason) => String(reason));
      if (failure) return showSetup({ popover, directory, roleCount: scan.roles.length, error: failure });
      return showSession({ popover, agentId, directory });
    }
    show(
      popover,
      element({ className: 'pa-bmad-title', text: `在目前的「${app().agentNameOf?.(agentId) ?? directory.name}」叫出來討論` }),
      ...scan.roles.map((role) =>
        item({
          text: role.label,
          title: `${role.command}（在這個 session 裡切換成這個角色）`,
          onClick: () => {
            closePopover();
            sendToShownSession(role.command);
          },
        }),
      ),
      item({
        text: '👥 圓桌討論（多個角色一起）',
        title: `${PARTY_COMMAND}：讓好幾個 BMAD 角色一起討論你的題目`,
        isSeparated: true,
        onClick: () => {
          closePopover();
          sendToShownSession(PARTY_COMMAND);
        },
      }),
      otherProjects,
    );
  };

  const showFolders = (popover) => {
    const directories = app().launchDirectories?.() ?? [];
    show(
      popover,
      element({ className: 'pa-bmad-title', text: '哪個專案要用 BMAD 角色？' }),
      ...directories.map((directory) => item({ text: directory.name, title: directory.path, onClick: () => showRoles({ popover, directory }) })),
      item({
        text: '➕ 建立新專案資料夾…',
        isSeparated: true,
        onClick: async () => {
          const directory = await app().createFolder?.().catch((error) => {
            window.__paUi.notice({ title: '建立資料夾失敗', lines: [String(error?.message ?? error)] });
            return null;
          });
          if (directory) showRoles({ popover, directory });
        },
      }),
      item({
        text: '📂 瀏覽其他資料夾…',
        isSeparated: true,
        onClick: async () => {
          const path = await app().pickFolder?.();
          if (path) showRoles({ popover, directory: { name: app().folderNameOf(path), path } });
        },
      }),
    );
  };

  const showRoles = async ({ popover, directory, ...options }) => {
    show(popover, element({ className: 'pa-bmad-note', text: '偵測中…' }));
    const scan = await invoke('bmad_scan', { path: directory.path }).catch((error) => ({ error: String(error) }));
    if (scan.error) return show(popover, element({ className: 'pa-bmad-note pa-bmad-error', text: scan.error }), item({ text: '← 回到資料夾', onClick: () => showFolders(popover) }));
    // 角色技能與 _bmad 設定資料夾要同時有才算裝好；缺一個，角色啟動時會到處找設定、跳出讀工作資料夾外的權限提示
    if (scan.roles.length === 0) return showInstall({ popover, directory, hasBmadFolder: scan.hasBmadFolder });
    // BMAD V7 的安裝只放角色技能，_bmad 設定資料夾要在 Claude 裡說「bmad setup」才會建立；沒做這步，角色啟動時會到處找設定
    if (!scan.hasBmadFolder && !options.skipSetup) {
      if (options.isAfterSetup) return showSetup({ popover, directory, roleCount: scan.roles.length, error: '設定跑完了但還是沒看到 _bmad 資料夾' });
      show(popover, element({ className: 'pa-bmad-note', text: '正在用預設值完成 BMAD 設定…' }));
      const failure = await invoke('bmad_setup', { path: directory.path }).then(() => null, (reason) => String(reason));
      if (failure) return showSetup({ popover, directory, roleCount: scan.roles.length, error: failure });
      return showRoles({ popover, directory, isAfterSetup: true });
    }
    show(
      popover,
      element({ className: 'pa-bmad-title', text: `${directory.name} 的 BMAD 角色（開新的 Claude 並啟動角色）` }),
      ...scan.roles.map((role) =>
        item({
          text: role.label,
          title: role.command,
          onClick: () => {
            closePopover();
            launchRole({ directory, role }).catch((error) => window.__paUi.notice({ title: '開角色失敗', lines: [String(error?.message ?? error)] }));
          },
        }),
      ),
      item({ text: '← 換專案', isSeparated: true, onClick: () => showFolders(popover) }),
    );
  };

  // 技能裝好了但還沒做 bmad setup：開一個 Claude 幫你跑（它會建立 _bmad 設定資料夾）
  const showSetup = ({ popover, directory, roleCount, error }) =>
    show(
      popover,
      element({ className: 'pa-bmad-note', text: `${directory.name} 已經有 ${roleCount} 個 BMAD 角色技能，但還沒完成設定（缺少 _bmad 資料夾）。` }),
      element({ className: 'pa-bmad-note', text: 'BMAD 的設定只有兩題（設計系統路徑：不指定；單一或多個 repo：單一）。按下面第一個按鈕會用這些預設值直接完成，不用開 Claude。' }),
      ...(error ? [element({ className: 'pa-bmad-note pa-bmad-error', text: error })] : []),
      item({
        text: '完成設定（用預設值）',
        isSeparated: true,
        onClick: async () => {
          show(popover, element({ className: 'pa-bmad-note', text: '設定中…' }));
          const failure = await invoke('bmad_setup', { path: directory.path }).then(() => null, (reason) => String(reason));
          if (failure) return showSetup({ popover, directory, roleCount, error: failure });
          showRoles({ popover, directory });
        },
      }),
      item({
        text: '改用 Claude 逐題設定（開一個 Claude 說 bmad setup）',
        isSeparated: true,
        onClick: () => {
          closePopover();
          launchClaudeWith({ directory, name: 'BMAD 設定', message: 'bmad setup' }).catch((error) => window.__paUi.notice({ title: '開 Claude 失敗', lines: [String(error?.message ?? error)] }));
        },
      }),
      item({ text: '先不設定，直接選角色', onClick: () => showRoles({ popover, directory, skipSetup: true }) }),
      item({ text: '← 換專案', onClick: () => showFolders(popover) }),
    );

  // 沒裝：先說明會做什麼，使用者再按一次確認才安裝
  const showInstall = ({ popover, directory, hasBmadFolder }) =>
    show(
      popover,
      element({ className: 'pa-bmad-note', text: `${directory.name} 還沒有可用的 BMAD 角色${hasBmadFolder ? '（有 _bmad 資料夾，但沒有 Claude Code 的角色技能）' : ''}。` }),
      element({ className: 'pa-bmad-note', text: '安裝會把內建的 BMAD 7.2.1 角色技能複製到這個專案的 .claude/skills（離線、幾秒，已存在的檔案不會被蓋掉），並把它們加進這個專案的 .gitignore（不想忽略的話之後自己拿掉那幾行）。接著會用預設值完成 BMAD 的設定（需要 uv，你的電腦有就會自動完成）：' }),
      item({
        text: '確定安裝',
        isSeparated: true,
        onClick: async () => {
          show(popover, element({ className: 'pa-bmad-note', text: '安裝中…' }));
          const failure = await invoke('bmad_install', { path: directory.path }).then(() => null, (error) => String(error));
          if (failure) return show(popover, element({ className: 'pa-bmad-note pa-bmad-error', text: failure }), item({ text: '← 回到資料夾', onClick: () => showFolders(popover) }));
          showRoles({ popover, directory });
        },
      }),
      item({ text: '取消', onClick: () => showFolders(popover) }),
    );

  const openPopover = (button) => {
    const popover = element({});
    popover.id = POPOVER_ID;
    popover.setAttribute('role', 'menu');
    const agentId = app().terminalState().shownAgentId;
    const path = isClaudeAgent(agentId) ? (app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId)) : null;
    if (path) showSession({ popover, agentId, directory: { name: app().folderNameOf?.(path) ?? path, path } });
    else showFolders(popover);
    document.body.append(popover);
    const rect = button.getBoundingClientRect();
    // 靠右邊的按鈕（終端機右下角那排）選單會超出畫面，往左靠
    popover.style.left = `${Math.max(0, Math.min(rect.left, window.innerWidth - popover.offsetWidth - 8))}px`;
    popover.style.bottom = `${window.innerHeight - rect.top + 6}px`;
    button.setAttribute('aria-expanded', 'true');
  };
  // 終端機右下角的 🎭（voice-input.js 那排浮動按鈕）也用同一個選單：session 裡沒有左下的工具列
  window.__paBmad = { toggle: (button) => (document.getElementById(POPOVER_ID) ? closePopover() : openPopover(button)) };

  const createButton = () => {
    const button = element({ tag: 'button', text: '🎭', title: 'BMAD 角色（分析師、產品經理、架構師、開發、測試…）' });
    button.id = BUTTON_ID;
    button.type = 'button';
    button.setAttribute('aria-label', 'BMAD 角色');
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    button.addEventListener('click', () => (document.getElementById(POPOVER_ID) ? closePopover() : openPopover(button)));
    return button;
  };

  // 放在 🌐 的後面；React 重畫整列時會被拿掉，再補回去
  const ensureButton = () => {
    const anchor = document.getElementById(ANCHOR_BUTTON_ID);
    if (!anchor || anchor.nextElementSibling?.id === BUTTON_ID) return;
    document.getElementById(BUTTON_ID)?.remove();
    anchor.after(createButton());
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    let isScheduled = false;
    new MutationObserver(() => {
      if (isScheduled) return;
      isScheduled = true;
      requestAnimationFrame(() => {
        isScheduled = false;
        ensureButton();
      });
    }).observe(document.body, { subtree: true, childList: true });
    document.addEventListener(
      'pointerdown',
      (event) => {
        if (event.target instanceof Element && !event.target.closest(`#${POPOVER_ID}, #${BUTTON_ID}, #pa-bmad-ask`)) closePopover();
      },
      true,
    );
    document.addEventListener('keydown', (event) => event.key === 'Escape' && closePopover());
    ensureButton();
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
