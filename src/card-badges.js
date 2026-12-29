// 頭像卡片右上角的小徽章：畫面由 pixel-agents 自己畫（fork 的 cardBadges.ts、AgentCard），這裡只蒐集它不知道的事，
// 變了才用 window.__pixelAgents.setCardBadges 交給它：
// - pages：這個 session 有幾個 HTML 頁面（page-view.js 的 __paWorkspace.summaryOf）
// - browserBusy：這個 session 的瀏覽器分頁組正被 Claude 操作中（Rust 每次操作呼叫 __paBrowserBusy，之後幾秒內算使用中）
// - host：外部 agent 是用什麼開的（claude_sessions.rs 的 external_hosts 查，幾秒更新一次）
// - handedFrom／handedTo：最近的交接關係（agent-handoff.js 的 __paLinks）
// - linkedWith：連結對話中的對象（agent-link.js 的 __paChatLink）
// - images：這一輪做了幾張圖（agent-images.js 的 __paAgentImages）
// 「🔒 外部」、虛線框、名字怎麼截短都由 pixel-agents 依它自己的資料決定。沒有 setCardBadges 的 pixel-agents 就不送（徽章不顯示）
// 測試：node --test src/card-badges.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  // 一個 agent 要交給 pixel-agents 的事實：只留有值的欄位，沒事的 agent 整個不送
  const factsOf = ({ pages, images = 0, isBrowserBusy, host, links, peer }) => ({
    ...(pages > 0 ? { pages } : {}),
    ...(images > 0 ? { images } : {}),
    ...(isBrowserBusy ? { browserBusy: true } : {}),
    ...(host ? { host: { short: host.short, full: host.full } } : {}),
    ...(links.incoming.length > 0 ? { handedFrom: links.incoming } : {}),
    ...(links.outgoing.length > 0 ? { handedTo: links.outgoing } : {}),
    ...(peer != null ? { linkedWith: peer } : {}),
  });
  // [agentId, facts] 清單 → { agentId: facts }，沒有任何事實的不列
  const badgesByAgent = (entries) => Object.fromEntries(entries.filter(([, facts]) => Object.keys(facts).length > 0));
  if (typeof module === 'object' && module.exports) {
    module.exports = { factsOf, badgesByAgent };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;

  const BUSY_MS = 4000;
  const REFRESH_MS = 700;
  const IDLE_MS = 2500;
  const HOSTS_MS = 5000;

  const app = () => window.__pixelAgentsApp;
  const api = () => window.__pixelAgents;
  const cardAgentIds = () => api()?.getState()?.cardAgentIds ?? [];

  // 正被 Claude 操作的瀏覽器分頁組：最後一次操作後 BUSY_MS 內算使用中，到時由計時器拿掉並重送（不必定時檢查）
  const busyBrowsers = new Map();

  // 外部 agent 是用什麼開的：agentId → { short, full }。查一次要掃程序與視窗，所以隔幾秒才查、同時只查一次
  const hosts = { byAgent: new Map(), last: 0, isLoading: false };
  // 辦公室裡外部 agent 的名牌（agent-status.js 交給 pixel-agents）也用同一份：{ short, full } 或 null
  app().externalHostOf = (agentId) => hosts.byAgent.get(agentId) ?? null;

  const last = { key: '' };
  const push = () => {
    const setCardBadges = api()?.setCardBadges;
    if (!setCardBadges) return;
    const workspace = window.__paWorkspace;
    const badges = badgesByAgent(
      cardAgentIds().map((agentId) => {
        const summary = workspace?.summaryOf?.(agentId) ?? null;
        const boundBrowser = summary?.boundBrowser ?? null;
        return [
          agentId,
          factsOf({
            pages: summary?.pages ?? 0,
            images: window.__paAgentImages?.countOf(agentId) ?? 0,
            isBrowserBusy: boundBrowser != null && busyBrowsers.has(boundBrowser),
            host: app().isExternalAgent?.(agentId) ? hosts.byAgent.get(agentId) : null,
            links: window.__paLinks?.of(agentId) ?? { incoming: [], outgoing: [] },
            peer: window.__paChatLink?.peerOf(agentId) ?? null,
          }),
        ];
      }),
    );
    // 內容一樣就不送：pixel-agents 每收到一次就重畫卡片
    const key = JSON.stringify(badges);
    if (key === last.key) return;
    last.key = key;
    setCardBadges(badges);
  };

  window.__paBrowserBusy = (id) => {
    const browserId = Number(id);
    const wasBusy = busyBrowsers.has(browserId);
    clearTimeout(busyBrowsers.get(browserId));
    busyBrowsers.set(
      browserId,
      setTimeout(() => {
        busyBrowsers.delete(browserId);
        push();
      }, BUSY_MS),
    );
    // Claude 連續操作時每次都會叫到這裡：已經在閃就不用重算
    if (!wasBusy) push();
  };

  // claimedSessions：畫面上所有 agent 的 session，Rust 用它避免把別的 agent 的 Claude 對給已經結束的外部 agent
  const refreshHosts = async () => {
    const ids = cardAgentIds();
    const externalIds = ids.filter((agentId) => app().isExternalAgent?.(agentId));
    if (hosts.isLoading || externalIds.length === 0 || Date.now() - hosts.last < HOSTS_MS) return;
    const invoke = window.__TAURI_INTERNALS__?.invoke;
    if (!invoke) return;
    hosts.isLoading = true;
    hosts.last = Date.now();
    try {
      const agents = externalIds.map((agentId) => ({ agentId, session: app().sessionOf?.(agentId) ?? null, folder: app().directoryNameOf?.(agentId) ?? null }));
      const found = await invoke('external_hosts', { agents, claimed: ids.flatMap((agentId) => app().sessionOf?.(agentId) ?? []) });
      hosts.byAgent = new Map(Object.entries(found ?? {}).map(([agentId, host]) => [Number(agentId), host]));
      // 辦公室裡外部 agent 的名牌寫的是它用什麼開的（pixel-agents 畫，名字由 agent-status.js 交給它）
      app().refreshDisplayNames?.();
      push();
    } catch (error) {
      console.warn('查不到外部 agent 是用什麼開的', error);
    } finally {
      hosts.isLoading = false;
    }
  };

  const sync = () => {
    refreshHosts();
    push();
  };

  // 頁面數、交接關係、連結對話沒有變動通知：跟著畫面的訊號（接口狀態變了、使用者操作）重算，沒訊號時保底；
  // 只比對資料，不碰畫面。外部 agent 的主機每 5 秒才查一次（refreshHosts 裡節流）
  const start = () => window.__paOnUiChange({ task: sync, pollMs: REFRESH_MS, idleMs: IDLE_MS });
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
