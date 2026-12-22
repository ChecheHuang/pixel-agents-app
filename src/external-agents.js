// 外部 agent（在小程式外面開的 Claude）頭像右鍵選單：
// - 取名字（原本右鍵的功能）
// - 從辦公室拿掉：用 pixel-agents 的「關閉 agent」，它會記住不再自動加回來；對話紀錄不會刪，還能從「最近」接著聊
// 已經結束的外部 agent 不用在這裡清：pixel-agents 看 Claude 程序還在不在，結束的不撿、已經在的自己拿掉（fork 的 endedSessions.ts）
// agent-status.js 的卡片右鍵遇到外部 agent 會改叫這裡的 window.__paExternalAgentMenu。
(() => {
  if (location.hostname !== '127.0.0.1') return;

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
    #${MENU_ID} button:hover { background: var(--color-panel-hover, #3a3a52); }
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
  const closeMenu = () => document.getElementById(MENU_ID)?.remove();

  const menuItem = ({ text, title = '', onClick }) => {
    const button = Object.assign(document.createElement('button'), { type: 'button', textContent: text, title });
    button.addEventListener('click', () => {
      closeMenu();
      onClick();
    });
    return button;
  };

  const openMenu = ({ agentId, x, y, rename }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    const name = app().agentNameOf?.(agentId) || app().titleOf(agentId) || `Agent ${agentId}`;
    menu.append(
      Object.assign(document.createElement('div'), { className: 'pa-menu-title', textContent: `🔒 ${name}（執行中）` }),
      menuItem({ text: '✏ 取名字', onClick: rename }),
      menuItem({
        text: '✕ 從辦公室拿掉',
        title: '這個 Claude 還在跑：拿掉後它不會再出現在辦公室（它本身不受影響）',
        onClick: () => closeAgent(agentId),
      }),
    );
    document.body.append(menu);
    menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - menu.offsetHeight - 8))}px`;
  };

  window.__paExternalAgentMenu = openMenu;
  // 給其他腳本（card-callout.js 叫不出外部視窗時）：直接拿掉一個外部 agent
  window.__paExternalAgents = { remove: closeAgent };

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
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
