// 收件匣：上方工具列一顆按鈕，展開有四個分頁
// - 等你回答：哪些 agent 停在權限或提問選單、等了多久；點一下切到那個 agent
// - 全部 agent：每個 agent 的狀態（工作中、閒置、等你）、維持多久、最後一則回覆；agent 一多，找清單比在辦公室找小人快
//   最後一則回覆讀對話紀錄（agent_last_reply），只在打開這個分頁、或某個 agent 狀態變了（做完一輪）時才讀
// - LINE：手機 LINE 傳來、先收著還沒派的訊息（設定開了「先收件匣」才有；資料在 line.js）；每則選好要派給哪個 agent（或新開一個）再送出
// - Desktop 做了什麼：Claude Desktop 請求過的每個動作與結果（desktop-ops.js 的遙控紀錄）
// 沒事時只剩一個「☰」（全部 agent 一直看得到）；有人在等就多一個圓點和數字，等超過 5 分鐘數字變紅。
// 位置貼在 pixel-agents 原生「外觀」按鈕左邊（找不到就放右上角）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const BUTTON_ID = 'pa-inbox';
  const PANEL_ID = 'pa-inbox-panel';
  const STYLE_ID = 'pa-inbox-style';
  const REFRESH_MS = 1000;
  const LATE_MS = 5 * 60 * 1000;
  const GAP_PX = 8;
  const EDGE_PX = 12;
  const KIND_TEXT = { question: '在問你問題', permission: '在等你核准權限' };
  const STATUS_TEXT = { ...KIND_TEXT, working: '工作中', idle: '閒置' };
  // 最後一則回覆在清單裡最多顯示這麼多字（點進去看完整的）
  const REPLY_PREVIEW_CHARS = 140;
  const PLACE_TEXT = { app: '在小黑工作室', notify: '在系統通知', desktop: '在 Claude Desktop 對話裡', timeout: '沒人回應（逾時）' };

  const invoke = window.__TAURI_INTERNALS__?.invoke;
  const app = () => window.__pixelAgentsApp;
  const desktop = () => window.__paDesktop;
const lineItems = () => window.__paLine?.inboxItems?.() ?? [];

  const css = `
    #${BUTTON_ID} {
      /* 49：在跳出視窗的遮罩（z-index 50）底下，設定等視窗打開時不會浮在上面；仍高於終端機工具列（40） */
      position: fixed; z-index: 49; display: none; align-items: center; gap: 4px; height: 28px; min-width: 28px; padding: 0 8px; box-sizing: border-box;
      cursor: pointer; font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small); font-weight: 700;
      color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    #${BUTTON_ID} .pa-ib-dot { width: 10px; height: 10px; border-radius: 50%; background: #ffb020; }
    #${BUTTON_ID}[data-late="true"] .pa-ib-dot { background: #ff5a5a; }
    #${BUTTON_ID}[data-late="true"] .pa-ib-count { color: #ff8a8a; }
    #${BUTTON_ID}[data-waiting="0"] .pa-ib-dot, #${BUTTON_ID}[data-waiting="0"] .pa-ib-count { display: none; }
    #${BUTTON_ID} .pa-ib-all { font-weight: 400; }
    #${BUTTON_ID} .pa-ib-line { font-weight: 400; }
    #${BUTTON_ID}[data-line="0"] .pa-ib-line { display: none; }
    #${BUTTON_ID} .pa-ib-desk { display: none; font-weight: 400; opacity: .8; }
    #${BUTTON_ID}[data-has-log="true"] .pa-ib-desk { display: inline; }
    #${BUTTON_ID}[data-unseen="true"] .pa-ib-desk::after { content: ''; display: inline-block; width: 6px; height: 6px; margin-left: 2px; border-radius: 50%; background: var(--color-accent-bright, #8b7bff); vertical-align: top; }
    #${PANEL_ID} {
      position: fixed; z-index: 1500; width: min(480px, calc(100vw - 24px)); max-height: min(60vh, 480px); display: flex; flex-direction: column; box-sizing: border-box;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: var(--pa-font) !important; font-size: var(--pa-font-size);
    }
    #${PANEL_ID} * { font-family: var(--pa-font) !important; }
    #${PANEL_ID} .pa-ib-tabs { display: flex; gap: 4px; padding: 6px; border-bottom: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ib-tabs .pa-ui-button { flex: 1 1 auto; padding: 0 6px; white-space: nowrap; }
    #${PANEL_ID} .pa-ib-tabs .pa-ui-button[aria-selected="true"] { color: #fff; background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-ib-list { overflow: auto; padding: 4px 0; }
    #${PANEL_ID} .pa-ib-row { display: flex; flex-direction: column; gap: 2px; width: 100%; min-height: 28px; padding: 6px 12px; box-sizing: border-box; text-align: left; color: inherit; background: transparent; border: 0; }
    #${PANEL_ID} button.pa-ib-row { cursor: pointer; }
    #${PANEL_ID} button.pa-ib-row:hover, #${PANEL_ID} button.pa-ib-row:focus-visible { background: var(--color-panel-hover, #ffffff14); outline: none; }
    #${PANEL_ID} .pa-ib-line { display: flex; gap: 8px; align-items: baseline; justify-content: space-between; }
    #${PANEL_ID} .pa-ib-name { font-weight: 700; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-ib-meta { flex: none; font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-ib-meta[data-late="true"] { color: #ff8a8a; }
    #${PANEL_ID} .pa-ib-sub { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-ib-detail { font-size: var(--pa-font-size-small); white-space: pre-wrap; overflow-wrap: anywhere; color: var(--color-text-muted, #ffffffb0); max-height: 9.6em; overflow: auto; }
    #${PANEL_ID} .pa-ib-badge { flex: none; padding: 0 6px; font-size: 12px; color: #fff; background: #3a8a4a; }
    #${PANEL_ID} .pa-ib-badge[data-allowed="false"] { background: #8a3a3a; }
    #${PANEL_ID} .pa-ib-dispatch { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; margin-top: 4px; }
    #${PANEL_ID} .pa-ib-dispatch select { flex: 1; min-width: 0; min-height: 28px; box-sizing: border-box; color: inherit; background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ib-status { flex: none; padding: 0 6px; font-size: 12px; color: #fff; background: #4a4a6a; }
    #${PANEL_ID} .pa-ib-status[data-status="working"] { background: #3a6a9a; }
    #${PANEL_ID} .pa-ib-status[data-status="question"], #${PANEL_ID} .pa-ib-status[data-status="permission"] { background: #a8701a; }
    #${PANEL_ID} .pa-ib-reply { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffffb0); display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
    #${PANEL_ID}[data-tab="agents"] { width: min(520px, calc(100vw - 24px)); max-height: min(72vh, 640px); }
    #${PANEL_ID} .pa-ib-empty { padding: 14px 12px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID}[data-tab="line"] { width: min(900px, calc(100vw - 24px)); height: min(72vh, 600px); max-height: none; }
    #${PANEL_ID}[data-tab="line"] .pa-ib-list { flex: 1; min-height: 0; display: flex; flex-direction: column; padding: 0; overflow: hidden; }
    #${PANEL_ID} .pa-ib-split { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(180px, 280px) 1fr; }
    #${PANEL_ID} .pa-ib-pick { overflow: auto; padding: 4px 0; border-right: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ib-pick .pa-ib-row[aria-current="true"] { background: var(--color-accent, #5b4bd5); }
    #${PANEL_ID} .pa-ib-preview { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-ib-view { overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 12px; min-width: 0; }
    #${PANEL_ID} .pa-ib-full { white-space: pre-wrap; overflow-wrap: anywhere; line-height: 1.6; }
    #${PANEL_ID} .pa-ib-media { max-width: 100%; max-height: 46vh; object-fit: contain; align-self: flex-start; background: #0006; }
    #${PANEL_ID} .pa-ib-path { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff80); overflow-wrap: anywhere; user-select: text; }
    @media (max-width: 640px) {
      #${PANEL_ID} .pa-ib-split { grid-template-columns: 1fr; grid-template-rows: minmax(80px, 30%) 1fr; }
      #${PANEL_ID} .pa-ib-pick { border-right: 0; border-bottom: 1px solid var(--color-border, #4a4a6a); }
    }
  `;

  // 每個「agent＋等待種類」第一次看到的時間，算等了多久
  const firstSeen = new Map();
  const state = { tab: 'waiting', lastOpenedAt: 0, drawn: '', targets: new Map(), selectedLine: null, buttonKey: '' };
  // 全部 agent：每個 agent 目前狀態從什麼時候開始（算「維持多久」）、最後一則回覆（依 sessionId 存）與上次讀回覆時的狀態
  const statusSince = new Map();
  const replies = new Map();
  const repliedAtStatus = new Map();
  const NEW_AGENT = 'new';
  // LINE 傳來的圖片、影片：Rust 存成檔案，收進收件匣的文字是「[LINE 圖片] 路徑」；檔案由自訂協定 pa-line 提供（line/images.rs）
  const MEDIA_RE = /^\[LINE (圖片|影片)\] (.+)$/s;
  const MEDIA_BASE = /Windows/.test(navigator.userAgent) ? 'http://pa-line.localhost' : 'pa-line://localhost';
  const MEDIA_LABEL = { image: '🖼 圖片', video: '🎬 影片' };
  const mediaOf = (text) => {
    const found = MEDIA_RE.exec(text);
    if (!found) return null;
    return { kind: found[1] === '圖片' ? 'image' : 'video', path: found[2].trim(), file: found[2].trim().split(/[\\/]/).pop() };
  };

  const make = ({ tag = 'div', className = '', text = '' }) => Object.assign(document.createElement(tag), { className, textContent: text });

  const waitingNow = () => {
    const waiting = app()?.waitingAgents?.() ?? [];
    const now = Date.now();
    const keys = new Set(waiting.map(({ agentId, kind }) => `${agentId}:${kind}`));
    [...firstSeen.keys()].filter((key) => !keys.has(key)).forEach((key) => firstSeen.delete(key));
    return waiting
      .map((item) => {
        const key = `${item.agentId}:${item.kind}`;
        if (!firstSeen.has(key)) firstSeen.set(key, now);
        return { ...item, waitedMs: now - firstSeen.get(key) };
      })
      .sort((a, b) => b.waitedMs - a.waitedMs);
  };

  // 全部 agent 與狀態（agent-status.js 的 agentSummaries），加上這個狀態維持多久、資料夾、sessionId
  const agentsNow = () => {
    const now = Date.now();
    const agents = (app()?.agentSummaries?.() ?? []).map((agent) => {
      const previous = statusSince.get(agent.agentId);
      if (previous?.status !== agent.status) statusSince.set(agent.agentId, { status: agent.status, at: now });
      return { ...agent, since: statusSince.get(agent.agentId).at, folder: app().directoryNameOf?.(agent.agentId) ?? '', sessionId: app().sessionOf?.(agent.agentId) ?? null };
    });
    const ids = new Set(agents.map(({ agentId }) => agentId));
    [...statusSince.keys()].filter((agentId) => !ids.has(agentId)).forEach((agentId) => statusSince.delete(agentId));
    // 等你的排最前面，其次工作中，閒置的最後；同一組依名字
    const ORDER = { question: 0, permission: 0, working: 1, idle: 2 };
    return agents.sort((a, b) => ORDER[a.status] - ORDER[b.status] || a.name.localeCompare(b.name, 'zh-Hant'));
  };

  // 最後一則回覆只在「第一次看到」或「狀態變了」時重讀：回覆只會在 agent 做完一輪時改變
  const refreshReplies = (agents) =>
    agents
      .filter(({ sessionId, status }) => sessionId && repliedAtStatus.get(sessionId) !== status)
      .forEach(({ sessionId, status }) => {
        repliedAtStatus.set(sessionId, status);
        invoke?.('agent_last_reply', { sessionId }).then(
          (reply) => {
            if (replies.get(sessionId) === reply) return;
            replies.set(sessionId, reply);
            renderPanel({ isForced: true });
          },
          () => {},
        );
      });

  const durationText = (ms) => {
    const minutes = Math.floor(ms / 60000);
    if (minutes < 60) return `${minutes} 分鐘`;
    return `${Math.floor(minutes / 60)} 小時 ${minutes % 60} 分`;
  };
  const clockText = (at) => new Date(at).toLocaleTimeString('zh-TW', { hour: '2-digit', minute: '2-digit', hour12: false });

  // 「外觀」按鈕：找到就記住，還在畫面上就不必每秒掃一遍所有按鈕
  const anchor = { node: null };
  const anchorRect = () => {
    const isUsable = (node) => node?.isConnected && node.getBoundingClientRect().width > 0;
    if (!isUsable(anchor.node)) anchor.node = [...document.querySelectorAll('button')].find((node) => node.textContent.includes('外觀') && isUsable(node)) ?? null;
    return anchor.node?.getBoundingClientRect() ?? null;
  };

  // 位置沒變就不寫樣式（按鈕一直顯示，每秒都會跑到這裡）
  const placeButton = (button) => {
    const rect = anchorRect();
    const wanted = rect
      ? { top: `${rect.top + (rect.height - button.offsetHeight) / 2}px`, left: `${rect.left - button.offsetWidth - GAP_PX}px`, right: '' }
      : { top: `${EDGE_PX}px`, right: `${EDGE_PX}px`, left: '' };
    Object.entries(wanted).filter(([key, value]) => button.style[key] !== value).forEach(([key, value]) => (button.style[key] = value));
  };

  const placePanel = (panel) => {
    const rect = document.getElementById(BUTTON_ID).getBoundingClientRect();
    const left = Math.max(EDGE_PX, Math.min(rect.right - panel.offsetWidth, innerWidth - panel.offsetWidth - EDGE_PX));
    Object.assign(panel.style, { top: `${rect.bottom + 4}px`, left: `${left}px` });
  };

  const closePanel = () => {
    document.getElementById(PANEL_ID)?.remove();
    document.removeEventListener('pointerdown', onOutside, true);
    document.removeEventListener('keydown', onKey, true);
  };
  const onOutside = (event) => {
    if (event.target.closest?.(`#${PANEL_ID}, #${BUTTON_ID}`)) return;
    closePanel();
  };
  const onKey = (event) => {
    if (event.key !== 'Escape') return;
    event.stopPropagation();
    closePanel();
    document.getElementById(BUTTON_ID)?.focus();
  };

  const waitingRows = (waiting) => {
    if (!waiting.length) return [make({ className: 'pa-ib-empty', text: '現在沒有 agent 在等你。' })];
    return waiting.map(({ agentId, kind, name, waitedMs }) => {
      const row = make({ tag: 'button', className: 'pa-ib-row' });
      row.type = 'button';
      const line = make({ className: 'pa-ib-line' });
      const meta = make({ className: 'pa-ib-meta', text: waitedMs < 60000 ? '剛開始等' : `等了 ${durationText(waitedMs)}` });
      meta.dataset.late = String(waitedMs >= LATE_MS);
      line.append(make({ className: 'pa-ib-name', text: name || `Agent ${agentId}` }), meta);
      row.append(line, make({ className: 'pa-ib-sub', text: KIND_TEXT[kind] ?? '有問題等你回答' }));
      row.title = '切到這個 agent 回答';
      row.addEventListener('click', () => {
        closePanel();
        app()?.activateAgent?.(agentId);
      });
      return row;
    });
  };

  const agentRows = (agents) => {
    if (!agents.length) return [make({ className: 'pa-ib-empty', text: '辦公室裡還沒有 agent。' })];
    const now = Date.now();
    return agents.map(({ agentId, status, since, context, name, folder, isExternal, sessionId }) => {
      const row = make({ tag: 'button', className: 'pa-ib-row' });
      row.type = 'button';
      const line = make({ className: 'pa-ib-line' });
      const badge = make({ className: 'pa-ib-status', text: STATUS_TEXT[status] });
      badge.dataset.status = status;
      const elapsed = now - since;
      line.append(make({ className: 'pa-ib-name', text: `${name}${isExternal ? '　🔒 外部' : ''}` }), badge);
      const sub = [folder, elapsed < 60000 ? '剛剛' : durationText(elapsed), context != null ? `context ${context}%` : ''].filter(Boolean).join('　·　');
      const reply = sessionId ? replies.get(sessionId) : null;
      row.append(line, make({ className: 'pa-ib-sub', text: sub }), ...(reply ? [make({ className: 'pa-ib-reply', text: reply.replace(/\s+/g, ' ').slice(0, REPLY_PREVIEW_CHARS) })] : []));
      row.title = reply ? `最後一則回覆：\n${reply}` : isExternal ? '叫出它所在的視窗' : '切到這個 agent';
      row.addEventListener('click', () => {
        closePanel();
        if (isExternal) app()?.openExternalAgent?.(agentId);
        else app()?.activateAgent?.(agentId);
      });
      return row;
    });
  };

  const nameOf = (agentId) => app()?.agentNameOf?.(agentId) || app()?.titleOf?.(agentId) || `Agent ${agentId}`;
  const dispatchTargets = () => app()?.terminalState?.().agentIds ?? [];
  const isWaitingAgent = (agentId) => (app()?.waitingAgents?.() ?? []).some((waiting) => waiting.agentId === agentId);

  const dispatchControls = (item) => {
    const targets = dispatchTargets();
    const select = make({ tag: 'select' });
    select.setAttribute('aria-label', '派給哪個 agent');
    select.append(
      Object.assign(make({ tag: 'option', text: '＋ 新開一個 agent' }), { value: NEW_AGENT }),
      ...targets.map((agentId) => Object.assign(make({ tag: 'option', text: isWaitingAgent(agentId) ? `${nameOf(agentId)}（在等你回答）` : nameOf(agentId) }), { value: String(agentId), disabled: isWaitingAgent(agentId) })),
    );
    const remembered = state.targets.get(item.id);
    select.value = [NEW_AGENT, ...targets.map(String)].includes(remembered) ? remembered : NEW_AGENT;
    select.addEventListener('change', () => state.targets.set(item.id, select.value));
    const send = window.__paUi.button({
      text: '派送',
      isPrimary: true,
      onClick: async () => {
        const agentId = select.value === NEW_AGENT ? null : Number(select.value);
        await window.__paLine.dispatchItem({ item, agentId });
        renderPanel({ isForced: true });
      },
    });
    const remove = window.__paUi.button({
      text: '刪除',
      onClick: async () => {
        await window.__paLine.dismissItem(item);
        renderPanel({ isForced: true });
      },
    });
    const controls = make({ className: 'pa-ib-dispatch' });
    controls.append(select, send, remove);
    return controls;
  };

  // 圖片、影片只在選到那一則時才載入；檔案被清掉（超過 7 天）或讀不到就顯示說明
  const mediaNode = (media) => {
    const node = media.kind === 'image' ? make({ tag: 'img', className: 'pa-ib-media' }) : make({ tag: 'video', className: 'pa-ib-media' });
    if (media.kind === 'video') Object.assign(node, { controls: true, preload: 'metadata' });
    else node.alt = 'LINE 傳來的圖片';
    node.addEventListener('error', () => node.replaceWith(make({ className: 'pa-ib-empty', text: '讀不到這個檔案（LINE 的圖片與影片只保留 7 天）。' })), { once: true });
    node.src = `${MEDIA_BASE}/${encodeURIComponent(media.file)}`;
    return node;
  };

  const previewOf = (item) => {
    const media = mediaOf(item.text);
    return media ? MEDIA_LABEL[media.kind] : item.text.replace(/\s+/g, ' ');
  };

  const lineDetail = (item) => {
    const media = mediaOf(item.text);
    const view = make({ className: 'pa-ib-view' });
    view.append(make({ className: 'pa-ib-sub', text: clockText(item.receivedAt) }));
    if (media) view.append(mediaNode(media), make({ className: 'pa-ib-path', text: media.path }));
    else view.append(make({ className: 'pa-ib-full', text: item.text }));
    view.append(dispatchControls(item));
    return view;
  };

  const lineRows = (items) => {
    if (!items.length) return [make({ className: 'pa-ib-empty', text: '沒有等著派工的 LINE 訊息。（設定 → LINE 遙控 → 「收到訊息後」改成先收件匣，傳來的訊息才會放在這裡。）' })];
    // 新的在上面；選到的那則已經被派出或刪掉了，就改選最上面的
    const newestFirst = [...items].reverse();
    const selected = newestFirst.find(({ id }) => id === state.selectedLine) ?? newestFirst[0];
    const pick = make({ className: 'pa-ib-pick' });
    pick.append(
      ...newestFirst.map((item) => {
        const row = make({ tag: 'button', className: 'pa-ib-row' });
        row.type = 'button';
        row.setAttribute('aria-current', String(item.id === selected.id));
        row.append(make({ className: 'pa-ib-sub', text: clockText(item.receivedAt) }), make({ className: 'pa-ib-preview', text: previewOf(item) }));
        row.addEventListener('click', () => {
          state.selectedLine = item.id;
          renderPanel({ isForced: true });
        });
        return row;
      }),
    );
    const split = make({ className: 'pa-ib-split' });
    split.append(pick, lineDetail(selected));
    return [split];
  };

  const logRows = (entries) => {
    if (!entries.length) return [make({ className: 'pa-ib-empty', text: 'Claude Desktop 還沒有請求過任何動作。' })];
    // 只清畫面上的紀錄，不影響已經做過的動作
    const clearButton = window.__paUi.button({
      text: '清除紀錄',
      onClick: () => {
        desktop()?.clearLog?.();
        renderPanel({ isForced: true });
      },
    });
    clearButton.style.alignSelf = 'flex-end';
    const toolbar = make({ className: 'pa-ib-row' });
    toolbar.append(clearButton);
    const rows = entries.map(({ at, title, detail, isAllowed, place }) => {
      const row = make({ className: 'pa-ib-row' });
      const line = make({ className: 'pa-ib-line' });
      const badge = make({ className: 'pa-ib-badge', text: isAllowed ? '允許' : '拒絕' });
      badge.dataset.allowed = String(isAllowed);
      line.append(make({ className: 'pa-ib-name', text: title }), badge);
      row.append(line, make({ className: 'pa-ib-sub', text: `${clockText(at)}　${PLACE_TEXT[place] ?? ''}` }), make({ className: 'pa-ib-detail', text: detail }));
      return row;
    });
    return [toolbar, ...rows];
  };

  // 內容沒變就不重畫（每秒重畫會吃掉鍵盤焦點與滑鼠 hover）；「等了幾分鐘」以分鐘為單位變
  const signatureOf = ({ waiting, entries, items, agents }) =>
    JSON.stringify([state.tab, agents.map(({ agentId, status, since, context, name, folder }) => [agentId, status, Math.floor((Date.now() - since) / 60000), context, name, folder]), waiting.map(({ agentId, kind, name, waitedMs }) => [agentId, kind, name, Math.floor(waitedMs / 60000)]), entries.length, entries[0]?.at, items.map(({ id }) => id), state.tab === 'line' ? [state.selectedLine, dispatchTargets().map((agentId) => [agentId, nameOf(agentId), isWaitingAgent(agentId)])] : null]);

  const renderPanel = ({ isForced = false } = {}) => {
    const panel = document.getElementById(PANEL_ID);
    if (!panel) return;
    const waiting = waitingNow();
    const entries = desktop()?.entries?.() ?? [];
    const items = lineItems();
    // 「全部 agent」只在那個分頁才算（要讀辦公室狀態、可能讀對話紀錄）
    const agents = state.tab === 'agents' ? agentsNow() : [];
    if (state.tab === 'agents') refreshReplies(agents);
    if (state.tab === 'desktop') state.lastOpenedAt = Date.now();
    const signature = signatureOf({ waiting, entries, items, agents });
    if (!isForced && signature === state.drawn) return placePanel(panel);
    state.drawn = signature;
    const tabs = make({ className: 'pa-ib-tabs' });
    tabs.setAttribute('role', 'tablist');
    const tab = ({ id, text }) => {
      const node = window.__paUi.button({
        text,
        onClick: () => {
          state.tab = id;
          renderPanel({ isForced: true });
          document.querySelector(`#${PANEL_ID} [role="tab"][aria-selected="true"]`)?.focus();
        },
      });
      node.setAttribute('role', 'tab');
      node.setAttribute('aria-selected', String(state.tab === id));
      return node;
    };
    tabs.append(tab({ id: 'waiting', text: `等你回答（${waiting.length}）` }), tab({ id: 'agents', text: '全部 agent' }), tab({ id: 'line', text: `LINE（${items.length}）` }), tab({ id: 'desktop', text: `Desktop 做了什麼（${entries.length}）` }));
    const list = make({ className: 'pa-ib-list' });
    const ROWS = { waiting: () => waitingRows(waiting), agents: () => agentRows(agents), line: () => lineRows(items), desktop: () => logRows(entries) };
    list.append(...ROWS[state.tab]());
    const scroll = panel.querySelector('.pa-ib-list')?.scrollTop ?? 0;
    const pickScroll = panel.querySelector('.pa-ib-pick')?.scrollTop ?? 0;
    panel.dataset.tab = state.tab;
    panel.replaceChildren(tabs, list);
    list.scrollTop = scroll;
    const pick = panel.querySelector('.pa-ib-pick');
    if (pick) pick.scrollTop = pickScroll;
    placePanel(panel);
  };

  const openPanel = () => {
    if (document.getElementById(PANEL_ID)) return closePanel();
    const panel = make({});
    panel.id = PANEL_ID;
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-label', '收件匣');
    document.body.append(panel);
    // 有人在等就先看等待；其次是等派工的 LINE 訊息；都沒有就看全部 agent
    state.tab = waitingNow().length ? 'waiting' : lineItems().length ? 'line' : 'agents';
    renderPanel({ isForced: true });
    document.addEventListener('pointerdown', onOutside, true);
    document.addEventListener('keydown', onKey, true);
    panel.querySelector('button')?.focus();
  };

  const ensureButton = () => {
    const existing = document.getElementById(BUTTON_ID);
    if (existing) return existing;
    const button = make({ tag: 'button' });
    button.id = BUTTON_ID;
    button.type = 'button';
    button.append(make({ tag: 'span', className: 'pa-ib-all', text: '☰' }), make({ tag: 'span', className: 'pa-ib-dot' }), make({ tag: 'span', className: 'pa-ib-count' }), make({ tag: 'span', className: 'pa-ib-line' }), make({ tag: 'span', className: 'pa-ib-desk', text: '🛰' }));
    button.addEventListener('click', openPanel);
    document.body.append(button);
    return button;
  };

  const render = () => {
    const waiting = waitingNow();
    const entries = desktop()?.entries?.() ?? [];
    const button = ensureButton();
    const items = lineItems();
    // 一直顯示：「全部 agent」隨時都看得到
    if (button.style.display !== 'flex') button.style.display = 'flex';
    const hasUnseen = entries.some(({ at }) => at > state.lastOpenedAt);
    const title = ['收件匣與全部 agent', waiting.length ? `${waiting.length} 個 agent 在等你回答` : '', items.length ? `${items.length} 則 LINE 訊息等你派工` : '', entries.length ? `Claude Desktop 請求過 ${entries.length} 個動作${hasUnseen ? '（有新的）' : ''}` : ''].filter(Boolean).join('；');
    const look = { waiting: String(waiting.length), late: String(waiting.some(({ waitedMs }) => waitedMs >= LATE_MS)), hasLog: String(entries.length > 0), unseen: String(hasUnseen), line: String(items.length), title };
    // 內容沒變就不寫 DOM：改文字會觸發其他腳本的 MutationObserver，每秒寫一次就讓整個頁面一直忙
    const key = JSON.stringify(look);
    if (key !== state.buttonKey) {
      state.buttonKey = key;
      Object.assign(button.dataset, { waiting: look.waiting, late: look.late, hasLog: look.hasLog, unseen: look.unseen, line: look.line });
      button.querySelector('.pa-ib-line').textContent = items.length ? `📱${items.length}` : '';
      button.querySelector('.pa-ib-count').textContent = look.waiting;
      button.title = title;
      button.setAttribute('aria-label', `收件匣：${title}`);
    }
    placeButton(button);
    renderPanel();
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { id: STYLE_ID, textContent: css }));
    window.__paEvery(render, REFRESH_MS);
    desktop()?.onChange?.(render);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
