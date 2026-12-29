// Claude 做出圖的時候讓使用者直接看到，不必等它自己叫 show_images：
// - server 在每個工具跑完時，把工具輸入與結果裡提到的圖片檔路徑送來（agentImages；crates/server 的 hooks/image_paths.rs）
// - 這裡問 Rust 哪些是剛做出來的（recent_images：檔案在、最近幾分鐘內改過），是的話右上角跳一張縮圖，
//   不擋終端機、不搶焦點，連續很多張只換圖並累加張數；點縮圖開圖片面板（image-gallery.js）
// - 每個 agent 這一輪做的圖記在這裡，卡片上有「🖼N」徽章（card-badges.js 送給前端畫），點徽章或指令面板再打開
// 全部由 server 的訊息推動，沒有計時輪詢；面板沒開時只留路徑，不留圖片資料。
// 測試：node --test src/agent-images.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  // 一個 agent 最多記這麼多張（跑一輪畫面測試可能吐幾十張，舊的先丟）
  const MAX_KEPT = 30;
  const isSame = (a, b) => a.path === b.path && a.modifiedMs === b.modifiedMs;
  // found 裡還沒記過的（同一個檔案改過也算新的）
  const unseenOf = ({ kept, found }) => found.filter((image) => !kept.some((known) => isSame(known, image)));
  // 記進去：同一個檔案只留最新的那筆並排到最後，超過 MAX_KEPT 丟最舊的
  const withImages = ({ kept, found }) => [...kept.filter((known) => !found.some((image) => image.path === known.path)), ...found].slice(-MAX_KEPT);
  if (typeof module === 'object' && module.exports) {
    module.exports = { unseenOf, withImages, MAX_KEPT };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 工具提到的圖片檔，最近這麼久內改過才算「剛做出來的」（讀舊圖、git add 現有的圖不算）
  const RECENT_SECS = 300;
  const TOAST_ID = 'pa-agent-images';
  const TOAST_SHOW_MS = 10000;
  const TOAST_THUMB_PX = 720;

  const app = () => window.__pixelAgentsApp;
  const nameOf = (agentId) => app().agentNameOf?.(agentId) || app().titleOf?.(agentId) || `Agent ${agentId}`;
  const fileNameOf = (path) => String(path).split(/[\\/]/).pop();

  const css = `
    #${TOAST_ID} {
      position: fixed; top: 16px; right: 16px; z-index: 3100; width: min(320px, 92vw); box-sizing: border-box;
      display: flex; flex-direction: column; gap: 6px; padding: 10px 12px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: var(--pa-font); font-size: var(--pa-font-size);
    }
    #${TOAST_ID} .pa-ai-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; font-weight: 700; }
    #${TOAST_ID} .pa-ai-title { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${TOAST_ID} button { cursor: pointer; border: 0; background: none; color: inherit; font: inherit; padding: 0; }
    #${TOAST_ID} .pa-ai-open { display: block; width: 100%; background: #000; cursor: zoom-in; }
    #${TOAST_ID} .pa-ai-open img { display: block; width: 100%; height: 180px; object-fit: contain; }
    #${TOAST_ID} .pa-ai-name { font-size: 12px; color: var(--color-text-muted, #ffffff80); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  `;

  // agentId → { images: [{ path, modifiedMs }], isTurnOver }
  const byAgent = new Map();
  const imagesOf = (agentId) => byAgent.get(agentId)?.images ?? [];

  // 縮圖提示：同時只有一張。同一個 agent 連續做圖就換圖、累加張數；滑鼠停在上面不消失
  const toast = { agentId: null, count: 0, timer: 0, shown: 0 };
  const dismiss = () => {
    clearTimeout(toast.timer);
    document.getElementById(TOAST_ID)?.remove();
    Object.assign(toast, { agentId: null, count: 0 });
  };
  const rearm = () => {
    clearTimeout(toast.timer);
    toast.timer = setTimeout(dismiss, TOAST_SHOW_MS);
  };
  const open = ({ agentId, path }) => {
    const images = imagesOf(agentId);
    if (images.length === 0) return false;
    // 要看大圖了，縮圖提示不用再留著
    dismiss();
    const at = images.findIndex((image) => image.path === path);
    return window.__paGallery?.show({ items: images.map((image) => ({ path: image.path })), index: at < 0 ? images.length - 1 : at }) ?? false;
  };

  const build = () => {
    const card = Object.assign(document.createElement('div'), { id: TOAST_ID });
    card.setAttribute('role', 'status');
    const title = Object.assign(document.createElement('span'), { className: 'pa-ai-title' });
    const close = Object.assign(document.createElement('button'), { type: 'button', textContent: '✕', title: '關閉' });
    close.setAttribute('aria-label', '關閉圖片提示');
    const head = Object.assign(document.createElement('div'), { className: 'pa-ai-head' });
    head.append(title, close);
    const openButton = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-ai-open', title: '點一下放大看' });
    const image = Object.assign(document.createElement('img'), { alt: '' });
    openButton.append(image);
    const name = Object.assign(document.createElement('div'), { className: 'pa-ai-name' });
    card.append(head, openButton, name);
    card.addEventListener('mouseenter', () => clearTimeout(toast.timer));
    card.addEventListener('mouseleave', rearm);
    close.addEventListener('click', dismiss);
    openButton.addEventListener('click', () => {
      open({ agentId: toast.agentId, path: card.dataset.path });
    });
    document.body.append(card);
    return card;
  };
  const announce = async ({ agentId, fresh }) => {
    // 使用者已經在看圖、或桌面截圖自己的縮圖正顯示同一張：不再疊一張上去（徽章照樣有）
    if (document.getElementById('pa-gallery') || document.getElementById('pa-desktop-preview')) return;
    const latest = fresh[fresh.length - 1];
    const mine = (toast.shown += 1);
    const count = (toast.agentId === agentId ? toast.count : 0) + fresh.length;
    Object.assign(toast, { agentId, count });
    const card = document.getElementById(TOAST_ID) ?? build();
    card.dataset.path = latest.path;
    card.querySelector('.pa-ai-title').textContent = count > 1 ? `🖼 ${nameOf(agentId)} 做了 ${count} 張圖` : `🖼 ${nameOf(agentId)} 做了一張圖`;
    card.querySelector('.pa-ai-name').textContent = fileNameOf(latest.path);
    card.querySelector('.pa-ai-name').title = latest.path;
    rearm();
    try {
      const thumb = await window.__paGallery.thumbnailOf({ item: { path: latest.path }, maxPx: TOAST_THUMB_PX });
      // 等縮圖的時候又來了更新的一張：這張不用畫了
      if (mine === toast.shown && card.isConnected) card.querySelector('img').src = thumb;
    } catch (error) {
      console.warn('圖片提示的縮圖讀不到', latest.path, error);
    }
  };

  const onImages = async ({ agentId, paths }) => {
    const found = await invoke('recent_images', { paths, withinSecs: RECENT_SECS });
    const entry = byAgent.get(agentId) ?? { images: [], isTurnOver: false };
    // 上一輪已經結束：這是新一輪的第一張，從頭記
    const kept = entry.isTurnOver ? [] : entry.images;
    const fresh = unseenOf({ kept, found });
    if (fresh.length === 0) return;
    byAgent.set(agentId, { images: withImages({ kept, found: fresh }), isTurnOver: false });
    window.__paUiChanged?.();
    announce({ agentId, fresh });
  };

  const onServerMessage = (message) => {
    if (message.type === 'agentImages' && Array.isArray(message.paths)) {
      onImages({ agentId: message.id, paths: message.paths }).catch((error) => console.warn('查不到 agent 做的圖', error));
      return;
    }
    const entry = byAgent.get(message.id);
    if (!entry) return;
    if (message.type === 'agentStatus' && message.status === 'waiting') entry.isTurnOver = true;
    if (message.type === 'agentClosed') {
      byAgent.delete(message.id);
      if (toast.agentId === message.id) dismiss();
      window.__paUiChanged?.();
    }
  };

  // 卡片上的「🖼N」徽章是前端畫的（cardBadges.ts，data-kind="images"）；這裡只聽點擊。
  // 在 capture 階段攔下來，才不會同時觸發卡片的「選這個 agent」
  const onBadgeClick = (event) => {
    const badge = event.target instanceof Element ? event.target.closest('.agent-card-badge[data-kind="images"]') : null;
    const agentId = Number(badge?.closest('[data-pa-agent-id]')?.dataset.paAgentId);
    if (!badge || Number.isNaN(agentId)) return;
    event.preventDefault();
    event.stopPropagation();
    open({ agentId });
  };

  window.__paAgentImages = { countOf: (agentId) => imagesOf(agentId).length, open };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    document.addEventListener('click', onBadgeClick, true);
    app().onServerMessage(onServerMessage);
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
