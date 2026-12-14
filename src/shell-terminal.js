// 「開終端機」：在左下「+」旁邊多一顆「>_」，選資料夾後開一個普通 shell（Windows 是 Git Bash，沒有才用 PowerShell；
// Mac 是使用者的登入 shell），不跑 Claude，可以打 git、npm。
// pixel-agents 只會在 PTY 裡跑 `claude`：先呼叫 arm_shell_launch 留下一次性記號，再走官方的啟動流程，
// 由 claude shim 讀到記號改開 shell（見 main.rs、src/bin/claude-shim.rs）。開出來的仍算一個 agent，終端機、背景都照常可用，
// 辦公室裡也會有一個人物，自動取名「終端機」方便分辨。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-shell-button';
  // 「💬 新對話」：不用選資料夾就開一個 Claude（跟 Claude Desktop 一樣直接聊）
  const CHAT_ID = 'pa-chat-button';
  const CHAT_NAME = '對話';
  const POPOVER_ID = 'pa-shell-popover';
  // 「+」的 title 會被 zh-tw.js 翻成中文，兩種都要認
  const LAUNCH_BUTTON = 'button[title="Launch agent"], button[title="啟動 agent"]';
  const SHELL_NAME = '終端機';
  const MAX_FIBER_HOPS = 30;
  // 等新的 agent 出現再取名；跟 shim 的記號有效時間一樣長
  const NAME_WAIT_MS = 15000;
  const NAME_POLL_MS = 300;

  const app = () => window.__pixelAgentsApp;

  // 「+」那一列工具列元件：props 有 directories（資料夾清單）與 onLaunch（官方啟動流程，會自動打開終端機）
  const findUp = (fiber, hops = 0) =>
    !fiber || hops > MAX_FIBER_HOPS
      ? null
      : fiber.memoizedProps?.onLaunch && Array.isArray(fiber.memoizedProps.directories)
        ? fiber.memoizedProps
        : findUp(fiber.return, hops + 1);
  const toolbarProps = () => {
    const launchButton = document.querySelector(LAUNCH_BUTTON);
    return launchButton ? findUp(app().fiberOf(launchButton)) : null;
  };

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover, #${BUTTON_ID}[aria-expanded="true"] { background: var(--color-panel-hover, #3a3a52); }
    #${CHAT_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center; cursor: pointer; user-select: none;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px;
    }
    #${CHAT_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${CHAT_ID}[aria-busy="true"] { opacity: .5; cursor: wait; }
    #${POPOVER_ID} {
      position: fixed; z-index: 1000; min-width: 220px; max-width: 360px; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: 14px; display: flex; flex-direction: column;
    }
    #${POPOVER_ID} .pa-shell-title { color: var(--color-text-muted, #ffffff80); font-size: 12px; padding: 2px 10px 4px; }
    #${POPOVER_ID} .pa-shell-item {
      display: block; width: 100%; padding: 4px 10px; box-sizing: border-box; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0; text-align: left;
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${POPOVER_ID} .pa-shell-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${POPOVER_ID} .pa-shell-browse { border-top: 1px solid var(--color-border, #4a4a6a); margin-top: 4px; padding-top: 6px; }
    #${POPOVER_ID} .pa-shell-error { color: var(--color-status-error, #ff6b6b); font-size: 12px; padding: 4px 10px; }
  `;

  const closePopover = () => {
    document.getElementById(POPOVER_ID)?.remove();
    document.getElementById(BUTTON_ID)?.setAttribute('aria-expanded', 'false');
  };

  // 新開的 agent 出現後取名；等不到（啟動失敗）就算了
  const nameNewAgent = ({ before, name }) => {
    const deadline = Date.now() + NAME_WAIT_MS;
    const poll = () => {
      const agentId = app().terminalState().agentIds.find((id) => !before.has(id));
      if (agentId != null) return app().setAgentName?.({ agentId, name });
      if (Date.now() < deadline) setTimeout(poll, NAME_POLL_MS);
    };
    poll();
  };

  // 走官方啟動流程開一個不跑 Claude 的角色；kind 給 arm_shell_launch（沒給是 shell，'browser' 是內建瀏覽器）。
  // directory 沒給就用小程式資料夾。失敗會 throw，由呼叫端顯示
  const launchSpecial = async ({ kind, name, directory }) => {
    const props = toolbarProps();
    if (!props) throw new Error('找不到啟動按鈕');
    const appDir = await invoke('arm_shell_launch', { kind });
    nameNewAgent({ before: new Set(app().terminalState().agentIds), name });
    props.onLaunch(directory ?? { name, path: appDir });
  };
  app().launchSpecial = launchSpecial;

  // 開一個普通的 Claude agent（走官方啟動流程），等它出現後取名，回傳它的 agentId。給 BMAD 角色啟動器用
  // 這支程式開出來的 Claude 在哪個資料夾（不在「+」清單裡的資料夾，pixel-agents 那邊查不到）
  const launchedDirectories = new Map();
  app().launchedDirectoryOf = (agentId) => launchedDirectories.get(agentId) ?? null;
  const launchClaude = ({ directory, name }) =>
    new Promise((resolve, reject) => {
      const props = toolbarProps();
      if (!props) return reject(new Error('找不到啟動按鈕'));
      const before = new Set(app().terminalState().agentIds);
      props.onLaunch(directory);
      const deadline = Date.now() + NAME_WAIT_MS;
      const poll = () => {
        const agentId = app().terminalState().agentIds.find((id) => !before.has(id));
        if (agentId != null) {
          app().setAgentName?.({ agentId, name: app().reserveAgentName?.(name) ?? name });
          launchedDirectories.set(agentId, directory.path);
          return resolve(agentId);
        }
        if (Date.now() > deadline) return reject(new Error('等不到新的 agent 出現'));
        setTimeout(poll, NAME_POLL_MS);
      };
      poll();
    });
  app().launchClaude = launchClaude;
  app().launchDirectories = () => toolbarProps()?.directories ?? [];

  const launchShell = async ({ directory, popover }) => {
    try {
      // 已經有「終端機」就接著編號：終端機 2、終端機 3…
      await launchSpecial({ name: app().reserveAgentName?.(SHELL_NAME) ?? SHELL_NAME, directory });
    } catch (error) {
      const message = document.createElement('div');
      message.className = 'pa-shell-error';
      message.textContent = `無法開終端機：${error}`;
      popover.append(message);
      return;
    }
    closePopover();
  };

  const openPopover = (button) => {
    const props = toolbarProps();
    if (!props) return;
    const popover = document.createElement('div');
    popover.id = POPOVER_ID;
    popover.setAttribute('role', 'menu');
    const title = document.createElement('div');
    title.className = 'pa-shell-title';
    title.textContent = '在哪個資料夾開終端機？';
    const items = props.directories.map((directory) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'pa-shell-item';
      item.setAttribute('role', 'menuitem');
      item.textContent = directory.name;
      item.title = directory.path;
      item.addEventListener('click', () => launchShell({ directory, popover }));
      return item;
    });
    // 不在清單裡的資料夾：叫出系統的選資料夾視窗，選完直接開（不加進「+」的清單）
    const browse = document.createElement('button');
    browse.type = 'button';
    browse.className = 'pa-shell-item pa-shell-browse';
    browse.setAttribute('role', 'menuitem');
    browse.textContent = '📂 瀏覽其他資料夾…';
    browse.addEventListener('click', async () => {
      const path = await app().pickFolder?.();
      if (path) launchShell({ directory: { name: app().folderNameOf(path), path }, popover });
    });
    const create = document.createElement('button');
    create.type = 'button';
    create.className = 'pa-shell-item pa-shell-browse';
    create.setAttribute('role', 'menuitem');
    create.textContent = '➕ 建立新專案資料夾…';
    create.addEventListener('click', async () => {
      const directory = await app().createFolder?.().catch((error) => {
        window.__paUi.notice({ title: '建立資料夾失敗', lines: [String(error?.message ?? error)] });
        return null;
      });
      if (directory) launchShell({ directory, popover });
    });
    popover.append(title, ...items, create, browse);
    document.body.append(popover);
    // 工具列在畫面底部，選單往上開
    const rect = button.getBoundingClientRect();
    popover.style.left = `${rect.left}px`;
    popover.style.bottom = `${window.innerHeight - rect.top + 6}px`;
    button.setAttribute('aria-expanded', 'true');
  };

  const createButton = () => {
    const button = document.createElement('button');
    button.id = BUTTON_ID;
    button.type = 'button';
    button.title = '開終端機（不跑 Claude）';
    button.setAttribute('aria-label', '開終端機');
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    button.textContent = '>_';
    button.addEventListener('click', () => {
      if (document.getElementById(POPOVER_ID)) return closePopover();
      openPopover(button);
    });
    return button;
  };

  // 放在「+」那一組的後面；React 重畫整列時會被拿掉，再補回去
  // 用本地時間當對話資料夾的名字，例如 2026-12-10-153012
  const chatFolderName = () => {
    const now = new Date();
    const pad = (value) => String(value).padStart(2, '0');
    return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  };
  // 新對話的資料夾是小程式剛建的空資料夾，Claude Code 還是會問「要不要信任這個資料夾」：
  // 看到這個問題就替使用者選「Yes, I trust this folder」（往下一格再按 Enter），不用每次新對話都按一次。
  // 只用在新對話，使用者自己選的專案資料夾照舊讓他自己決定
  const TRUST_PROMPT = 'Yes, I trust this folder';
  const TRUST_WAIT_MS = 20000;
  const TRUST_POLL_MS = 400;
  const visibleTerminalOf = (agentId) => {
    if (app().terminalState().shownAgentId !== agentId) return null;
    const xterm = [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null && !el.closest('.pa-shell-host'));
    return xterm ? app().terminalOf(xterm) : null;
  };
  const screenText = (terminal) => {
    const buffer = terminal.buffer.active;
    return Array.from({ length: buffer.length }, (_, row) => buffer.getLine(row)?.translateToString(true) ?? '').join('\n');
  };
  const acceptTrustPrompt = (agentId) => {
    const deadline = Date.now() + TRUST_WAIT_MS;
    const poll = () => {
      const terminal = visibleTerminalOf(agentId);
      if (terminal && screenText(terminal).includes(TRUST_PROMPT)) {
        terminal.input('\x1b[B');
        setTimeout(() => terminal.input('\r'), TRUST_POLL_MS);
        return;
      }
      if (Date.now() < deadline) setTimeout(poll, TRUST_POLL_MS);
    };
    poll();
  };
  // 在指定的對話資料夾開一個 Claude，等它準備好（中途問信任資料夾就替使用者答 Yes）再送第一句話。給設定面板的「上傳 HTML 模板」用
  const READY_MIN_MS = 3000;
  const READY_QUIET_MS = 1500;
  const READY_MAX_MS = 45000;
  const SUBMIT_DELAY_MS = 150;
  const waitUntilReady = (agentId) =>
    new Promise((resolve, reject) => {
      const startedAt = Date.now();
      const seen = { screen: '', changedAt: startedAt, isTrustAnswered: false };
      const poll = () => {
        const now = Date.now();
        const terminal = visibleTerminalOf(agentId);
        const screen = terminal ? screenText(terminal).trim() : '';
        if (screen !== seen.screen) Object.assign(seen, { screen, changedAt: now });
        if (terminal && !seen.isTrustAnswered && screen.includes(TRUST_PROMPT)) {
          seen.isTrustAnswered = true;
          terminal.input('\x1b[B');
          setTimeout(() => terminal.input('\r'), TRUST_POLL_MS);
          seen.changedAt = now;
        }
        const isQuiet = screen !== '' && !screen.includes(TRUST_PROMPT) && now - seen.changedAt >= READY_QUIET_MS && now - startedAt >= READY_MIN_MS;
        if (terminal && isQuiet) return resolve(terminal);
        if (now - startedAt > READY_MAX_MS) return reject(new Error('等不到 Claude 準備好'));
        setTimeout(poll, TRUST_POLL_MS);
      };
      poll();
    });
  app().launchChatWith = async ({ path, name, message }) => {
    const agentId = await launchClaude({ directory: { name: CHAT_NAME, path }, name });
    const terminal = await waitUntilReady(agentId);
    terminal.paste(message);
    // 貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
  };
  app().chatFolderName = chatFolderName;

  // 開一個新對話（空資料夾裡的 Claude），回傳 agentId；失敗會 throw
  const newChat = async () => {
    const path = await invoke('create_chat_folder', { name: chatFolderName() });
    const agentId = await launchClaude({ directory: { name: CHAT_NAME, path }, name: CHAT_NAME });
    acceptTrustPrompt(agentId);
    return agentId;
  };
  app().newChat = newChat;

  const startChat = async (button) => {
    if (button.getAttribute('aria-busy') === 'true') return;
    button.setAttribute('aria-busy', 'true');
    try {
      await newChat();
    } catch (error) {
      window.__paUi.notice({ title: '開不了新對話', lines: [String(error?.message ?? error)] });
    } finally {
      button.removeAttribute('aria-busy');
    }
  };
  const createChatButton = () => {
    const button = Object.assign(document.createElement('button'), { id: CHAT_ID, type: 'button', textContent: '💬', title: '新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）\n按右鍵：以前的對話、搬到專案' });
    button.setAttribute('aria-label', '新對話');
    button.addEventListener('click', () => startChat(button));
    return button;
  };

  // 「+」那一組後面依序放「💬 新對話」與「>_」；React 重畫整列時會被拿掉，再補回去。
  // 兩顆一起擺好才算數，免得跟其他也想貼在後面的按鈕（🌐、🎭）互相搶位置
  const ensureButton = () => {
    const launchGroup = document.querySelector(LAUNCH_BUTTON)?.closest('.flex.shrink-0');
    if (!launchGroup) return;
    const chat = document.getElementById(CHAT_ID);
    if (launchGroup.nextElementSibling === chat && chat?.nextElementSibling?.id === BUTTON_ID) return;
    const chatButton = chat ?? createChatButton();
    const shellButton = document.getElementById(BUTTON_ID) ?? createButton();
    launchGroup.after(chatButton, shellButton);
  };

  const onPointerDown = (event) => {
    if (!(event.target instanceof Element)) return;
    if (event.target.closest(`#${POPOVER_ID}, #${BUTTON_ID}`)) return;
    closePopover();
  };
  const onKeyDown = (event) => {
    if (event.key === 'Escape') closePopover();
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
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown);
    ensureButton();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
