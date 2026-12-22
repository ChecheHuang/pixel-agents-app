// 外部 agent（在小程式外面開的 Claude，或已經關掉只剩殘留的）頭像右鍵選單：
// - 取名字（原本右鍵的功能）
// - 從辦公室拿掉：用 pixel-agents 的「關閉 agent」，它會記住不再自動加回來；對話紀錄不會刪，還能從「最近」接著聊
// - 清掉所有已結束的外部 agent：Claude 程序已經不在的（Rust 端 claude_sessions.rs 讀 ~/.claude/sessions 判斷）
// - 自動清：已結束的外部 agent（判斷同上）連續兩次檢查都結束，就自動拿掉；用資料夾名稱猜的也算，猜錯的代價是
//   那個 agent 被 pixel-agents 記成「不再加回來」，要從「最近」重新接回
// agent-status.js 的卡片右鍵遇到外部 agent 會改叫這裡的 window.__paExternalAgentMenu。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const MENU_ID = 'pa-external-menu';
  const MAX_FIBER_NODES = 20000;

  const app = () => window.__pixelAgentsApp;

  const css = `
    #${MENU_ID} {
      position: fixed; z-index: 1000; min-width: 220px; max-width: 320px; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: system-ui, sans-serif; font-size: 13px;
    }
    #${MENU_ID} .pa-menu-title { padding: 2px 10px 6px; color: var(--color-text-muted, #ffffff80); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${MENU_ID} button {
      display: block; width: 100%; padding: 6px 10px; text-align: left; cursor: pointer; font: inherit;
      background: transparent; color: inherit; border: 0;
    }
    #${MENU_ID} button:hover:not(:disabled) { background: var(--color-panel-hover, #3a3a52); }
    #${MENU_ID} button:disabled { cursor: default; color: var(--color-text-muted, #ffffff80); }
  `;

  // 從 React 根往下找第一個符合的 props（pixel-agents 沒有對外 API，關閉 agent 只能借它的 onCloseAgent）
  const rootProps = (isMatch) => {
    const root = document.getElementById('root');
    const key = root && Object.keys(root).find((name) => name.startsWith('__reactContainer$'));
    const stack = key ? [root[key]] : [];
    for (let visited = 0; stack.length && visited < MAX_FIBER_NODES; visited++) {
      const fiber = stack.pop();
      if (fiber.memoizedProps && isMatch(fiber.memoizedProps)) return fiber.memoizedProps;
      if (fiber.sibling) stack.push(fiber.sibling);
      if (fiber.child) stack.push(fiber.child);
    }
    return null;
  };
  // 有正式接口（自己的 fork）時直接用；官方版沒有，退回上面從 React 內部結構找
  const closeAgent = (agentId) => {
    const actions = window.__pixelAgents?.getActions();
    if (actions) return actions.closeAgent(agentId);
    return rootProps((p) => typeof p.onCloseAgent === 'function')?.onCloseAgent(agentId);
  };
  const officeAgents = () => {
    const api = window.__pixelAgents;
    if (api) {
      const characters = api.getOffice()?.officeState.characters;
      const agentIds = api.getState()?.agentIds;
      if (!characters || !agentIds) return [];
      return agentIds.map((agentId) => ({ agentId, character: characters.get(agentId) }));
    }
    const props = rootProps((p) => p.officeState?.characters instanceof Map && Array.isArray(p.agents));
    return props ? props.agents.map((agentId) => ({ agentId, character: props.officeState.characters.get(agentId) })) : [];
  };

  const baseName = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? '';

  // 已結束：知道它的 session 就看那個 session 還在不在；不知道（暫存資料夾、對話清單沒列到）就看有沒有在同名資料夾跑的 Claude
  const isEnded = ({ agentId, character, live }) => {
    const session = app().sessionOf(agentId);
    if (session) return !live.some((entry) => entry.session === session);
    const folder = character?.directoryName;
    return !live.some((entry) => folder && baseName(entry.cwd) === folder);
  };

  const endedExternalAgents = async () => {
    const live = await invoke('claude_live_sessions').catch(() => null);
    // 讀不到就當作都還活著，寧可不清
    if (!live) return [];
    return officeAgents()
      .filter(({ agentId, character }) => app().isExternalAgent?.(agentId) && !character?.isSubagent)
      .filter(({ agentId, character }) => isEnded({ agentId, character, live }))
      .map(({ agentId }) => agentId);
  };

  // 自動清掉已結束的外部 agent（判斷跟右鍵的「清掉已結束」同一套）。視窗看不到時不查（__paEvery）；連續兩次都結束才拿掉，避開剛啟動、session 檔還沒寫好的瞬間；同時只查一次
  const AUTO_CLEAN_MS = 30_000;
  const autoClean = { previouslyEnded: new Set(), isChecking: false };
  const cleanEndedAgents = async () => {
    if (autoClean.isChecking) return;
    autoClean.isChecking = true;
    try {
      const ended = await endedExternalAgents();
      const confirmed = ended.filter((agentId) => autoClean.previouslyEnded.has(agentId));
      autoClean.previouslyEnded = new Set(ended);
      confirmed.forEach(closeAgent);
    } finally {
      autoClean.isChecking = false;
    }
  };

  const closeMenu = () => document.getElementById(MENU_ID)?.remove();

  const menuItem = ({ text, title = '', isDisabled = false, onClick }) => {
    const button = Object.assign(document.createElement('button'), { type: 'button', textContent: text, title, disabled: isDisabled });
    button.addEventListener('click', () => {
      closeMenu();
      onClick();
    });
    return button;
  };

  const openMenu = async ({ agentId, x, y, rename }) => {
    closeMenu();
    const ended = await endedExternalAgents();
    // 等查詢的時候又右鍵了一次的話，前一次的選單可能已經長出來了：再關一次，不然會有兩個同 id 的選單
    closeMenu();
    const isThisEnded = ended.includes(agentId);
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    const name = app().agentNameOf?.(agentId) || app().titleOf(agentId) || `Agent ${agentId}`;
    menu.append(
      Object.assign(document.createElement('div'), { className: 'pa-menu-title', textContent: `🔒 ${name}${isThisEnded ? '（已結束）' : '（執行中）'}` }),
      menuItem({ text: '✏ 取名字', onClick: rename }),
      menuItem({
        text: '✕ 從辦公室拿掉',
        title: isThisEnded
          ? '對話紀錄不會刪，之後還能從「最近」接著聊'
          : '這個 Claude 還在跑：拿掉後它不會再出現在辦公室（它本身不受影響）',
        onClick: () => closeAgent(agentId),
      }),
      menuItem({
        text: `🧹 清掉已結束的外部 agent（${ended.length} 個）`,
        title: 'Claude 已經關掉、只剩殘留的外部 agent 全部拿掉；對話紀錄不會刪',
        isDisabled: ended.length === 0,
        onClick: () => ended.forEach(closeAgent),
      }),
    );
    document.body.append(menu);
    menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - menu.offsetHeight - 8))}px`;
  };

  window.__paExternalAgentMenu = (request) =>
    openMenu(request).catch((error) => window.__paUi?.notice({ title: '選單打不開', lines: [window.__paUi.friendlyError(error)] }));
  // 給其他腳本（card-callout.js 叫不出外部視窗時）：查它是不是已經結束、直接拿掉一個外部 agent
  window.__paExternalAgents = { remove: closeAgent, isEnded: async (agentId) => (await endedExternalAgents()).includes(agentId) };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener(
      'pointerdown',
      (event) => {
        if (!(event.target instanceof Element && event.target.closest(`#${MENU_ID}`))) closeMenu();
      },
      true,
    );
    document.addEventListener('keydown', (event) => event.key === 'Escape' && closeMenu());
    window.__paEvery(cleanEndedAgents, AUTO_CLEAN_MS);
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
