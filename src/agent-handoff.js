// agent 之間傳訊息：一個「傳訊息框」全部搞定——上面選對象、中間打要說的話、下面勾不勾「附上最後一則回覆」。
// - 不勾＝問一句／傳一段（只送你打的字）；勾了＝交接（把它最後的成果一起交過去，請對方接手）。Ctrl+Enter 送出
// - 要送進對方終端機的整段話預設收著，想看再展開（「看要送出的內容」）
// - 三個入口：把頭像拖到另一個頭像上、終端機上方的「➜ 傳給…」（終端機有選取文字會自動帶進來）、頭像右鍵「傳給…」
// 整段話由 Rust 組（desktop_ops.rs：交接用 handoff::compose、一句話用 handoff::envelope），跟 MCP 的 handoff_agent／send_to_agent 同一份。
// agent-status.js 的卡片右鍵遇到小程式開的 agent 會叫這裡的 window.__paAgentMenu。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const MENU_ID = 'pa-agent-menu';
  const COMPOSER_ID = 'pa-agent-composer';
  const SEND_PILL_ID = 'pa-send-pill';
  const PILLS_ID = 'pa-dock-pills';
  const GHOST_ID = 'pa-card-drag-ghost';
  const EDGE_PX = 8;
  // 上次有沒有勾「附上最後一則回覆」（只在這台電腦）
  const ATTACH_KEY = 'pixel-agents-app:handoff-attach';
  // 按住頭像移動超過這麼多才算拖（不然只是點一下）
  const DRAG_START_PX = 8;
  const PREVIEW_DELAY_MS = 300;
  const PILL_CHECK_MS = 1000;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）
  const PILL_IDLE_MS = 3000;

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
    #${COMPOSER_ID} { position: fixed; inset: 0; z-index: 2000; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${COMPOSER_ID}, #${COMPOSER_ID} * { font-family: var(--pa-font) !important; box-sizing: border-box; }
    #${COMPOSER_ID} .pa-cp-box {
      width: min(520px, calc(100vw - 32px)); max-height: calc(100vh - 32px); overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 14px 16px;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size);
    }
    #${COMPOSER_ID} h3 { margin: 0; font-size: var(--pa-font-size-title) !important; }
    #${COMPOSER_ID} .pa-cp-targets { display: flex; flex-wrap: wrap; gap: 6px; }
    #${COMPOSER_ID} .pa-cp-targets .pa-ui-button[aria-checked="true"] { color: #fff; background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); }
    #${COMPOSER_ID} textarea {
      width: 100%; min-height: 96px; padding: 8px 10px; resize: vertical; color: inherit; font-size: var(--pa-font-size) !important; line-height: 1.5;
      background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${COMPOSER_ID} textarea:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${COMPOSER_ID} label { display: flex; gap: 8px; align-items: center; cursor: pointer; }
    #${COMPOSER_ID} summary { cursor: pointer; font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffffb0); }
    #${COMPOSER_ID} pre { margin: 6px 0 0; padding: 8px 10px; max-height: 30vh; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--pa-font-size-small) !important; background: var(--color-bg-dark, #00000040); }
    #${COMPOSER_ID} .pa-cp-error { color: #ff8a8a; font-size: var(--pa-font-size-small); }
    #${COMPOSER_ID} .pa-cp-error:empty { display: none; }
    #${COMPOSER_ID} .pa-cp-actions { display: flex; gap: 8px; justify-content: flex-end; align-items: center; }
    #${COMPOSER_ID} .pa-cp-hint { margin-right: auto; font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff80); }
    #${SEND_PILL_ID} { height: 26px; padding: 0 10px; cursor: pointer; font: 13px system-ui, sans-serif; color: var(--color-text, #ffffffe6); opacity: .85; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${SEND_PILL_ID}:hover { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${GHOST_ID} {
      position: fixed; z-index: 2100; pointer-events: none; padding: 4px 10px; white-space: nowrap; font: 13px system-ui, sans-serif;
      color: #fff; background: var(--color-accent, #5b4bd5); border: 1px solid var(--color-accent-bright, #8b7bff); box-shadow: 2px 2px 0 #0008;
    }
    /* 拖頭像時：可以放的頭像描邊，指到的那個更亮 */
    body[data-pa-card-drag="true"] [data-pa-agent-id][data-pa-drop="can"] { outline: 2px dashed var(--color-accent-bright, #8b7bff); outline-offset: 2px; }
    body[data-pa-card-drag="true"] [data-pa-agent-id][data-pa-drop="over"] { outline: 3px solid #ffb020; outline-offset: 2px; }
    body[data-pa-card-drag="true"], body[data-pa-card-drag="true"] * { cursor: grabbing !important; }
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
    window.__paOfficeFun?.throwPlane({ from, to });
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

  // ---- 傳訊息框 ----

  const make = ({ tag = 'div', className = '', text = '' }) => Object.assign(document.createElement(tag), { className, textContent: text });
  const closeComposer = () => document.getElementById(COMPOSER_ID)?.remove();
  // 要送進對方終端機的整段話：附上回覆是交接，不附就只有你打的字（都由 Rust 組）
  const composeText = ({ from, body, isAttached }) =>
    isAttached ? invoke('agent_handoff_preview', { from, fromName: nameOf(from), note: body }) : invoke('agent_message_preview', { from, fromName: nameOf(from), body });

  // from：誰傳的；to：預先選好的對象（沒給就選第一個能收的）；text：預先帶進來的字（終端機選取的文字）
  const openComposer = ({ from, to = null, text = '' }) => {
    closeMenu();
    closeComposer();
    const targets = app().terminalState().agentIds.filter((agentId) => agentId !== from);
    if (!targets.length) return ui().notice({ title: '沒有可以傳的對象', lines: ['要先有另一個在工坊裡開的 agent。'] });
    const fromName = nameOf(from);
    const form = { to: targets.includes(to) && !isWaiting(to) ? to : (targets.find((agentId) => !isWaiting(agentId)) ?? null), isSending: false, previewTimer: null, previewWanted: 0 };

    const targetRow = make({ className: 'pa-cp-targets' });
    targetRow.setAttribute('role', 'radiogroup');
    targetRow.setAttribute('aria-label', '傳給誰');
    const targetButtons = targets.map((agentId) => {
      const button = ui().button({
        text: nameOf(agentId),
        title: isWaiting(agentId) ? '它正在等你回答，先處理完它的選單再傳' : `傳給「${nameOf(agentId)}」`,
        onClick: () => {
          form.to = agentId;
          refreshTargets();
          textarea.focus();
        },
      });
      button.setAttribute('role', 'radio');
      button.disabled = isWaiting(agentId);
      button.dataset.agentId = String(agentId);
      return button;
    });
    const refreshTargets = () => targetButtons.forEach((button) => button.setAttribute('aria-checked', String(Number(button.dataset.agentId) === form.to)));
    targetRow.append(...targetButtons);

    const textarea = make({ tag: 'textarea' });
    Object.assign(textarea, { value: text, placeholder: '要跟它說什麼？（勾了下面那項可以不填，就請它接手繼續做）' });
    textarea.setAttribute('aria-label', '要說的話');
    const attach = Object.assign(make({ tag: 'input' }), { type: 'checkbox' });
    // 帶了選取的文字進來＝要傳那一段，預設不附；其他照上次的選擇（第一次是附，跟原本的交接一樣）
    attach.checked = text ? false : localStorage.getItem(ATTACH_KEY) !== 'false';
    const attachLabel = make({ tag: 'label' });
    attachLabel.append(attach, make({ tag: 'span', text: `附上「${fromName}」最後一則回覆（交接：請對方讀完接手）` }));

    const preview = make({ tag: 'pre' });
    const details = make({ tag: 'details' });
    details.append(make({ tag: 'summary', text: '看要送出的內容' }), preview);
    const error = make({ className: 'pa-cp-error' });
    error.setAttribute('role', 'alert');
    // 展開著才算；打字很快時只顯示最後一次的結果
    const refreshPreview = async () => {
      if (!details.open) return;
      const wanted = ++form.previewWanted;
      const result = await composeText({ from, body: textarea.value, isAttached: attach.checked }).catch((reason) => `（${String(reason?.message ?? reason)}）`);
      if (wanted === form.previewWanted) preview.textContent = result;
    };
    const schedulePreview = () => {
      clearTimeout(form.previewTimer);
      form.previewTimer = setTimeout(refreshPreview, PREVIEW_DELAY_MS);
    };
    details.addEventListener('toggle', refreshPreview);
    textarea.addEventListener('input', schedulePreview);
    attach.addEventListener('change', refreshPreview);

    const send = async () => {
      if (form.isSending) return;
      if (form.to == null) return (error.textContent = '先選要傳給誰（正在等你回答的 agent 不能傳）。');
      if (!attach.checked && !textarea.value.trim()) return (error.textContent = '打一句要說的話，或勾選「附上最後一則回覆」。');
      form.isSending = true;
      sendButton.disabled = true;
      error.textContent = '';
      const { to } = form;
      const isAttached = attach.checked;
      try {
        await invoke('agent_handoff_send', { to, text: await composeText({ from, body: textarea.value, isAttached }) });
        addLink({ from, to });
        localStorage.setItem(ATTACH_KEY, String(isAttached));
        closeComposer();
        // 交接完去看接手的人；只是傳一句話就留在原地（卡片上的「→ 去向」徽章看得到傳給誰了）
        if (isAttached) app().activateAgent?.(to);
      } catch (reason) {
        error.textContent = `沒有送出：${ui().friendlyError?.(reason) ?? String(reason?.message ?? reason)}`;
        form.isSending = false;
        sendButton.disabled = false;
      }
    };
    const sendButton = ui().button({ text: '送出', isPrimary: true, onClick: send });
    const actions = make({ className: 'pa-cp-actions' });
    actions.append(make({ tag: 'span', className: 'pa-cp-hint', text: 'Ctrl+Enter 送出　Esc 取消' }), ui().button({ text: '取消', onClick: closeComposer }), sendButton);

    const box = make({ className: 'pa-cp-box' });
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    box.setAttribute('aria-label', `「${fromName}」傳訊息`);
    box.append(make({ tag: 'h3', text: `「${fromName}」傳給…` }), targetRow, textarea, attachLabel, details, error, actions);
    const overlay = make({});
    overlay.id = COMPOSER_ID;
    overlay.append(box);
    // 按鍵不要漏到後面的終端機與其他快捷鍵
    overlay.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') closeComposer();
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) send();
    });
    overlay.addEventListener('pointerdown', (event) => event.target === overlay && closeComposer());
    document.body.append(overlay);
    refreshTargets();
    textarea.focus();
  };

  // ---- 入口一：把頭像拖到另一個頭像上 ----

  const cardOf = (target) => {
    const card = target instanceof Element ? target.closest('[data-pa-agent-id]') : null;
    return card?.querySelector('canvas') ? card : null;
  };
  const drag = { from: null, startX: 0, startY: 0, isActive: false };
  const dropCards = () => [...document.querySelectorAll('[data-pa-agent-id]')].filter((card) => card.querySelector('canvas'));
  const endDrag = () => {
    Object.assign(drag, { from: null, isActive: false });
    document.getElementById(GHOST_ID)?.remove();
    delete document.body.dataset.paCardDrag;
    dropCards().forEach((card) => delete card.dataset.paDrop);
  };
  const canReceive = (agentId) => agentId !== drag.from && hasTerminal(agentId) && !isWaiting(agentId);
  const onDragDown = (event) => {
    const card = event.button === 0 ? cardOf(event.target) : null;
    const agentId = card ? Number(card.dataset.paAgentId) : null;
    if (agentId == null || !hasTerminal(agentId)) return;
    Object.assign(drag, { from: agentId, startX: event.clientX, startY: event.clientY, isActive: false });
  };
  const onDragMove = (event) => {
    if (drag.from == null) return;
    if (!drag.isActive) {
      if (Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < DRAG_START_PX) return;
      drag.isActive = true;
      document.body.dataset.paCardDrag = 'true';
      const ghost = make({ text: `${nameOf(drag.from)} ➜ 放到另一個頭像上傳訊息` });
      ghost.id = GHOST_ID;
      document.body.append(ghost);
    }
    const ghost = document.getElementById(GHOST_ID);
    Object.assign(ghost.style, { left: `${event.clientX + 12}px`, top: `${event.clientY + 12}px` });
    const over = cardOf(document.elementFromPoint(event.clientX, event.clientY));
    // 值沒變就不寫（滑鼠每動一下都會進來）
    dropCards().forEach((card) => {
      const state = !canReceive(Number(card.dataset.paAgentId)) ? undefined : card === over ? 'over' : 'can';
      if (card.dataset.paDrop === state) return;
      if (state) card.dataset.paDrop = state;
      else delete card.dataset.paDrop;
    });
  };
  const onDragUp = (event) => {
    if (drag.from == null) return;
    const { from, isActive } = drag;
    const over = isActive ? cardOf(document.elementFromPoint(event.clientX, event.clientY)) : null;
    const to = over ? Number(over.dataset.paAgentId) : null;
    endDrag();
    if (!isActive) return;
    // 放開後瀏覽器還會補一個 click（會切到那個 agent）：吃掉它。沒有補（放在空白處）就在這一輪結束時拿掉，免得吃到下一次真的點擊
    const swallow = (click) => {
      click.stopPropagation();
      click.preventDefault();
    };
    window.addEventListener('click', swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener('click', swallow, true), 0);
    if (to != null && to !== from && hasTerminal(to) && !isWaiting(to)) openComposer({ from, to });
  };

  // ---- 入口二：終端機上方的「➜ 傳給…」 ----

  const shownAgent = () => app().terminalState?.().shownAgentId ?? null;
  const selectedTerminalText = () => {
    const xterm = [...document.querySelectorAll('.xterm')].find((node) => node.getClientRects().length > 0);
    return (xterm && app().terminalOf?.(xterm)?.getSelection?.()) || '';
  };
  const placeSendPill = () => {
    const pills = document.getElementById(PILLS_ID);
    if (!pills) return;
    const agentId = shownAgent();
    const canSend = agentId != null && hasTerminal(agentId) && app().terminalState().agentIds.length > 1;
    let pill = document.getElementById(SEND_PILL_ID);
    if (!canSend) {
      if (pill && pill.style.display !== 'none') pill.style.display = 'none';
      return;
    }
    if (!pill) {
      pill = make({ tag: 'button', text: '➜ 傳給…' });
      Object.assign(pill, { id: SEND_PILL_ID, type: 'button', title: '傳訊息給另一個 agent：問一句、傳終端機裡選取的文字，或把成果交接過去' });
      // 按下去不要讓按鈕搶走焦點（終端機的選取才留得住）
      pill.addEventListener('mousedown', (event) => event.preventDefault());
      pill.addEventListener('click', () => openComposer({ from: shownAgent(), text: selectedTerminalText().trim() }));
    }
    if (pill.parentElement !== pills) pills.append(pill);
    if (pill.style.display !== '') pill.style.display = '';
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

  // 「做完了」對話框上的「交給…」直接開傳訊息框（card-callout.js 用）
  window.__paHandoffPick = ({ from }) => openComposer({ from });
  window.__paAgentMessage = { open: openComposer };

  // 壓縮對話：替你在那個 agent 的終端機送 /compact（不必先切過去）。只有工坊自己開的 Claude 送得進去；
  // 壓縮後前面的對話會換成摘要、回不去，所以先問一次
  const COMPACT_COMMAND = '/compact';
  const canCompact = (agentId) => agentId != null && hasTerminal(agentId) && Boolean(app().sessionOf?.(agentId));
  const compactAgent = async (agentId) => {
    const name = nameOf(agentId);
    const context = (app().agentSummaries?.() ?? []).find((summary) => summary.agentId === agentId)?.context;
    const isSure = await window.__paUi.confirm({
      title: `壓縮「${name}」的對話？`,
      lines: [context == null ? '會送出 /compact。' : `目前 context 用了 ${context}%，會送出 /compact。`, '前面的對話會換成一段摘要，之後沒辦法還原。'],
      okText: '壓縮',
    });
    if (!isSure) return;
    try {
      await invoke('agent_handoff_send', { to: agentId, text: COMPACT_COMMAND });
    } catch (error) {
      window.__paUi.notice({ title: '沒有送出 /compact', lines: [String(error?.message ?? error)] });
    }
  };
  window.__paCompact = { canRun: canCompact, run: compactAgent };

  window.__paAgentMenu = ({ agentId, x, y, rename }) => {
    const canHandOff = hasTerminal(agentId);
    showMenu({
      x,
      y,
      title: nameOf(agentId),
      items: [
        menuItem({ text: '✏ 取名字', onClick: rename }),
        menuItem({ text: '🎭 換造型…', title: '換這個 agent 在辦公室和卡片上的像素小人', onClick: () => window.__pixelAgents.getActions()?.pickLook(agentId) }),
        menuItem({
          text: '➜ 傳給…',
          title: canHandOff ? '傳訊息給另一個 agent：問一句，或把它最後的成果交接過去（也可以直接把頭像拖到另一個頭像上）' : '這個 agent 沒有終端機可以讀',
          isDisabled: !canHandOff,
          onClick: () => openComposer({ from: agentId }),
        }),
        ...(canCompact(agentId) ? [menuItem({ text: '🗜 壓縮對話（/compact）', title: 'context 快滿時用：把前面的對話換成摘要，騰出空間', onClick: () => compactAgent(agentId) })] : []),
        // 開在獨立分支（worktree）的 agent 多了「合併回原分支」「丟棄」（worktree.js）
        ...(canHandOff ? (window.__paChatLink?.menuItemsFor(agentId, { x, y }) ?? []) : []).map(menuItem),
        ...(window.__paWorktree?.menuItemsFor(agentId) ?? []).map(menuItem),
      ],
    });
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    document.addEventListener('pointerdown', onCardPointerDown, true);
    document.addEventListener('pointerdown', onDragDown, true);
    document.addEventListener('pointermove', onDragMove, true);
    document.addEventListener('pointerup', onDragUp, true);
    document.addEventListener('pointercancel', endDrag, true);
    window.__paOnUiChange({ task: placeSendPill, pollMs: PILL_CHECK_MS, idleMs: PILL_IDLE_MS });
    app().onServerMessage(onAgentStatus);
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
