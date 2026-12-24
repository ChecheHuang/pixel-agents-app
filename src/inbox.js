// 收件匣：上方工具列一顆按鈕，展開有五個分頁
// - 等你回答：哪些 agent 停在權限或提問選單、等了多久；點一下切到那個 agent
// - 全部 agent：每個 agent 的狀態（工作中、閒置、等你）、維持多久、最後一則回覆；agent 一多，找清單比在辦公室找小人快
//   最後一則回覆讀對話紀錄（agent_last_reply），只在打開這個分頁、或某個 agent 狀態變了（做完一輪）時才讀
// - LINE：手機 LINE 傳來、先收著還沒派的訊息（設定開了「先收件匣」才有；資料在 line.js）；每則選好要派給哪個 agent（或新開一個）再送出
// - 最近做了什麼：今天、昨天有動過的對話（包含已經關掉的），各附最後一則回覆的開頭；點一下回到那段對話（關掉的就接回來）
// - 用量：最近 7 天各專案、各對話的估算用量與佔比（Rust 的 activity_overview 讀對話紀錄裡的 token 數；估算，不是 Claude 實際扣的額度）
//   這兩個分頁共用一份資料，只在打開它們時才問 Rust，開著時每分鐘更新一次
// 測試：node --test src/inbox.test.js（純計算在最前面，Node 裡只匯出它們）
// 沒事時只剩一個「☰」（全部 agent 一直看得到）；有人在等就多一個圓點和數字，等超過 5 分鐘數字變紅。
// 位置貼在 pixel-agents 原生「外觀」按鈕左邊（找不到就放右上角）。
(() => {
  // ---- 純計算 ----
  const DAY_MS = 24 * 60 * 60 * 1000;
  const folderOfPath = (path) => (path ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '';
  const tokensText = (tokens) => {
    if (tokens >= 1e6) return `${(tokens / 1e6).toFixed(1)}M`;
    if (tokens >= 1e3) return `${Math.round(tokens / 1e3)}K`;
    return String(tokens);
  };
  const percentText = (share) => (share > 0 && share < 0.01 ? '<1%' : `${Math.round(share * 100)}%`);
  // 用量：依專案（labelOf 給的名字）分組，專案與專案裡的對話都由多到少；沒有用量的不列。share 是佔全部的比例
  const usageGroups = ({ sessions, labelOf }) => {
    const used = sessions.filter(({ tokens }) => tokens > 0);
    const total = used.reduce((sum, { tokens }) => sum + tokens, 0);
    const byLabel = used.reduce((groups, session) => {
      const label = labelOf(session);
      return groups.set(label, [...(groups.get(label) ?? []), session]);
    }, new Map());
    return [...byLabel]
      .map(([label, members]) => {
        const tokens = members.reduce((sum, member) => sum + member.tokens, 0);
        return { label, tokens, share: tokens / total, sessions: [...members].sort((a, b) => b.tokens - a.tokens).map((member) => ({ ...member, share: member.tokens / total })) };
      })
      .sort((a, b) => b.tokens - a.tokens);
  };
  // 最近做了什麼：今天與昨天（依這台電腦的時區）有動過的對話，新的在前；沒有的那天不列
  const recentDays = ({ sessions, now }) => {
    const today = new Date(now).setHours(0, 0, 0, 0);
    const yesterday = new Date(today - DAY_MS / 2).setHours(0, 0, 0, 0);
    const newestFirst = [...sessions].sort((a, b) => b.lastActiveMs - a.lastActiveMs);
    return [
      { heading: '今天', sessions: newestFirst.filter(({ lastActiveMs }) => lastActiveMs >= today) },
      { heading: '昨天', sessions: newestFirst.filter(({ lastActiveMs }) => lastActiveMs >= yesterday && lastActiveMs < today) },
    ].filter((day) => day.sessions.length);
  };
  if (typeof module === 'object' && module.exports) {
    module.exports = { folderOfPath, tokensText, percentText, usageGroups, recentDays };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;

  const BUTTON_ID = 'pa-inbox';
  const PANEL_ID = 'pa-inbox-panel';
  const STYLE_ID = 'pa-inbox-style';
  const REFRESH_MS = 1000;
  const LATE_MS = 5 * 60 * 1000;
  const EDGE_PX = 12;
  const KIND_TEXT = { question: '在問你問題', permission: '在等你核准權限' };
  const STATUS_TEXT = { ...KIND_TEXT, limited: '等額度重置', working: '工作中', idle: '閒置' };
  // 最後一則回覆在清單裡最多顯示這麼多字（點進去看完整的）
  const REPLY_PREVIEW_CHARS = 140;
  // 「最近做了什麼」「用量」的資料超過這麼久才重問（Rust 那邊沒變的檔不重讀，但還是要列一次資料夾）
  const ACTIVITY_STALE_MS = 60_000;
  const ACTIVITY_TABS = ['recent', 'usage'];

  const invoke = window.__TAURI_INTERNALS__?.invoke;
  const app = () => window.__pixelAgentsApp;
const lineItems = () => window.__paLine?.inboxItems?.() ?? [];

  const css = `
    #${BUTTON_ID} {
      /* 49：在跳出視窗的遮罩（z-index 50）底下，設定等視窗打開時不會浮在上面；仍高於終端機工具列（40） */
      display: none; align-items: center; gap: 4px; height: 28px; min-width: 28px; padding: 0 8px; box-sizing: border-box;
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
    #${PANEL_ID} .pa-ib-dispatch { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; margin-top: 4px; }
    #${PANEL_ID} .pa-ib-dispatch select { flex: 1; min-width: 0; min-height: 28px; box-sizing: border-box; color: inherit; background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ib-status { flex: none; padding: 0 6px; font-size: 12px; color: #fff; background: #4a4a6a; }
    #${PANEL_ID} .pa-ib-status[data-status="working"] { background: #3a6a9a; }
    #${PANEL_ID} .pa-ib-status[data-status="question"], #${PANEL_ID} .pa-ib-status[data-status="permission"], #${PANEL_ID} .pa-ib-status[data-status="limited"] { background: #a8701a; }
    #${PANEL_ID} .pa-ib-reply { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffffb0); display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
    #${PANEL_ID}[data-tab="agents"], #${PANEL_ID}[data-tab="recent"], #${PANEL_ID}[data-tab="usage"] { width: min(520px, calc(100vw - 24px)); max-height: min(72vh, 640px); }
    #${PANEL_ID} .pa-ib-heading { padding: 8px 12px 2px; font-size: var(--pa-font-size-small); font-weight: 700; color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-ib-note { padding: 6px 12px 2px; font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-ib-bar { height: 4px; background: #ffffff14; }
    #${PANEL_ID} .pa-ib-bar > i { display: block; height: 100%; background: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-ib-row[data-level="project"] .pa-ib-bar > i { background: #ffb020; }
    #${PANEL_ID} .pa-ib-row[data-level="session"] { padding-left: 24px; }
    #${PANEL_ID} .pa-ib-row[data-level="session"] .pa-ib-name { font-weight: 400; }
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
  const state = { tab: 'waiting', drawn: '', targets: new Map(), selectedLine: null, buttonKey: '', activity: { sessions: null, isLoading: false, loadedAt: 0, error: '' } };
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
      return { ...agent, since: statusSince.get(agent.agentId).at, folder: app().folderLabelOf?.(agent.agentId) ?? '', sessionId: app().sessionOf?.(agent.agentId) ?? null };
    });
    const ids = new Set(agents.map(({ agentId }) => agentId));
    [...statusSince.keys()].filter((agentId) => !ids.has(agentId)).forEach((agentId) => statusSince.delete(agentId));
    // 等你的排最前面，其次工作中，閒置的最後；同一組依名字
    const ORDER = { question: 0, permission: 0, limited: 1, working: 2, idle: 3 };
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

  // ---- 最近做了什麼、用量：共用 activity_overview 的資料 ----

  // 同時只問一次；問完（成功或失敗）重畫
  const loadActivity = async () => {
    const { activity } = state;
    if (!invoke || activity.isLoading || Date.now() - activity.loadedAt < ACTIVITY_STALE_MS) return;
    activity.isLoading = true;
    try {
      Object.assign(activity, { sessions: await invoke('activity_overview'), error: '' });
    } catch (error) {
      activity.error = String(error?.message ?? error);
    }
    Object.assign(activity, { isLoading: false, loadedAt: Date.now() });
    renderPanel({ isForced: true });
  };
  // 還沒有資料可畫時的說明；有資料回 null
  const activityNotice = () => {
    const { sessions, error } = state.activity;
    if (error && !sessions) return [make({ className: 'pa-ib-empty', text: `讀不到對話紀錄：${error}` })];
    return sessions ? null : [make({ className: 'pa-ib-empty', text: '正在讀對話紀錄…' })];
  };
  const projectLabelOf = ({ cwd }) => {
    if (!cwd) return '（不知道資料夾）';
    if (window.__paIsChatFolder?.(cwd)) return '💬 對話';
    return app()?.directoryLabelOf?.(cwd) ?? folderOfPath(cwd);
  };
  const titleOfSession = ({ title, sessionId }) => title || `（沒有標題）${sessionId.slice(0, 8)}`;
  // 現在開著的對話：sessionId → agent
  const openAgents = () => new Map((app()?.agentSummaries?.() ?? []).map((agent) => [app().sessionOf?.(agent.agentId), agent]).filter(([sessionId]) => sessionId));
  // 回到那段對話：開著就切過去（外部的叫出它的視窗），關掉了就接回來
  const openSession = ({ session, agent }) => {
    closePanel();
    if (agent) return agent.isExternal ? app()?.openExternalAgent?.(agent.agentId) : app()?.activateAgent?.(agent.agentId);
    if (!session.cwd) return window.__paUi.notice({ title: '接不回這段對話', lines: ['紀錄裡沒有它的資料夾。'] });
    try {
      window.__paResumeConversation({ sessionId: session.sessionId, directory: session.cwd });
    } catch (error) {
      window.__paUi.notice({ title: '接不回這段對話', lines: [String(error?.message ?? error)] });
    }
  };
  const sessionRow = ({ session, agent, meta, extra = [] }) => {
    const row = make({ tag: 'button', className: 'pa-ib-row' });
    row.type = 'button';
    const line = make({ className: 'pa-ib-line' });
    line.append(make({ className: 'pa-ib-name', text: titleOfSession(session) }), make({ className: 'pa-ib-meta', text: meta }));
    row.append(line, ...extra);
    row.title = [agent ? `開著（${agent.name}）：點一下切過去` : '已經關掉：點一下接回這段對話', session.lastReply ? `最後一則回覆：\n${session.lastReply}` : ''].filter(Boolean).join('\n\n');
    row.addEventListener('click', () => openSession({ session, agent }));
    return row;
  };

  const recentRows = () => {
    const notice = activityNotice();
    if (notice) return notice;
    // 開了就關、什麼都沒說的對話不列
    const days = recentDays({ sessions: state.activity.sessions.filter(({ title, lastReply }) => title || lastReply), now: Date.now() });
    if (!days.length) return [make({ className: 'pa-ib-empty', text: '今天和昨天都沒有動過的對話。' })];
    const agents = openAgents();
    return days.flatMap(({ heading, sessions }) => [
      make({ className: 'pa-ib-heading', text: `${heading}（${sessions.length}）` }),
      ...sessions.map((session) => {
        const agent = agents.get(session.sessionId);
        const sub = [projectLabelOf(session), agent ? `開著：${agent.name}` : ''].filter(Boolean).join('　·　');
        const reply = session.lastReply ? [make({ className: 'pa-ib-reply', text: session.lastReply.replace(/\s+/g, ' ').slice(0, REPLY_PREVIEW_CHARS) })] : [];
        return sessionRow({ session, agent, meta: clockText(session.lastActiveMs), extra: [make({ className: 'pa-ib-sub', text: sub }), ...reply] });
      }),
    ]);
  };

  const barOf = (share) => {
    const bar = make({ className: 'pa-ib-bar' });
    const fill = make({ tag: 'i' });
    fill.style.width = `${Math.max(1, Math.round(share * 100))}%`;
    bar.append(fill);
    return bar;
  };
  const usageRows = () => {
    const notice = activityNotice();
    if (notice) return notice;
    const groups = usageGroups({ sessions: state.activity.sessions, labelOf: projectLabelOf });
    if (!groups.length) return [make({ className: 'pa-ib-empty', text: '最近 7 天沒有用量紀錄。' })];
    const agents = openAgents();
    const usageText = ({ share, tokens }) => `${percentText(share)}　${tokensText(tokens)}`;
    return [
      make({ className: 'pa-ib-note', text: '最近 7 天，依對話紀錄的 token 數估算（輸出、快取依價格比例加權）。只用來比誰用得多，不等於 Claude 實際扣的額度。' }),
      ...groups.flatMap((group) => {
        const project = make({ className: 'pa-ib-row' });
        project.dataset.level = 'project';
        const line = make({ className: 'pa-ib-line' });
        line.append(make({ className: 'pa-ib-name', text: `${group.label}（${group.sessions.length}）` }), make({ className: 'pa-ib-meta', text: usageText(group) }));
        project.append(line, barOf(group.share));
        return [
          project,
          ...group.sessions.map((session) => {
            const row = sessionRow({ session, agent: agents.get(session.sessionId), meta: usageText(session), extra: [barOf(session.share)] });
            row.dataset.level = 'session';
            return row;
          }),
        ];
      }),
    ];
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

  // 內容沒變就不重畫（每秒重畫會吃掉鍵盤焦點與滑鼠 hover）；「等了幾分鐘」以分鐘為單位變
  const signatureOf = ({ waiting, items, agents }) =>
    JSON.stringify([state.tab, agents.map(({ agentId, status, since, context, name, folder }) => [agentId, status, Math.floor((Date.now() - since) / 60000), context, name, folder]), waiting.map(({ agentId, kind, name, waitedMs }) => [agentId, kind, name, Math.floor(waitedMs / 60000)]), items.map(({ id }) => id), ACTIVITY_TABS.includes(state.tab) ? [state.activity.loadedAt, [...openAgents()].map(([sessionId, { name }]) => [sessionId, name])] : null, state.tab === 'line' ? [state.selectedLine, dispatchTargets().map((agentId) => [agentId, nameOf(agentId), isWaitingAgent(agentId)])] : null]);

  const renderPanel = ({ isForced = false } = {}) => {
    const panel = document.getElementById(PANEL_ID);
    if (!panel) return;
    const waiting = waitingNow();
    const items = lineItems();
    // 「全部 agent」只在那個分頁才算（要讀辦公室狀態、可能讀對話紀錄）
    const agents = state.tab === 'agents' ? agentsNow() : [];
    if (state.tab === 'agents') refreshReplies(agents);
    if (ACTIVITY_TABS.includes(state.tab)) loadActivity();
    const signature = signatureOf({ waiting, items, agents });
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
    tabs.append(tab({ id: 'waiting', text: `等你回答（${waiting.length}）` }), tab({ id: 'agents', text: '全部 agent' }), tab({ id: 'line', text: `LINE（${items.length}）` }), tab({ id: 'recent', text: '最近做了什麼' }), tab({ id: 'usage', text: '用量' }));
    const list = make({ className: 'pa-ib-list' });
    const ROWS = { waiting: () => waitingRows(waiting), agents: () => agentRows(agents), line: () => lineRows(items), recent: recentRows, usage: usageRows };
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
    button.append(make({ tag: 'span', className: 'pa-ib-all', text: '☰' }), make({ tag: 'span', className: 'pa-ib-dot' }), make({ tag: 'span', className: 'pa-ib-count' }), make({ tag: 'span', className: 'pa-ib-line' }));
    button.addEventListener('click', openPanel);
    // 右上角那排的最右邊（緊貼外觀按鈕左邊），排法見 ui-kit.js 的 __paTopbar
    window.__paTopbar.add({ button, order: 3, label: '收件匣' });
    return button;
  };

  const render = () => {
    const waiting = waitingNow();
    const button = ensureButton();
    const items = lineItems();
    // 一直顯示：「全部 agent」隨時都看得到
    if (button.style.display !== 'flex') button.style.display = 'flex';
    const title = ['收件匣與全部 agent', waiting.length ? `${waiting.length} 個 agent 在等你回答` : '', items.length ? `${items.length} 則 LINE 訊息等你派工` : ''].filter(Boolean).join('；');
    const look = { waiting: String(waiting.length), late: String(waiting.some(({ waitedMs }) => waitedMs >= LATE_MS)), line: String(items.length), title };
    // 內容沒變就不寫 DOM：改文字會觸發其他腳本的 MutationObserver，每秒寫一次就讓整個頁面一直忙
    const key = JSON.stringify(look);
    if (key !== state.buttonKey) {
      state.buttonKey = key;
      Object.assign(button.dataset, { waiting: look.waiting, late: look.late, line: look.line });
      button.querySelector('.pa-ib-line').textContent = items.length ? `📱${items.length}` : '';
      button.querySelector('.pa-ib-count').textContent = look.waiting;
      button.title = title;
      button.setAttribute('aria-label', `收件匣：${title}`);
    }
    renderPanel();
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { id: STYLE_ID, textContent: css }));
    window.__paEvery(render, REFRESH_MS);
    // 先畫一次，不等第一秒：不然剛開啟時右上角少一顆
    render();
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
