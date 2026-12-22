// 內建瀏覽器的主畫面端（Rust 端見 browser.rs，瀏覽器視窗的工具列是 dist/browser-window.html）：
// - 只有一個瀏覽器，所有分頁都在一起：使用者自己的分頁一組，每個 Claude session 各一組（每個 Claude 只操作自己那一組）。
//   兩種擺法：獨立的瀏覽器視窗，或主視窗最右邊一欄（全高、可以拖寬窄）；工具列的鈕切換，這裡記住上次選的。
//   擺在右欄時這裡把 #root 縮窄騰出位置、量好位置告訴 Rust（browser_dock_rect）；主畫面的浮層蓋到右欄時先請 Rust 藏起來（browser_dock_cover）。
//   收起來時分頁藏在主視窗裡，Claude 照樣在背景操作
// - 右上角「☰」旁邊的「🌐」（辦公室與終端機畫面都在）：瀏覽器的開關（browser_toggle）。收著時打開、接著看上次那一頁，開著時收起；
//   新分頁用瀏覽器分頁列的 ＋。收著時 Claude 開了新分頁、或請使用者接手（browser_show），🌐 右上角顯示數字；這時按 🌐 直接看最新的那一頁
// - 分組資料（browser_groups）：session 結束時收掉它那一組；把每組屬於誰的名字、「送給」選單送給視窗的分頁列（browser_pop_owner）
// - 下載完成、錄影存好的提示（畫面最上方）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-browser-button';
  // 分組（開關分頁、切換、載入完、換標題、換主人、整組收掉）只在 Rust 通知（__paBrowserTabsChanged）時重抓，不定時問。
  // 跟著 agent 走的（名字、「送給」選單、session 結束收掉它那一組）是頁面自己的狀態：交給 __paOnUiChange，畫面有變才對
  const AGENTS_SYNC_MS = 1000;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）
  const AGENTS_IDLE_MS = 5000;
  const BUTTON_TITLE = '瀏覽器（開關；所有分頁都在一起，Claude 開的會標上它的名字；登入狀態共用並會保留）';
  // 上次選的擺法（'window'／'dock'）與右欄寬度（CSS px）
  const PLACEMENT_KEY = 'pixel-agents-app:browser-placement';
  const DOCK_WIDTH_KEY = 'pixel-agents-app:browser-dock-width';
  const DOCK_WIDTH_DEFAULT = 440;
  const DOCK_WIDTH_MIN = 320;
  // 右欄最多拉到左邊只剩這麼寬（對話清單約 260、頭像列約 72，辦公室至少還要留一些）
  const DOCK_LEFT_MIN = 600;
  // 分隔線自己佔一條：夾在 #root 與右欄中間，不跟終端機的捲軸疊在一起（疊在一起會抓到捲軸、拉不動）。
  // 不能放進右欄裡：右欄的網頁是原生視窗，會蓋在 HTML 上面吃掉滑鼠
  const SPLITTER_PX = 8;
  const SPLITTER_ID = 'pa-browser-dock-splitter';
  const DOCK_BG_ID = 'pa-browser-dock-bg';
  const COVER_CHECK_MS = 250;
  const ZOOM_KEY = 'pixel-agents-app:page-zoom';
  // 會浮在畫面上、可能蓋到右欄的東西（原生網頁永遠在最上面，蓋到時要先把右欄藏起來）
  const OVERLAY_SELECTOR = '#pa-palette, #pa-attention-bubble, #pa-external-menu, #pa-term-bg-popover, #pa-desktop-confirm, #pa-shell-popover, #pa-html-ask-pop, #pa-ask-me-pop, #pa-browser-ask-pop, [role="dialog"], [data-testid*="modal"], [role="menu"], [role="listbox"]';

  const app = () => window.__pixelAgentsApp;
  const reportError = (prefix) => (error) => window.__paDownloadNotice?.({ path: '', success: false, kind: 'error', error: `${prefix}：${window.__paUi.friendlyError(error)}` });

  // ---- 分頁分組（Rust 的 browser_groups）----
  // list：[{ id, owner, active, popped, tabs: [{ tab, url, title }] }]；popped＝瀏覽器視窗開著
  const groups = { list: [], key: '', isLoading: false, isQueued: false };
  const groupOf = (id) => groups.list.find((group) => group.id === id) ?? null;
  const tabOf = ({ id, tab }) => groupOf(id)?.tabs.find((candidate) => candidate.tab === tab) ?? null;
  const ownedBy = (agentId) => groups.list.find((group) => group.owner === agentId)?.id ?? null;
  const tabLabel = (tab) => tab?.title || (() => { try { return new URL(tab?.url ?? '').hostname; } catch { return ''; } })() || '新分頁';
  const isWindowOpen = () => groups.list.some((group) => group.popped);

  // session 關掉後，它的分頁組跟著收掉。只收「看過它的 session 還在、後來不見了」的：程式剛開、session 還沒列出來時不誤收
  const seenOwners = new Set();
  const closeEndedGroups = (list) => {
    const alive = new Set(app().terminalState?.().agentIds ?? []);
    alive.forEach((agentId) => seenOwners.add(agentId));
    list
      .filter((group) => group.owner != null && seenOwners.has(group.owner) && !alive.has(group.owner))
      .forEach((group) => invoke('browser_close', { id: group.id }).catch((error) => console.warn('收不掉結束的 session 的分頁', group.id, error)));
  };

  // ---- 🌐 的數字：視窗關著時 Claude 開的、使用者還沒看過的分頁 ----
  // keys：還沒看的分頁（組:分頁），依出現順序；按 🌐 時看最後一個
  const unseen = { seen: new Set(), keys: [], isReady: false };
  // Claude 開的分頁（組:分頁）
  const claudeTabKeys = (list) => list.filter((group) => group.owner != null).flatMap((group) => group.tabs.map((tab) => `${group.id}:${tab.tab}`));
  // 視窗開著時看得到的都算看過；關著時新出現的才算（純計算）
  const unseenKeys = ({ keys, seen, isOpen }) => (isOpen ? [] : keys.filter((key) => !seen.has(key)));
  const renderUnseen = () => {
    const button = document.getElementById(BUTTON_ID);
    if (!button) return;
    const count = unseen.keys.length;
    const text = count > 0 ? String(count) : '';
    if (button.dataset.unseen !== text) button.dataset.unseen = text;
    const title = count > 0 ? `Claude 有 ${count} 個分頁你還沒看（按一下打開瀏覽器視窗看最新的那一頁）` : BUTTON_TITLE;
    if (button.title !== title) button.title = title;
  };
  const updateUnseen = (list) => {
    const keys = claudeTabKeys(list);
    const isOpen = list.some((group) => group.popped);
    // 第一次抓到時已經在的不算新的（例如頁面重新整理）
    if (!unseen.isReady) {
      unseen.isReady = true;
      keys.forEach((key) => unseen.seen.add(key));
    }
    unseen.keys = unseenKeys({ keys, seen: unseen.seen, isOpen });
    if (isOpen) keys.forEach((key) => unseen.seen.add(key));
    renderUnseen();
  };
  // Claude 請使用者接手某一頁（browser.rs 的 reveal）：視窗關著時也算還沒看
  window.__paBrowserAttention = (id, tab) => {
    unseen.seen.delete(`${id}:${tab}`);
    updateUnseen(groups.list);
  };

  // 同時只抓一次；抓的途中又有變動就抓完再抓一次
  const refreshGroups = async () => {
    if (groups.isLoading) return void (groups.isQueued = true);
    groups.isLoading = true;
    try {
      const list = await invoke('browser_groups').catch(() => null);
      if (!list) return;
      closeEndedGroups(list);
      const key = JSON.stringify(list);
      if (key === groups.key) return;
      groups.key = key;
      groups.list = list;
      updateUnseen(list);
      syncOwners();
    } finally {
      groups.isLoading = false;
      if (groups.isQueued) {
        groups.isQueued = false;
        refreshGroups();
      }
    }
  };

  // ---- 送給瀏覽器視窗：每組屬於誰（空字串＝使用者自己的）、對話列「送給」的選項 ----
  const ownersSent = new Map();
  // 還沒取名的 agent 名字是空字串：也用「Agent N」，不然分頁列會把它當成使用者自己的分頁
  const ownerNameOf = (id) => {
    const owner = groupOf(id)?.owner ?? null;
    return owner == null ? '' : app().agentNameOf?.(owner) || `Agent ${owner}`;
  };
  // 那個 Claude 的小頭像：從頭像卡片的畫布截一張小圖，每個 agent 只截一次（卡片在動畫，每次截都會不一樣，不能拿來比對）
  const AVATAR_MAX_PX = 256;
  const avatars = new Map();
  const avatarOf = (id) => {
    const agentId = groupOf(id)?.owner ?? null;
    if (agentId == null) return null;
    if (avatars.has(agentId)) return avatars.get(agentId);
    const canvas = document.querySelector(`[data-pa-agent-id="${agentId}"] canvas`);
    if (!canvas || canvas.width === 0 || canvas.width > AVATAR_MAX_PX || canvas.height > AVATAR_MAX_PX) return null;
    const url = (() => {
      try {
        return canvas.toDataURL('image/png');
      } catch {
        return null;
      }
    })();
    if (url) avatars.set(agentId, url);
    return url;
  };
  // 「送給」：所有 Claude session；預設是這一組屬於的 session，沒有就是最近看過的 Claude
  const targetsOf = (id) => ({
    list: (window.__paBrowserSelect?.claudeAgents() ?? []).map((agentId) => ({ id: agentId, name: app().agentNameOf?.(agentId) || `Agent ${agentId}` })),
    preferred: groupOf(id)?.owner ?? window.__paBrowserSelect?.defaultTarget() ?? null,
  });
  // 視窗開著才送（名字只有視窗的分頁列用得到）
  const syncOwners = () => {
    if (!isWindowOpen()) return;
    groups.list.forEach(({ id }) => {
      const info = { owner: ownerNameOf(id), avatar: avatarOf(id), targets: targetsOf(id) };
      const key = JSON.stringify(info);
      if (ownersSent.get(id) === key) return;
      ownersSent.set(id, key);
      invoke('browser_pop_owner', { id, ...info }).catch(() => ownersSent.delete(id));
    });
  };

  // agent 增減、改名、切換時：session 結束的那一組收掉；視窗開著就把名字、「送給」選單送過去（都是沒變就不做）
  const agents = { key: null };
  const followAgents = () => {
    const key = (app()?.terminalState?.().agentIds ?? []).join(',');
    if (key !== agents.key) {
      agents.key = key;
      closeEndedGroups(groups.list);
    }
    syncOwners();
  };

  // ---- 擺法：獨立視窗或右欄 ----
  const readStored = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const writeStored = ({ key, value }) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };
  const prefersDock = () => readStored(PLACEMENT_KEY) === 'dock';
  const pageZoom = () => Number(readStored(ZOOM_KEY)) || 1;
  // 右欄寬度限制在合理範圍（純計算）
  const clampDockWidth = ({ width, viewport }) => Math.round(Math.max(DOCK_WIDTH_MIN, Math.min(width, viewport - DOCK_LEFT_MIN - SPLITTER_PX)));
  const dock = { isDocked: false, width: clampDockWidth({ width: Number(readStored(DOCK_WIDTH_KEY)) || DOCK_WIDTH_DEFAULT, viewport: window.innerWidth }), rectKey: '', isCovered: false, isDragging: false, coverTimer: null };

  // 量好右欄位置（Rust 用邏輯像素：CSS px × 整頁縮放），變了才告訴 Rust
  const reportDockRect = () => {
    if (!dock.isDocked) return;
    const zoom = pageZoom();
    const rect = { x: Math.round((window.innerWidth - dock.width) * zoom), y: 0, width: Math.round(dock.width * zoom), height: Math.round(window.innerHeight * zoom) };
    const key = JSON.stringify(rect);
    if (key === dock.rectKey) return;
    dock.rectKey = key;
    invoke('browser_dock_rect', rect).catch(() => (dock.rectKey = ''));
  };
  const applyDockWidth = () => document.documentElement.style.setProperty('--pa-browser-dock-w', `${dock.width}px`);

  // 右欄藏起來或放回來（狀態變了才通知 Rust）
  const setDockCovered = (isCovered) => {
    if (isCovered === dock.isCovered) return;
    dock.isCovered = isCovered;
    invoke('browser_dock_cover', { covered: isCovered }).catch(() => {});
  };
  // 主畫面的浮層蓋到右欄：請 Rust 先把右欄藏起來；正在拖分隔線時由拖曳自己管
  const checkCover = () => {
    if (dock.isDragging) return;
    const left = window.innerWidth - dock.width;
    setDockCovered(
      [...document.querySelectorAll(OVERLAY_SELECTOR)].some((element) => {
        const box = element.getBoundingClientRect();
        return box.width > 0 && box.height > 0 && box.right > left;
      }),
    );
  };

  // 分隔線：拖曳改寬度，放開記住；雙擊還原預設
  const ensureSplitter = () => {
    if (document.getElementById(SPLITTER_ID)) return;
    const background = Object.assign(document.createElement('div'), { id: DOCK_BG_ID, textContent: '🌐 瀏覽器' });
    const splitter = Object.assign(document.createElement('div'), { id: SPLITTER_ID, title: '拖曳調整瀏覽器寬度（雙擊還原）' });
    splitter.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      splitter.setPointerCapture(event.pointerId);
      // 拖曳時右欄先藏起來：滑鼠移到右欄上時，原生網頁會把滑鼠事件吃掉，往右拖（變窄）就卡住
      setDockCovered(true);
      const onMove = (move) => {
        // 滑鼠在分隔線中間：右欄的左緣在它右邊半條
        dock.width = clampDockWidth({ width: window.innerWidth - move.clientX - SPLITTER_PX / 2, viewport: window.innerWidth });
        applyDockWidth();
        reportDockRect();
      };
      const onUp = () => {
        splitter.removeEventListener('pointermove', onMove);
        writeStored({ key: DOCK_WIDTH_KEY, value: String(dock.width) });
        dock.isDragging = false;
        setDockCovered(false);
        checkCover();
      };
      dock.isDragging = true;
      splitter.addEventListener('pointermove', onMove);
      splitter.addEventListener('pointerup', onUp, { once: true });
      splitter.addEventListener('pointercancel', onUp, { once: true });
    });
    splitter.addEventListener('dblclick', () => {
      dock.width = clampDockWidth({ width: DOCK_WIDTH_DEFAULT, viewport: window.innerWidth });
      applyDockWidth();
      reportDockRect();
      writeStored({ key: DOCK_WIDTH_KEY, value: String(dock.width) });
    });
    document.body.append(background, splitter);
  };

  // Rust 告訴我們瀏覽器擺在哪（'hidden'／'window'／'dock'）：右欄騰出或收回；使用者換了擺法就記住
  const applyPlacement = (placement) => {
    const button = document.getElementById(BUTTON_ID);
    const isOpen = String(placement !== 'hidden');
    if (button && button.dataset.open !== isOpen) button.dataset.open = isOpen;
    const isDocked = placement === 'dock';
    if (placement !== 'hidden') writeStored({ key: PLACEMENT_KEY, value: placement });
    if (isDocked === dock.isDocked) return;
    dock.isDocked = isDocked;
    dock.rectKey = '';
    dock.isCovered = false;
    clearInterval(dock.coverTimer);
    if (isDocked) {
      ensureSplitter();
      dock.width = clampDockWidth({ width: dock.width, viewport: window.innerWidth });
      applyDockWidth();
      document.documentElement.dataset.paBrowserDocked = 'true';
      reportDockRect();
      // 只有右欄開著時才檢查浮層；視窗看不到時不跑
      dock.coverTimer = window.__paEvery(checkCover, COVER_CHECK_MS);
      return;
    }
    delete document.documentElement.dataset.paBrowserDocked;
  };
  window.__paBrowserPlacement = applyPlacement;

  // 看某一組的目前分頁（已經擺出來就留在原處，藏著時照上次選的擺法）
  const popOut = ({ id }) => invoke('browser_popout', { id, dock: dock.isDocked || prefersDock() }).catch(reportError('打不開瀏覽器'));
  // 開一個新分頁並看它：owner 給了開在那個 session 那一組，沒給開在使用者自己那一組
  const newTab = async ({ owner = null, url = null } = {}) => {
    if (owner == null) return invoke('browser_window_new_tab', { url, dock: prefersDock() });
    const opened = await invoke('browser_tab_new_for', { owner, url });
    await popOut({ id: opened.id });
    return opened;
  };

  // 內建瀏覽器下載完成（downloads.rs）、錄影存好（recording.rs）：畫面最上方置中提示，可以在資料夾中顯示
  const DOWNLOAD_TOAST_ID = 'pa-download-toast';
  const DOWNLOAD_TOAST_MS = 8000;
  const downloadToast = { timer: null };
  window.__paDownloadNotice = ({ path, success, kind, error }) => {
    const toast =
      document.getElementById(DOWNLOAD_TOAST_ID) ??
      (() => {
        const element = document.createElement('div');
        element.id = DOWNLOAD_TOAST_ID;
        Object.assign(element.style, {
          position: 'fixed', top: '4px', left: '50%', transform: 'translateX(-50%)', zIndex: '2147483000', display: 'flex', alignItems: 'center', gap: '10px',
          maxWidth: '480px', padding: '10px 12px', borderRadius: '8px', background: 'rgba(24,24,32,0.96)', color: '#eee',
          border: '1px solid rgba(255,255,255,0.15)', boxShadow: '0 6px 20px rgba(0,0,0,0.4)',
          font: '14px "Segoe UI", "Microsoft JhengHei", system-ui, sans-serif',
        });
        document.body.append(element);
        return element;
      })();
    const name = path.split(/[\\/]/).pop();
    const text = document.createElement('span');
    Object.assign(text.style, { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', minWidth: '0' });
    const isRecording = kind === 'recording';
    text.textContent = kind === 'error'
      ? `⚠ ${error}`
      : isRecording
      ? success ? `🎬 已存錄影：${name}` : `⚠ 錄影失敗：${window.__paUi.friendlyError(error)}`
      : success ? `⬇ 已下載：${name}` : `⚠ 下載失敗：${name}`;
    text.title = path || error || '';
    const reveal = document.createElement('button');
    reveal.type = 'button';
    reveal.textContent = '在資料夾中顯示';
    Object.assign(reveal.style, { flex: 'none', cursor: 'pointer', padding: '4px 10px', borderRadius: '6px', border: '1px solid rgba(255,255,255,0.25)', background: 'rgba(255,255,255,0.08)', color: 'inherit', font: 'inherit' });
    reveal.hidden = !success;
    reveal.addEventListener('click', () => invoke('download_reveal', { path }).catch(() => {}));
    toast.replaceChildren(text, reveal);
    toast.hidden = false;
    clearTimeout(downloadToast.timer);
    downloadToast.timer = setTimeout(() => (toast.hidden = true), DOWNLOAD_TOAST_MS);
  };
  // 分頁有變（開、關、切換、換網址或標題、整組收掉）、瀏覽器視窗開關（browser.rs）：重抓分組
  window.__paBrowserTabsChanged = () => refreshGroups();
  window.__paBrowserPopped = () => {
    ownersSent.clear();
    refreshGroups();
  };

  // 給其他腳本（page-view.js、share-panel.js、card-badges.js）：分組、開新分頁、關分頁、換主人
  window.__paBrowserApi = {
    groups: () => groups.list,
    groupOf,
    tabOf,
    tabLabel,
    ownedBy,
    ownerOf: (id) => groupOf(id)?.owner ?? null,
    newTab,
    closeTab: ({ id, tab }) => invoke('browser_tab_close', { id, tab }),
    setOwner: ({ id, owner }) => invoke('browser_set_owner', { id, owner }).then(refreshGroups),
    popOut: (id) => popOut({ id }),
    refresh: refreshGroups,
  };

  const css = `
    /* 樣式跟收件匣「☰」、手機連線「📱」一樣（同一個容器，見 ui-kit.js 的 __paTopbar） */
    #${BUTTON_ID} {
      position: relative; display: flex; align-items: center; justify-content: center; height: 28px; min-width: 28px; padding: 0 6px; box-sizing: border-box;
      cursor: pointer; user-select: none; font-size: var(--pa-font-size-small); color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    /* 瀏覽器開著：亮起來 */
    #${BUTTON_ID}[data-open="true"] { background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); }
    /* 右欄：#root 縮窄騰出位置，分隔線貼在右欄左緣；網頁與工具列是 Rust 放的原生 webview，蓋在 #${DOCK_BG_ID} 上 */
    #${SPLITTER_ID}, #${DOCK_BG_ID} { display: none; }
    html[data-pa-browser-docked] #root { width: calc(100% - var(--pa-browser-dock-w) - ${SPLITTER_PX}px) !important; }
    html[data-pa-browser-docked] #${DOCK_BG_ID} {
      display: flex; align-items: center; justify-content: center; position: fixed; z-index: 20; top: 0; bottom: 0; right: 0; width: var(--pa-browser-dock-w);
      background: var(--color-bg, #1e1e2e); color: var(--color-text-muted, #ffffff80); font: 14px system-ui, "Microsoft JhengHei", sans-serif;
    }
    html[data-pa-browser-docked] #${SPLITTER_ID} {
      display: block; position: fixed; z-index: 45; top: 0; bottom: 0; right: var(--pa-browser-dock-w); width: ${SPLITTER_PX}px; cursor: col-resize;
      background: linear-gradient(to right, transparent 3px, var(--color-border, #4a4a6a) 3px, var(--color-border, #4a4a6a) 5px, transparent 5px);
    }
    html[data-pa-browser-docked] #${SPLITTER_ID}:hover { background: var(--color-accent-bright, #8b7bff); }
    /* Claude 開了還沒看的分頁：右上角數字 */
    #${BUTTON_ID}:not([data-unseen=""])[data-unseen]::after {
      content: attr(data-unseen); position: absolute; top: -6px; right: -6px; min-width: 18px; height: 18px; padding: 0 4px; box-sizing: border-box;
      border-radius: 9px; background: #ffb020; color: #1e1e2e; font: 700 12px/18px system-ui, sans-serif; text-align: center;
    }
  `;

  const createButton = () => {
    const button = document.createElement('button');
    button.id = BUTTON_ID;
    button.type = 'button';
    button.title = BUTTON_TITLE;
    button.setAttribute('aria-label', '內建瀏覽器');
    button.textContent = '🌐';
    // 有 Claude 的分頁還沒看：直接看最新的那一頁；沒有就是開關
    button.addEventListener('click', () => {
      const latest = unseen.keys[unseen.keys.length - 1];
      if (latest) return popOut({ id: Number(latest.split(':')[0]) });
      invoke('browser_toggle', { dock: prefersDock() }).catch(reportError('開不了瀏覽器'));
    });
    return button;
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    // 右上角那排的最左邊（🌐 📱 ☰ 外觀），排法見 ui-kit.js 的 __paTopbar
    window.__paTopbar.add({ button: createButton(), order: 1, label: '瀏覽器' });
    window.__paOnUiChange({ task: followAgents, pollMs: AGENTS_SYNC_MS, idleMs: AGENTS_IDLE_MS });
    // 主視窗大小、整頁縮放變了：右欄寬度重新限制、位置重新告訴 Rust
    window.addEventListener('resize', () => {
      if (!dock.isDocked) return;
      dock.width = clampDockWidth({ width: dock.width, viewport: window.innerWidth });
      applyDockWidth();
      reportDockRect();
    });
    // 頁面重新整理後：瀏覽器可能還擺在右欄，要重新騰出位置
    invoke('browser_placement_state').then(applyPlacement).catch(() => {});
    refreshGroups();
    renderUnseen();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
