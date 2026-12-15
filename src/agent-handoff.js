// 小程式開的 agent 頭像右鍵選單：取名字（原本右鍵的功能）＋「交接給…」。
// 交接：選接手的 agent → 交代要做什麼（可不填）→ 看過要送出的整段話 → 按「交接」才送。
// 整段話由 Rust 的 handoff::compose 組（desktop_ops.rs），跟 Claude Desktop 的 handoff_agent 工具同一份，兩個入口送出去的內容一樣。
// agent-status.js 的卡片右鍵遇到小程式開的 agent 會叫這裡的 window.__paAgentMenu。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const MENU_ID = 'pa-agent-menu';
  const EDGE_PX = 8;

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;

  const css = `
    #${MENU_ID} {
      position: fixed; z-index: 1000; min-width: 220px; max-width: 320px; max-height: 60vh; overflow: auto; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small);
    }
    #${MENU_ID} .pa-menu-title { padding: 2px 10px 6px; color: var(--color-text-muted, #ffffff80); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${MENU_ID} button {
      display: block; width: 100%; min-height: 28px; padding: 6px 10px; text-align: left; cursor: pointer; font: inherit;
      background: transparent; color: inherit; border: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${MENU_ID} button:hover:not(:disabled), #${MENU_ID} button:focus-visible { background: var(--color-panel-hover, #3a3a52); outline: none; }
    #${MENU_ID} button:disabled { cursor: default; color: var(--color-text-muted, #ffffff80); }
  `;

  const nameOf = (agentId) => app().agentNameOf?.(agentId) || app().titleOf?.(agentId) || `Agent ${agentId}`;
  const hasTerminal = (agentId) => app().terminalState().agentIds.includes(agentId);
  const isWaiting = (agentId) => (app().waitingAgents?.() ?? []).some((waiting) => waiting.agentId === agentId);

  const closeMenu = () => {
    document.getElementById(MENU_ID)?.remove();
    document.removeEventListener('pointerdown', onOutside, true);
    document.removeEventListener('keydown', onKey, true);
  };
  const onOutside = (event) => {
    if (!event.target.closest?.(`#${MENU_ID}`)) closeMenu();
  };
  const onKey = (event) => {
    if (event.key !== 'Escape') return;
    event.stopPropagation();
    closeMenu();
  };

  const menuItem = ({ text, title = '', isDisabled = false, onClick }) => {
    const button = Object.assign(document.createElement('button'), { type: 'button', textContent: text, title, disabled: isDisabled });
    button.addEventListener('click', () => {
      closeMenu();
      onClick();
    });
    return button;
  };

  const showMenu = ({ x, y, title, items }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    menu.setAttribute('role', 'menu');
    menu.append(Object.assign(document.createElement('div'), { className: 'pa-menu-title', textContent: title }), ...items);
    document.body.append(menu);
    menu.style.left = `${Math.max(EDGE_PX, Math.min(x, innerWidth - menu.offsetWidth - EDGE_PX))}px`;
    menu.style.top = `${Math.max(EDGE_PX, Math.min(y, innerHeight - menu.offsetHeight - EDGE_PX))}px`;
    document.addEventListener('pointerdown', onOutside, true);
    document.addEventListener('keydown', onKey, true);
    menu.querySelector('button:not(:disabled)')?.focus();
  };

  // 最近的交接／送字關係（誰交給誰），卡片徽章（card-badges.js）顯示「→ 去向」「← 來源」。
  // 三種情況會消失，任一個就算交接完：接手的 agent 做完了（開始跑之後又回到 waiting）、使用者點了接手那張卡片（看過了）、超過 LINK_TTL_MS。
  // 交接送出後 activateAgent 會自動切到接手的 agent，那不是點卡片，不算看過
  // 小程式裡的交接在這裡記；Claude Desktop 或其他 agent 經 MCP 送的，由 desktop_ops.rs 的 link_agents 呼叫 add。from 是 null＝不是小程式裡的 agent
  const LINK_TTL_MS = 10 * 60 * 1000;
  const MAX_LINKS = 50;
  const linkState = { links: [] };
  const addLink = ({ from, to }) => {
    linkState.links = [...linkState.links, { from, to, at: Date.now(), isReceiverRunning: false }].slice(-MAX_LINKS);
    return true;
  };
  // 接手的 agent 開始跑就記下來；跑完（回到 waiting）才算交接完。送出時它如果本來就在跑，這一條只能等點卡片或逾時
  const onAgentStatus = (message) => {
    if (message.type !== 'agentStatus') return;
    const agentId = Number(message.id);
    if (message.status === 'active' && linkState.links.some((link) => link.to === agentId && !link.isReceiverRunning)) {
      linkState.links = linkState.links.map((link) => (link.to === agentId ? { ...link, isReceiverRunning: true } : link));
    }
    if (message.status === 'waiting' && linkState.links.some((link) => link.to === agentId && link.isReceiverRunning)) {
      linkState.links = linkState.links.filter((link) => !(link.to === agentId && link.isReceiverRunning));
    }
  };
  // 點了接手那張頭像卡片（用「裡面有頭像畫布」認卡片，其他帶 agent id 的提示元素不算）
  const onCardPointerDown = (event) => {
    const card = event.target instanceof Element ? event.target.closest('[data-pa-agent-id]') : null;
    if (!card?.querySelector('canvas')) return;
    const agentId = Number(card.dataset.paAgentId);
    if (linkState.links.some((link) => link.to === agentId)) linkState.links = linkState.links.filter((link) => link.to !== agentId);
  };
  const linksOf = (agentId) => {
    const live = linkState.links.filter(({ at }) => Date.now() - at < LINK_TTL_MS);
    const unique = (ids) => [...new Set(ids)];
    return {
      outgoing: unique(live.filter(({ from }) => from === agentId).map(({ to }) => to)),
      incoming: unique(live.filter(({ to }) => to === agentId).map(({ from }) => from)),
    };
  };
  window.__paLinks = { add: addLink, of: linksOf };

  const handoff = async ({ from, to }) => {
    const [fromName, toName] = [nameOf(from), nameOf(to)];
    const note = await ui().ask({
      title: `把「${fromName}」的成果交給「${toName}」`,
      lines: ['要交代它做什麼？（可不填，就請它接手繼續做）'],
      placeholder: '例如：幫這個功能寫測試',
      okText: '下一步',
      isEmptyAllowed: true,
    });
    if (note === null) return;
    try {
      const text = await invoke('agent_handoff_preview', { from, fromName, note });
      const isConfirmed = await ui().confirm({ title: `確定交給「${toName}」嗎？下面這段會送進它的終端機：`, lines: [text], okText: '交接' });
      if (!isConfirmed) return;
      await invoke('agent_handoff_send', { to, text });
      addLink({ from, to });
      app().activateAgent?.(to);
    } catch (error) {
      ui().notice({ title: '交接沒有完成', lines: [String(error?.message ?? error)] });
    }
  };

  // 選另一個 agent 的選單：交接與連結對話（agent-link.js）共用，選好呼叫 onPick(對象 agent id)
  const pickTarget = ({ from, x, y, title, onPick, hintFor }) => {
    const targets = app().terminalState().agentIds.filter((agentId) => agentId !== from);
    const items = targets.length
      ? targets.map((to) =>
          menuItem({
            text: nameOf(to),
            title: isWaiting(to) ? '它正在等你回答，先處理完它的選單再選' : hintFor(to),
            isDisabled: isWaiting(to),
            onClick: () => onPick(to),
          }),
        )
      : [menuItem({ text: '沒有其他小程式開的 agent 可以選', isDisabled: true, onClick: () => {} })];
    showMenu({ x, y, title, items });
  };
  window.__paAgentPick = ({ from, x, y, title, onPick }) => pickTarget({ from, x, y, title, onPick, hintFor: (to) => `跟「${nameOf(to)}」連結` });

  const openTargets = ({ from, x, y }) =>
    pickTarget({ from, x, y, title: `「${nameOf(from)}」交接給…`, onPick: (to) => handoff({ from, to }), hintFor: (to) => `交給「${nameOf(to)}」接手` });

  // 「做完了」對話框上的「交給…」直接開選接手者的選單（card-callout.js 用）
  window.__paHandoffPick = ({ from, x, y }) => openTargets({ from, x, y });

  window.__paAgentMenu = ({ agentId, x, y, rename }) => {
    const canHandOff = hasTerminal(agentId);
    showMenu({
      x,
      y,
      title: nameOf(agentId),
      items: [
        menuItem({ text: '✏ 取名字', onClick: rename }),
        menuItem({
          text: '🤝 交接給…',
          title: canHandOff ? '把它終端機最後的輸出整理好，交給另一個 agent 接手' : '這個 agent 沒有終端機可以讀',
          isDisabled: !canHandOff,
          onClick: () => openTargets({ from: agentId, x, y }),
        }),
        // 開在獨立分支（worktree）的 agent 多了「合併回原分支」「丟棄」（worktree.js）
        ...(canHandOff ? (window.__paChatLink?.menuItemsFor(agentId, { x, y }) ?? []) : []).map(menuItem),
        ...(window.__paWorktree?.menuItemsFor(agentId) ?? []).map(menuItem),
      ],
    });
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    document.addEventListener('pointerdown', onCardPointerDown, true);
    app().onServerMessage(onAgentStatus);
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
