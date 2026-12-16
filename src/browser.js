// 內建瀏覽器的頁面端（Rust 端見 browser.rs）：
// - 只有一個瀏覽器、很多分頁；分頁依屬於哪個 Claude session 分組（browser_groups），每個 session 的 Claude 只操作自己那一組。
//   分頁清單在「📁 檔案」面板的「🌐 瀏覽器」側欄（git.js），網頁開成檢視區的分頁；git.js 用 __paBrowserDock.slot() 告訴這裡該放哪一頁、放在哪
// - 這裡負責：網址列（←→⟳🏠、網址、框選、↗ 彈出、⏺ 錄影）、把網頁（原生子 webview）放到位置上、浮層蓋住時先換成截圖、下載提示
// - Rust 在分頁開關、換網址或標題時呼叫 __paBrowserTabsChanged，這裡重抓分組，請 git.js 重畫側欄、拿掉已經關掉的分頁
// - 「>_」旁邊的「🌐」：在目前 session 開一個新分頁
// - 網址列旁的「⏺」錄影（Rust 端見 recording.rs，只有 Windows）：先倒數 3、2、1，錄影中變紅並計時，再按一次停止，存好跳提示；
//   快捷鍵 F9（焦點在網頁裡時由 Rust 攔下轉過來）
// - 網址列旁的「↗」或把分頁拖出主視窗，把那一組彈出成獨立視窗（browser.rs 的 browser_popout），原位置改顯示「在獨立視窗」與「放回」
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-browser-button';
  const SHELL_BUTTON_ID = 'pa-shell-button';
  const BAR_ID = 'pa-browser-bar';
  const POPPED_ID = 'pa-browser-popped';
  const ZOOM_KEY = 'pixel-agents-app:page-zoom';
  // 跟 browser.rs 的 HOME_URL 一樣
  const HOME_URL = 'https://www.google.com/';
  // 網址列的高度；網頁放在它下面（分頁在檔案面板檢視區的分頁列）
  const NAV_HEIGHT = 34;
  // 分頁的開關、切換、換網址或標題，Rust 都會主動通知（__paBrowserTabsChanged）；輪詢只是保底（例如網頁用 pushState 換網址）
  const TABS_POLL_MS = 5000;
  const SYNC_MS = 150;
  // 錄影只有 Windows 版（WebView2 才有畫面串流）
  const CAN_RECORD = navigator.userAgent.includes('Windows');
  const SECOND_MS = 1000;
  // 按按鈕錄影前倒數幾秒（Claude 用工具開始錄不倒數）
  const COUNTDOWN_FROM = 3;
  const RECORD_HOTKEY = 'F9';
  // 倒數數字拿掉後等一下再開始錄，影片第一張才不會拍到數字
  const COUNTDOWN_CLEAR_MS = 150;

  const app = () => window.__pixelAgentsApp;

  // 網頁是原生 webview，座標要用視窗的邏輯像素：CSS px × 整頁縮放
  const pageZoom = () => Number(localStorage.getItem(ZOOM_KEY)) || 1;

  // ---- 分頁分組（Rust 的 browser_groups）----
  // list：[{ id, owner, active, popped, tabs: [{ tab, url, title }] }]
  const groups = { list: [], key: '', isLoading: false, isQueued: false, last: 0 };
  const keyOfTab = ({ id, tab }) => `${id}:${tab}`;
  const groupOf = (id) => groups.list.find((group) => group.id === id) ?? null;
  const tabOf = ({ id, tab }) => groupOf(id)?.tabs.find((candidate) => candidate.tab === tab) ?? null;
  const ownedBy = (agentId) => groups.list.find((group) => group.owner === agentId)?.id ?? null;
  const tabLabel = (tab) => tab?.title || (() => { try { return new URL(tab?.url ?? '').hostname; } catch { return ''; } })() || '新分頁';
  // 同時只抓一次；抓的途中又有變動就抓完再抓一次
  // session 關掉後，它的分頁組跟著收掉。只收「看過它的 session 還在、後來不見了」的：程式剛開、session 還沒列出來時不誤收
  const seenOwners = new Set();
  const closeEndedGroups = (list) => {
    const alive = new Set(app().terminalState?.().agentIds ?? []);
    alive.forEach((agentId) => seenOwners.add(agentId));
    list
      .filter((group) => group.owner != null && seenOwners.has(group.owner) && !alive.has(group.owner))
      .forEach((group) => invoke('browser_close', { id: group.id }).catch((error) => console.warn('收不掉結束的 session 的分頁', group.id, error)));
  };
  const refreshGroups = async () => {
    if (groups.isLoading) return void (groups.isQueued = true);
    groups.isLoading = true;
    groups.last = Date.now();
    try {
      const list = await invoke('browser_groups').catch(() => null);
      if (!list) return;
      closeEndedGroups(list);
      const key = JSON.stringify(list);
      if (key === groups.key) return;
      groups.key = key;
      groups.list = list;
      // 關掉的分頁：各 session 檢視區裡開著它的分頁也拿掉（Claude 在背景開的新分頁只列在側欄，不自動開，免得版面被撐開）
      app().dockBrowser?.prune(new Set(list.flatMap((group) => group.tabs.map((tab) => keyOfTab({ id: group.id, tab: tab.tab })))));
      app().dockBrowser?.refresh();
      placed.key = '';
      syncUrl();
    } finally {
      groups.isLoading = false;
      if (groups.isQueued) {
        groups.isQueued = false;
        refreshGroups();
      }
    }
  };

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 22px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BAR_ID} {
      position: fixed; z-index: 55; height: ${NAV_HEIGHT}px; box-sizing: border-box; display: none; flex-direction: column;
      background: var(--color-bg, #1e1e2e); border-bottom: 2px solid var(--color-border, #4a4a6a);
      font-family: system-ui, sans-serif; font-size: 14px;
    }
    /* 全域的像素字型規則會直接套到每個元素上，只寫在外框不夠：網址、分頁標題要用看得清楚的字 */
    #${BAR_ID} * { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; }
    #${BAR_ID} .pa-bt-nav { flex: none; height: ${NAV_HEIGHT}px; box-sizing: border-box; display: flex; align-items: center; gap: 4px; padding: 3px 6px; }
    #${BAR_ID} button {
      width: 28px; height: 26px; padding: 0; cursor: pointer; font-size: 15px; line-height: 1;
      background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6);
      border: 1px solid var(--color-border, #4a4a6a);
    }
    #${BAR_ID} button:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BAR_ID} .pa-bt-record { flex: none; color: #ff5a4f; }
    #${BAR_ID} .pa-bt-record[data-state="recording"], #${BAR_ID} .pa-bt-record[data-state="saving"] {
      width: auto; padding: 0 8px; font-size: 13px; font-variant-numeric: tabular-nums; color: #fff; background: #c62828; border-color: #ff5a4f;
    }
    #${BAR_ID} .pa-bt-record[data-state="saving"] { background: #7a3a3a; cursor: progress; }
    #${BAR_ID} .pa-bt-record[data-state="countdown"] { width: auto; padding: 0 8px; font-size: 13px; color: #fff; background: #b26a00; border-color: #ffb74d; }
    #${BAR_ID} input {
      flex: 1; min-width: 0; height: 26px; box-sizing: border-box; padding: 0 8px; font: inherit;
      background: var(--color-bg-dark, #181828); color: var(--color-text, #ffffffe6);
      border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${BAR_ID} input:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${POPPED_ID} {
      position: fixed; z-index: 55; box-sizing: border-box; display: none; flex-direction: column; align-items: center; justify-content: center; gap: 12px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); font: 14px system-ui, sans-serif; text-align: center; padding: 16px;
    }
    #${POPPED_ID} div { display: flex; gap: 8px; }
    #${POPPED_ID} button {
      padding: 6px 14px; cursor: pointer; font: inherit; background: var(--color-btn-bg, #2a2a3e); color: inherit;
      border: 1px solid var(--color-border, #4a4a6a);
    }
    #${POPPED_ID} button:hover { background: var(--color-panel-hover, #3a3a52); }
  `;

  // 彈出成獨立視窗的瀏覽器（Rust 用 __paBrowserPopped 通知）
  const popped = new Set();
  window.__paBrowserPopped = (id, isPopped) => {
    if (isPopped) popped.add(id);
    else popped.delete(id);
    popOwnerSent.delete(id);
    placed.key = '';
  };
  const popOut = ({ id, x = null, y = null }) => invoke('browser_popout', { id, x, y }).catch((error) => window.__paDownloadNotice?.({ path: '', success: false, kind: 'error', error: `彈出視窗失敗：${window.__paUi.friendlyError(error)}` }));
  // 原本放網頁的地方：說明在獨立視窗，可以切過去或放回來
  const poppedNoteOf = () =>
    document.getElementById(POPPED_ID) ??
    (() => {
      const note = document.createElement('div');
      note.id = POPPED_ID;
      // 文字依歸屬而不同，由 sync 用 poppedTextOf 填
      const text = document.createElement('p');
      const actions = document.createElement('div');
      const back = Object.assign(document.createElement('button'), { type: 'button', textContent: '↙ 放回這裡' });
      back.addEventListener('click', () => note.dataset.id && invoke('browser_popin', { id: Number(note.dataset.id) }));
      actions.append(back);
      note.append(text, actions);
      document.body.append(note);
      return note;
    })();
  // 彈出視窗的標題與工具列寫明屬於哪個 session（綁在某個 session 工作區的寫那個 session，其他是全局）
  const popOwnerSent = new Map();
  const ownerNameOf = (id) => {
    const owner = groupOf(id)?.owner ?? null;
    return owner == null ? null : app().agentNameOf?.(owner) ?? `Agent ${owner}`;
  };
  const poppedTextOf = (id) => {
    const ownerName = ownerNameOf(id);
    if (ownerName == null) return '🪟 這一組分頁在獨立視窗裡（所有 session 的 Claude 都會用它）';
    return `🪟 這一組分頁在獨立視窗裡（屬於 ${ownerName}）`;
  };
  const popOwnerOf = (id) => {
    const ownerName = ownerNameOf(id);
    return ownerName ? `瀏覽器｜屬於 ${ownerName}` : '瀏覽器｜所有 session 共用';
  };
  // 對話列「送給」的選項：所有 Claude session；預設是這個瀏覽器屬於的 session，沒有就是最近看過的 Claude
  const popTargetsOf = (id) => ({
    list: (window.__paBrowserSelect?.claudeAgents() ?? []).map((agentId) => ({ id: agentId, name: app().agentNameOf?.(agentId) ?? `Agent ${agentId}` })),
    preferred: groupOf(id)?.owner ?? window.__paBrowserSelect?.defaultTarget() ?? null,
  });
  const syncPopOwners = () =>
    popped.forEach((id) => {
      const info = { owner: popOwnerOf(id), targets: popTargetsOf(id) };
      const key = JSON.stringify(info);
      if (popOwnerSent.get(id) === key) return;
      popOwnerSent.set(id, key);
      invoke('browser_pop_owner', { id, ...info }).catch(() => popOwnerSent.delete(id));
    });
  const hidePoppedNote = () => {
    const note = document.getElementById(POPPED_ID);
    if (note) note.style.display = 'none';
  };

  // 錄影狀態：瀏覽器 id → { state: 'countdown', count, timer } | { state: 'recording' | 'saving', startedAt }；
  // 倒數只在頁面這邊，錄影與存檔的變化由 Rust 呼叫 __paRecordingChanged
  const recordings = new Map();
  const formatElapsed = (ms) => {
    const seconds = Math.floor(ms / SECOND_MS);
    return `${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`;
  };
  const recordingView = (recording) => {
    if (!recording) return { state: 'idle', text: '⏺', title: '錄影（F9；只錄網頁內容，存成 MP4 到「下載」）' };
    if (recording.state === 'saving') return { state: 'saving', text: '⏳ 存檔中', title: '正在合成影片…' };
    if (recording.state === 'countdown') return { state: 'countdown', text: recording.count > 0 ? `⏱ ${recording.count}` : '⏺ 開始', title: '倒數中，再按一次（或 F9）取消' };
    return { state: 'recording', text: `⏹ ${formatElapsed(Date.now() - recording.startedAt)}`, title: '停止錄影並存檔（F9）' };
  };
  const renderRecordButton = () => {
    const button = document.querySelector(`#${BAR_ID} .pa-bt-record`);
    if (!button) return;
    const view = recordingView(recordings.get(shown.id));
    if (button.dataset.state !== view.state) button.dataset.state = view.state;
    if (button.textContent !== view.text) button.textContent = view.text;
    if (button.title !== view.title) button.title = view.title;
  };
  window.__paRecordingChanged = ({ id, state, elapsedMs }) => {
    if (state === 'idle') recordings.delete(id);
    else recordings.set(id, { state, startedAt: Date.now() - elapsedMs });
    renderRecordButton();
  };
  // 切到某個瀏覽器時問一次它有沒有在錄（例如 Claude 在背景開始錄的）
  const syncRecordingOf = async (id) => {
    if (!CAN_RECORD) return;
    const elapsedMs = await invoke('browser_record_status', { id }).catch(() => null);
    if (elapsedMs == null) {
      if (recordings.get(id)?.state === 'recording') recordings.delete(id);
    } else if (recordings.get(id)?.state === 'countdown') {
      clearTimeout(recordings.get(id).timer);
      recordings.set(id, { state: 'recording', startedAt: Date.now() - elapsedMs });
    } else if (!recordings.has(id)) {
      recordings.set(id, { state: 'recording', startedAt: Date.now() - elapsedMs });
    }
    renderRecordButton();
  };
  const showCountdown = ({ id, count }) => invoke('browser_countdown', { id, count }).catch(() => {});
  const cancelCountdown = (id) => {
    clearTimeout(recordings.get(id)?.timer);
    recordings.delete(id);
    showCountdown({ id, count: 0 });
    renderRecordButton();
  };
  const startRecording = (id) =>
    invoke('browser_record_start', { id }).catch((error) => {
      recordings.delete(id);
      renderRecordButton();
      window.__paDownloadNotice?.({ path: '', success: false, kind: 'recording', error: String(error) });
    });
  // 倒數 3、2、1：每秒換一次數字，數完拿掉數字再開始錄
  const tick = ({ id, count }) => {
    if (count === 0) {
      showCountdown({ id, count: 0 });
      recordings.set(id, { state: 'countdown', count: 0, timer: setTimeout(() => startRecording(id), COUNTDOWN_CLEAR_MS) });
      return renderRecordButton();
    }
    showCountdown({ id, count });
    recordings.set(id, { state: 'countdown', count, timer: setTimeout(() => tick({ id, count: count - 1 }), SECOND_MS) });
    renderRecordButton();
  };
  const toggleRecording = () => {
    const id = shown.id;
    if (id == null) return;
    const state = recordings.get(id)?.state;
    if (state === 'saving') return;
    if (state === 'countdown') return cancelCountdown(id);
    // 存好或失敗的提示由 Rust 送（__paDownloadNotice），Claude 停止的也一樣
    if (state === 'recording') return invoke('browser_record_stop', { id }).catch(() => {});
    // 錄的是這一組的目前分頁：先切到正在看的那一頁
    if (shown.tab != null && groupOf(id)?.active !== shown.tab) invoke('browser_tab_switch', { id, tab: shown.tab }).catch(() => {});
    tick({ id, count: COUNTDOWN_FROM });
  };
  // F9：正在看某個瀏覽器時才有用
  // 快捷鍵是哪個瀏覽器按的（id）：不是這裡在看的那個（例如彈出視窗裡按的）就不管
  window.__paRecordHotkey = (id = null) => CAN_RECORD && shown.id != null && (id == null || id === shown.id) && toggleRecording();
  if (CAN_RECORD) {
    window.addEventListener(
      'keydown',
      (event) => {
        if (event.key !== RECORD_HOTKEY || event.repeat || shown.id == null) return;
        event.preventDefault();
        event.stopPropagation();
        toggleRecording();
      },
      true,
    );
  }

  const barOf = () =>
    document.getElementById(BAR_ID) ??
    (() => {
      const bar = document.createElement('div');
      bar.id = BAR_ID;
      const button = ({ text, title, onClick }) => {
        const el = document.createElement('button');
        el.type = 'button';
        el.textContent = text;
        el.title = title;
        el.addEventListener('click', onClick);
        return el;
      };
      const input = document.createElement('input');
      input.placeholder = '輸入網址或要搜尋的字，按 Enter';
      input.spellcheck = false;
      input.addEventListener('keydown', async (event) => {
        event.stopPropagation();
        if (event.key !== 'Enter' || !input.value.trim() || shown.id == null) return;
        input.value = await invoke('browser_navigate', { id: shown.id, tab: shown.tab, url: input.value });
        input.blur();
      });
      input.addEventListener('focus', () => input.select());
      const history = (action) => () => shown.id != null && invoke('browser_history', { id: shown.id, tab: shown.tab, action });
      const nav = document.createElement('div');
      nav.className = 'pa-bt-nav';
      bar.append(nav);
      nav.append(
        button({ text: '←', title: '上一頁', onClick: history('back') }),
        button({ text: '→', title: '下一頁', onClick: history('forward') }),
        button({ text: '⟳', title: '重新整理', onClick: history('reload') }),
        button({
          text: '🏠',
          title: '回首頁（Google，方便登入）',
          onClick: () => shown.id != null && invoke('browser_navigate', { id: shown.id, tab: shown.tab, url: HOME_URL }),
        }),
        window.__paVoiceField?.withMic(input) ?? input,
      );
      // 框選／點元素的按鈕（browser-select.js）
      window.__paBrowserSelect?.attach(nav);
      nav.append(button({ text: '↗', title: '彈出成獨立視窗（可以拖到別的螢幕；歸屬不變）', onClick: () => shown.id != null && popOut({ id: shown.id }) }));
      if (CAN_RECORD) {
        const record = button({ text: '⏺', title: '錄影（F9；只錄網頁內容，存成 MP4 到「下載」）', onClick: toggleRecording });
        record.className = 'pa-bt-record';
        nav.append(record);
      }
      document.body.append(bar);
      return bar;
    })();

  // 正在看的那一組與分頁；換了網址列要換成那一頁的網址
  const shown = { id: null, tab: null };
  const syncUrl = () => {
    const input = document.querySelector(`#${BAR_ID} input`);
    if (!input || shown.id == null || document.activeElement === input) return;
    const group = groupOf(shown.id);
    const url = tabOf({ id: shown.id, tab: shown.tab ?? group?.active })?.url ?? '';
    if (input.value !== url) input.value = url;
  };

  // 只在位置或顯示狀態變了才通知 Rust
  const placed = { key: '' };
  const place = (next) => {
    const key = JSON.stringify(next);
    if (key === placed.key) return;
    placed.key = key;
    invoke('browser_place', next).catch(() => {
      placed.key = '';
    });
  };
  const HIDE_ALL = { id: null, tab: null, x: 0, y: 0, width: 0, height: 0 };

  // 網頁是原生視窗，永遠蓋在畫面最上面：外觀面板、選單、確認視窗這些浮在上面的東西會被它擋住。
  // 有浮層跟網頁區域重疊時先把網頁藏起來，浮層關掉再放回來
  const OVERLAY_SELECTOR = '#pa-term-bg-popover, #pa-desktop-confirm, #pa-bmad-popover, #pa-shell-popover, #pa-html-ask-pop, #pa-ask-me-pop, #pa-browser-ask-pop, [role="dialog"], [data-testid*="modal"], [role="menu"], [role="listbox"]';
  // 浮層蓋住網頁時：先把網頁拍成一張圖放在原位（HTML 的圖片能被浮層蓋在上面），再藏起原生網頁；
  // 看起來網頁還在、只是暫時不動。浮層關掉就換回真的網頁。拍照失敗（Mac 還沒支援）就只能先藏起來
  // prefetch：使用者按下去的瞬間（浮層還沒開）先拍一張，浮層一出現就能立刻換上，網頁不會閃一下
  const frozen = { image: null, url: null, isWanted: false, isPending: false, prefetch: null, lastPrefetch: 0 };
  const PREFETCH_FRESH_MS = 2500;
  const PREFETCH_GAP_MS = 1500;
  const prefetchSnapshot = async () => {
    const id = shown.id;
    if (id == null || frozen.image || frozen.isPending) return;
    try {
      const png = new Uint8Array(await invoke('browser_capture', { id }));
      frozen.prefetch = { id, png, at: Date.now() };
    } catch {
      frozen.prefetch = null;
    }
  };
  const unfreeze = () => {
    frozen.isWanted = false;
    frozen.prefetch = null;
    if (!frozen.image) return;
    frozen.image.remove();
    URL.revokeObjectURL(frozen.url);
    Object.assign(frozen, { image: null, url: null });
  };
  const showFrozen = ({ png, area }) => {
    frozen.url = URL.createObjectURL(new Blob([png], { type: 'image/png' }));
    frozen.image = Object.assign(document.createElement('img'), { src: frozen.url });
    Object.assign(frozen.image.style, { position: 'fixed', zIndex: 50, pointerEvents: 'none', left: `${area.left}px`, top: `${area.top}px`, width: `${area.right - area.left}px`, height: `${area.bottom - area.top}px` });
    document.body.append(frozen.image);
  };
  const freeze = async ({ id, area }) => {
    frozen.isWanted = true;
    if (frozen.image || frozen.isPending) return;
    // 有剛拍好的就直接用：換圖與藏網頁在同一個畫面更新裡完成，不會閃
    const ready = frozen.prefetch && frozen.prefetch.id === id && Date.now() - frozen.prefetch.at < PREFETCH_FRESH_MS ? frozen.prefetch : null;
    if (ready) {
      showFrozen({ png: ready.png, area });
      place(HIDE_ALL);
      return;
    }
    frozen.isPending = true;
    try {
      const png = new Uint8Array(await invoke('browser_capture', { id }));
      if (frozen.isWanted) showFrozen({ png, area });
    } catch {
      // 拍不到就只藏
    } finally {
      frozen.isPending = false;
    }
    if (frozen.isWanted) place(HIDE_ALL);
  };
  const isCoveredByOverlay = ({ left, top, right, bottom }) =>
    [...document.querySelectorAll(OVERLAY_SELECTOR)].some((element) => {
      const box = element.getBoundingClientRect();
      return box.width > 0 && box.height > 0 && box.left < right && box.right > left && box.top < bottom && box.bottom > top;
    });

  // 現在要放哪一頁、放在哪：檔案面板檢視區的瀏覽器分頁（git.js 算好位置）
  const displayTarget = () => (document.hidden ? null : window.__paBrowserDock?.slot() ?? null);

  const sync = () => {
    syncPopOwners();
    // 保底：Rust 會主動通知，這只是偶爾對一次（例如網頁用 pushState 換網址）
    if (Date.now() - groups.last >= TABS_POLL_MS) refreshGroups();
    const target = displayTarget();
    const bar = document.getElementById(BAR_ID);
    if (target && popped.has(target.id)) {
      Object.assign(shown, { id: null, tab: null });
      if (bar) bar.style.display = 'none';
      window.__paBrowserSelect?.layout(null);
      const note = poppedNoteOf();
      note.dataset.id = String(target.id);
      note.querySelector('p').textContent = poppedTextOf(target.id);
      const { rect } = target;
      Object.assign(note.style, { display: 'flex', left: `${rect.left}px`, top: `${rect.top}px`, width: `${rect.width}px`, height: `${rect.height}px` });
      if (placed.key) place(HIDE_ALL);
      return;
    }
    hidePoppedNote();
    if (!target) {
      Object.assign(shown, { id: null, tab: null });
      if (bar) bar.style.display = 'none';
      window.__paBrowserSelect?.layout(null);
      if (placed.key) place(HIDE_ALL);
      return;
    }
    const { rect } = target;
    const shownBar = barOf();
    const barHeight = NAV_HEIGHT;
    Object.assign(shownBar.style, {
      display: 'flex',
      left: `${rect.left}px`,
      top: `${rect.top}px`,
      width: `${rect.width}px`,
    });
    if (shown.id !== target.id || shown.tab !== target.tab) {
      const isNewGroup = shown.id !== target.id;
      Object.assign(shown, { id: target.id, tab: target.tab });
      shownBar.querySelector('input').value = '';
      syncUrl();
      if (isNewGroup) syncRecordingOf(target.id);
    }
    renderRecordButton();
    const zoom = pageZoom();
    // 網頁下面留一條對話列給「送給 Claude」（browser-select.js）
    const bottomHeight = window.__paBrowserSelect?.BOTTOM_HEIGHT ?? 0;
    const webArea = { left: rect.left, top: rect.top + barHeight, right: rect.right, bottom: rect.bottom - bottomHeight };
    window.__paBrowserSelect?.layout({ id: target.id, rect, webArea, targetAgent: target.claudeId });
    if (isCoveredByOverlay(webArea)) return freeze({ id: target.id, area: webArea });
    unfreeze();
    place({
      id: target.id,
      tab: target.tab,
      x: Math.round(rect.left * zoom),
      y: Math.round((rect.top + barHeight) * zoom),
      width: Math.round(rect.width * zoom),
      height: Math.round(Math.max(0, rect.height - barHeight - bottomHeight) * zoom),
    });
  };

  // 在某個 session 開一個新分頁（還沒有自己的一組就開一組）並在它的檢視區開成分頁、切過去；owner 是 null 就開一組不屬於任何 session 的
  const newTab = async ({ owner = null, url = null }) => {
    const opened = await invoke('browser_tab_new_for', { owner, url });
    await refreshGroups();
    if (owner != null) app().dockBrowser?.open({ agentId: owner, id: opened.id, tab: opened.tab });
    return opened;
  };

  // 內建瀏覽器下載完成（downloads.rs）、錄影存好（recording.rs）：畫面最上方置中提示（右下角會被網頁蓋住），可以在資料夾中顯示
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
  // 分頁有變（開、關、切換、換網址或標題、整組收掉）：重抓分組、網頁重新放
  window.__paBrowserTabsChanged = () => {
    placed.key = '';
    refreshGroups();
  };

  // 給檔案面板（git.js）、工作區相容層（page-view.js）、公開網址等：分組、開新分頁、關分頁、換主人
  window.__paBrowserApi = {
    groups: () => groups.list,
    ids: () => groups.list.map((group) => group.id),
    groupOf,
    tabOf,
    tabLabel,
    ownedBy,
    ownerOf: (id) => groupOf(id)?.owner ?? null,
    newTab,
    closeTab: ({ id, tab }) => invoke('browser_tab_close', { id, tab }),
    // 使用者選了這一頁：變成這一組的目前分頁（之後 Claude 也操作這一頁，跟以前在分頁列點一下一樣）
    selectTab: ({ id, tab }) => groupOf(id)?.active !== tab && invoke('browser_tab_switch', { id, tab }).catch(() => {}),
    setOwner: ({ id, owner }) => invoke('browser_set_owner', { id, owner }).then(refreshGroups),
    popOut: (id) => popOut({ id }),
    refresh: refreshGroups,
  };

  const createButton = () => {
    const button = document.createElement('button');
    button.id = BUTTON_ID;
    button.type = 'button';
    button.title = '在這個 session 開一個瀏覽器分頁（開在「📁 檔案」的「🌐 瀏覽器」；登入狀態共用並會保留，Claude 也能操作）';
    button.setAttribute('aria-label', '內建瀏覽器');
    button.textContent = '🌐';
    button.addEventListener('click', () => {
      const agentId = app().terminalState().shownAgentId;
      if (agentId == null) return window.__paUi?.notice({ title: '先開一個 session', lines: ['瀏覽器分頁屬於某個 session：先切到一個 Claude，再按 🌐。'] });
      newTab({ owner: agentId }).catch((error) => window.__paDownloadNotice?.({ path: '', success: false, kind: 'error', error: `開不了分頁：${window.__paUi.friendlyError(error)}` }));
    });
    return button;
  };

  // 放在「>_」後面；React 重畫整列時會被拿掉，再補回去
  const ensureButton = () => {
    const shellButton = document.getElementById(SHELL_BUTTON_ID);
    if (!shellButton || shellButton.nextElementSibling?.id === BUTTON_ID) return;
    document.getElementById(BUTTON_ID)?.remove();
    shellButton.after(createButton());
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    const isScheduled = { value: false };
    new MutationObserver(() => {
      if (isScheduled.value) return;
      isScheduled.value = true;
      requestAnimationFrame(() => {
        isScheduled.value = false;
        ensureButton();
        if (shown.id != null) sync();
      });
    }).observe(document.body, { subtree: true, childList: true });
    // 只有按到「可能打開浮層」的按鈕才預拍（網頁工具列與對話列自己的按鈕不算），而且兩次之間至少隔一段時間：
    // 每點一下都截圖、壓 PNG、傳幾 MB 太浪費
    document.addEventListener(
      'pointerdown',
      (event) => {
        const target = event.target instanceof Element ? event.target : null;
        const isTrigger = target?.closest('button, [role="button"], select, summary') && !target.closest(`#${BAR_ID}, #pa-browser-composer`);
        if (!isTrigger || Date.now() - frozen.lastPrefetch < PREFETCH_GAP_MS) return;
        frozen.lastPrefetch = Date.now();
        prefetchSnapshot();
      },
      true,
    );
    window.__paEvery(sync, SYNC_MS);
    invoke('browser_popped').then((ids) => ids.forEach((id) => popped.add(id))).catch(() => {});
    refreshGroups();
    // 頁面重新整理前先把網頁藏起來，免得蓋在載入畫面上
    window.addEventListener('pagehide', () => invoke('browser_place', HIDE_ALL));
    ensureButton();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
