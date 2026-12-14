// 左側對話清單（最近、依資料夾）右鍵 →「刪除對話」：確認後把對話紀錄移到資源回收筒（見 conversations.rs）。
// 正在跑的 agent 的對話不給刪。pixel-agents 下一次重讀清單才會拿掉那一列，先在畫面上藏起來。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const ROW = '[data-testid="conversation-row"]';
  const MENU_ID = 'pa-conversation-menu';
  const MAX_FIBER_HOPS = 6;
  const HIDDEN_ATTR = 'data-pa-deleted';

  const app = () => window.__pixelAgentsApp;

  // 列元件（Nh）的 props 有 conversation：sessionId、title，跑著的 agent 會有 agentId
  const conversationOf = (row) => {
    const find = (fiber, hops) =>
      !fiber || hops > MAX_FIBER_HOPS ? null : fiber.memoizedProps?.conversation ?? find(fiber.return, hops + 1);
    return find(app().fiberOf(row), 0);
  };

  // 已刪的對話在清單重讀前先藏起來；同一個對話可能同時出現在「最近」和資料夾底下
  const deletedIds = new Set();
  const hideDeletedRows = () =>
    document.querySelectorAll(ROW).forEach((row) => {
      const isDeleted = deletedIds.has(conversationOf(row)?.sessionId);
      if (isDeleted !== row.hasAttribute(HIDDEN_ATTR)) row.toggleAttribute(HIDDEN_ATTR, isDeleted);
    });

  const css = `
    ${ROW}[${HIDDEN_ATTR}] { display: none !important; }
    #${MENU_ID} {
      position: fixed; z-index: 1000; min-width: 200px; max-width: 320px; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: system-ui, sans-serif; font-size: 13px;
    }
    #${MENU_ID} .pa-menu-title {
      padding: 2px 10px 6px; color: var(--color-text-muted, #ffffff80);
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${MENU_ID} button {
      display: block; width: 100%; padding: 5px 10px; text-align: left; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0;
    }
    #${MENU_ID} button:hover { background: var(--color-panel-hover, #ffffff14); }
    #${MENU_ID} button.pa-danger { color: var(--color-status-error, #ff6b6b); }
    #${MENU_ID} .pa-menu-note { padding: 4px 10px; color: var(--color-text-muted, #ffffff80); white-space: normal; }
  `;

  const closeMenu = () => document.getElementById(MENU_ID)?.remove();

  const menuItem = ({ text, isDanger = false, onClick }) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = text;
    if (isDanger) button.className = 'pa-danger';
    button.addEventListener('click', onClick);
    return button;
  };

  const note = (text) => {
    const el = document.createElement('div');
    el.className = 'pa-menu-note';
    el.textContent = text;
    return el;
  };

  const remove = async ({ menu, conversation }) => {
    menu.replaceChildren(note('刪除中…'));
    try {
      await invoke('delete_conversation', { sessionId: conversation.sessionId });
      deletedIds.add(conversation.sessionId);
      hideDeletedRows();
      closeMenu();
    } catch (error) {
      menu.replaceChildren(note(`刪除失敗：${error}`), menuItem({ text: '關閉', onClick: closeMenu }));
    }
  };

  // 第二步：確認
  const confirmDelete = ({ menu, conversation }) =>
    menu.replaceChildren(
      note('確定要刪除這個對話？紀錄檔會移到資源回收筒，刪錯了可以從那裡還原。'),
      menuItem({ text: '🗑 刪除', isDanger: true, onClick: () => remove({ menu, conversation }) }),
      menuItem({ text: '取消', onClick: closeMenu }),
    );

  const openMenu = ({ conversation, x, y }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    menu.setAttribute('role', 'menu');
    const title = document.createElement('div');
    title.className = 'pa-menu-title';
    title.textContent = conversation.title ?? '';
    const isRunning = conversation.agentId !== undefined;
    menu.append(
      title,
      isRunning
        ? note('這個對話的 agent 還在跑，先關掉 agent 才能刪除。')
        : menuItem({ text: '🗑 刪除對話…', isDanger: true, onClick: () => confirmDelete({ menu, conversation }) }),
    );
    document.body.append(menu);
    menu.style.left = `${Math.min(x, window.innerWidth - menu.offsetWidth - 8)}px`;
    menu.style.top = `${Math.min(y, window.innerHeight - menu.offsetHeight - 8)}px`;
  };

  const onContextMenu = (event) => {
    const row = event.target instanceof Element ? event.target.closest(ROW) : null;
    const conversation = row && conversationOf(row);
    if (!conversation?.sessionId) return;
    event.preventDefault();
    openMenu({ conversation, x: event.clientX, y: event.clientY });
  };

  const onPointerDown = (event) => {
    if (event.target instanceof Element && event.target.closest(`#${MENU_ID}`)) return;
    closeMenu();
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener('contextmenu', onContextMenu);
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') closeMenu();
    });
    const isScheduled = { value: false };
    new MutationObserver(() => {
      if (isScheduled.value || deletedIds.size === 0) return;
      isScheduled.value = true;
      requestAnimationFrame(() => {
        isScheduled.value = false;
        hideDeletedRows();
      });
    }).observe(document.body, { subtree: true, childList: true });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
