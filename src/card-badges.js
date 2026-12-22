// 左邊頭像卡片右上角的小徽章：
// - 📄 n：這個 session 有 n 個 HTML 頁面，但工作區現在沒開在「頁面」上（點卡片切過去就看得到）
// - 🌐：這個 session 的瀏覽器分頁正被 Claude 操作中（最後一次操作後幾秒內會閃）
// - 🔒 VS Code／終端機／背景…：外部 agent 是用什麼開的（claude_sessions.rs 的 external_hosts 查，幾秒更新一次）
// 資料都來自別的模組：頁面數量與這個 session 的瀏覽器分頁組來自 page-view.js 的 __paWorkspace.summaryOf，瀏覽器使用中由 Rust 呼叫 __paBrowserBusy。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const BADGES_CLASS = 'pa-card-badges';
  const BUSY_MS = 4000;
  const REFRESH_MS = 700;
  const IDLE_MS = 2500;

  const app = () => window.__pixelAgentsApp;
  // 瀏覽器 id（也是它的角色 id）→ 最後一次被 Claude 操作的時間
  const busyAt = new Map();
  window.__paBrowserBusy = (id) => busyAt.set(Number(id), Date.now());
  const isBusy = (browserId) => browserId != null && Date.now() - (busyAt.get(browserId) ?? 0) < BUSY_MS;

  // 外部 agent 是用什麼開的：agentId → { short, full }。查一次要掃程序與視窗，所以隔幾秒才查、同時只查一次
  const HOSTS_MS = 5000;
  const hosts = { byAgent: new Map(), last: 0, isLoading: false };
  // claimedSessions：畫面上所有 agent 的 session，Rust 用它避免把別的 agent 的 Claude 對給已經結束的外部 agent
  const refreshHosts = async ({ externalIds, claimedSessions }) => {
    if (hosts.isLoading || externalIds.length === 0 || Date.now() - hosts.last < HOSTS_MS) return;
    const invoke = window.__TAURI_INTERNALS__?.invoke;
    if (!invoke) return;
    hosts.isLoading = true;
    hosts.last = Date.now();
    try {
      const agents = externalIds.map((agentId) => ({ agentId, session: app().sessionOf?.(agentId) ?? null, folder: app().directoryNameOf?.(agentId) ?? null }));
      const found = await invoke('external_hosts', { agents, claimed: claimedSessions });
      hosts.byAgent = new Map(Object.entries(found ?? {}).map(([agentId, host]) => [Number(agentId), host]));
    } catch (error) {
      console.warn('查不到外部 agent 是用什麼開的', error);
    } finally {
      hosts.isLoading = false;
    }
  };

  const STYLE = `
    .pa-card { position: relative; }
    .${BADGES_CLASS} { position: absolute; top: 2px; right: 2px; max-width: calc(100% - 4px); display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 2px; pointer-events: none; z-index: 5; }
    .${BADGES_CLASS} span {
      font-size: 11px; line-height: 14px; padding: 0 3px; min-width: 14px; text-align: center; box-sizing: border-box;
      background: var(--color-accent, #5a8cff); color: #fff; border: 1px solid var(--color-border, #4a4a6a);
    }
    .${BADGES_CLASS} .pa-badge-busy { animation: pa-badge-pulse 1s ease-in-out infinite; background: var(--color-status-active, #3fb950); }
    @keyframes pa-badge-pulse { 50% { opacity: .35; } }
    .${BADGES_CLASS} .pa-badge-link { background: #2d4f7a; border-color: #6fa0e0; color: #d6e8ff; white-space: nowrap; }
    .${BADGES_CLASS} .pa-badge-external { background: #7a5200; border-color: #e0a030; color: #ffe2a8; }
    /* 外部 agent 的卡片：虛線框＋頭像變淡，跟可以進去的區分開 */
    [data-pa-agent-id][data-pa-external="true"] { outline: 1px dashed #e0a030; outline-offset: -1px; }
    [data-pa-agent-id][data-pa-external="true"] canvas { opacity: .55; }
    /* 已經關掉的外部 agent：卡片先藏起來，不用等 external-agents.js 的自動清（要連續兩次確認，最久一分鐘）。
       只是藏，不是拿掉：萬一是剛啟動被誤判，下一次查到還活著就會再出現 */
    [data-pa-agent-id][data-pa-ended="true"] { display: none !important; }
  `;

  // 這張卡片要顯示哪些徽章（純計算，不碰畫面）
  // 辦公室裡小人的名牌（agent-status.js）也用同一份：{ short, full } 或 null
  app().externalHostOf = (agentId) => hosts.byAgent.get(agentId) ?? null;

  // 最近的交接關係（agent-handoff.js 的 __paLinks）：「← 來源」「→ 去向」，各最多顯示 2 個，名字太長截短
  // 左邊的卡片只有 75px 寬：名字最多 4 個字；沒取名的（預設叫 Agent N）只寫 #N，不然截斷後看不出是誰
  const LINK_NAME_CHARS = 4;
  const MAX_LINK_BADGES = 2;
  const linkName = (id) => (id == null ? 'Desktop' : app().agentNameOf?.(id) || app().titleOf?.(id) || `Agent ${id}`);
  const linkLabel = (id) => (id == null ? 'Desktop' : app().agentNameOf?.(id) || app().titleOf?.(id) ? [...linkName(id)].slice(0, LINK_NAME_CHARS).join('') : `#${id}`);
  const linkBadges = ({ links }) => {
    const badge = ({ arrow, id, verb }) => ({
      text: `${arrow}${linkLabel(id)}`,
      title: `${linkName(id)} ${verb}（接手的做完、或你點過它的卡片就消失，最久 10 分鐘）`,
      className: 'pa-badge-link',
    });
    return [
      ...links.incoming.slice(0, MAX_LINK_BADGES).map((id) => badge({ arrow: '←', id, verb: '交給它的' })),
      ...links.outgoing.slice(0, MAX_LINK_BADGES).map((id) => badge({ arrow: '→', id, verb: '是它交出去給的' })),
    ];
  };

  // 連結對話中（agent-link.js）：「⇄ 對象」，連結著就一直顯示
  const peerBadges = ({ peer }) =>
    peer === null ? [] : [{ text: `⇄${linkLabel(peer)}`, title: `跟 ${linkName(peer)} 連結對話中：每一輪的回覆自動轉給對方（卡片右鍵可取消）`, className: 'pa-badge-link' }];

  const badgesFor = ({ agentId, summary, isBrowserBusy, isExternal, host, links, peer }) => {
    // 外部 agent：在小程式外面開的，這裡進不去它的終端機；寫出是用什麼開的（還沒查到先寫「外部」）
    const external = isExternal
      ? [{ text: `🔒 ${host?.short ?? '外部'}`, title: host?.full ?? '這個 agent 是在小程式外面開的（例如 VS Code、其他終端機），這裡進不去它的終端機', className: 'pa-badge-external' }]
      : [];
    const pages = summary && summary.pages > 0 && !(summary.isOpen && summary.mode === 'pages') ? [{ text: `📄${summary.pages}`, title: `有 ${summary.pages} 個頁面（點這個 session 看）` }] : [];
    const browser = isBrowserBusy ? [{ text: '🌐', title: '瀏覽器使用中', className: 'pa-badge-busy' }] : [];
    return [...external, ...pages, ...browser, ...peerBadges({ peer }), ...linkBadges({ links })];
  };

  const render = () => {
    const workspace = window.__paWorkspace;
    if (!app()) return;
    const cards = [...document.querySelectorAll('[data-pa-agent-id]')].filter((el) => el.querySelector('canvas'));
    const cardAgentIds = [...new Set(cards.map((card) => Number(card.dataset.paAgentId)))];
    refreshHosts({
      externalIds: cardAgentIds.filter((agentId) => app().isExternalAgent?.(agentId)),
      claimedSessions: cardAgentIds.flatMap((agentId) => app().sessionOf?.(agentId) ?? []),
    });
    // 頭像卡片：辦公室畫面時在右上角、有終端機時在左邊那一欄，兩種都要（用「裡面有頭像畫布」認卡片，其他帶 agent id 的提示元素不算）
    cards.forEach((card) => {
      const agentId = Number(card.dataset.paAgentId);
      const summary = workspace?.summaryOf?.(agentId) ?? null;
      const boundBrowser = summary?.boundBrowser ?? null;
      // 這個 session 的瀏覽器分頁組正被 Claude 操作（__paBrowserBusy 給的是組編號）
      const isBrowserBusy = isBusy(boundBrowser);
      const isExternal = Boolean(app().isExternalAgent?.(agentId));
      if (card.dataset.paExternal !== String(isExternal)) card.dataset.paExternal = String(isExternal);
      const isEnded = isExternal && Boolean(hosts.byAgent.get(agentId)?.isEnded);
      if ((card.dataset.paEnded === 'true') !== isEnded) {
        if (isEnded) card.dataset.paEnded = 'true';
        else delete card.dataset.paEnded;
      }
      const links = window.__paLinks?.of(agentId) ?? { incoming: [], outgoing: [] };
      const peer = window.__paChatLink?.peerOf(agentId) ?? null;
      const badges = badgesFor({ agentId, summary, isBrowserBusy, isExternal, host: hosts.byAgent.get(agentId), links, peer });
      const key = JSON.stringify(badges);
      let holder = card.querySelector(`:scope > .${BADGES_CLASS}`);
      if (badges.length === 0) return holder?.remove();
      if (holder?.dataset.key === key) return;
      holder ??= card.appendChild(Object.assign(document.createElement('div'), { className: BADGES_CLASS }));
      holder.dataset.key = key;
      holder.replaceChildren(
        ...badges.map(({ text, title, className }) => Object.assign(document.createElement('span'), { textContent: text, title, className: className ?? '' })),
      );
    });
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = STYLE;
    document.head.append(style);
    // 外部 agent 的主機每 5 秒才查一次（render 裡節流），保底間隔配合它
    window.__paOnUiChange({ task: render, pollMs: REFRESH_MS, idleMs: IDLE_MS });
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
