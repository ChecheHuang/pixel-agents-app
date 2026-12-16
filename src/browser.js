// 內建瀏覽器的頁面端（Rust 端見 browser.rs）：
// - 「>_」旁邊多一顆「🌐」：開一個新的瀏覽器角色（不跑 Claude 的 PTY），可以同時有好幾個，名字是「瀏覽器」「瀏覽器 2」…
// - 看某個瀏覽器角色時，在它的終端機位置上方放分頁列與網址列，網頁（原生子 webview）蓋在終端機上；看別的 agent 就藏起來
// - 每個瀏覽器有一排分頁（像 Chrome）：「＋」開新分頁、每個分頁有自己的「✕」；網頁要求開新視窗（target=_blank）也開成新分頁
// - agent 用 MCP 開網頁時切到那個瀏覽器角色（__paBrowserReveal）；要開新的就由這裡開角色再回報 id（__paBrowserCreate）
// - 角色被關掉就把它的網頁收掉
// - 網址列旁的「⏺」錄影（Rust 端見 recording.rs，只有 Windows）：先倒數 3、2、1，錄影中變紅並計時，再按一次停止，存好跳提示；
//   快捷鍵 F9（焦點在網頁裡時由 Rust 攔下轉過來）
// - 網址列旁的「↗」或把分頁拖出主視窗，把瀏覽器彈出成獨立視窗（browser.rs 的 browser_popout），原位置改顯示「在獨立視窗」與「放回」；
//   彈出只換顯示位置、不改歸屬：綁在某個 session 工作區的仍只給那個 session，沒綁的才是所有 session 共用
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BROWSER_NAME = '瀏覽器';
  const BUTTON_ID = 'pa-browser-button';
  const SHELL_BUTTON_ID = 'pa-shell-button';
  const BAR_ID = 'pa-browser-bar';
  const POPPED_ID = 'pa-browser-popped';
  const RESIZE_HANDLE = '[title="Drag to resize"], [title="拖曳調整大小"]';
  const ZOOM_KEY = 'pixel-agents-app:page-zoom';
  // 跟 browser.rs 的 HOME_URL 一樣
  const HOME_URL = 'https://www.google.com/';
  // 網址列那一排與分頁列那一排各自的高度；網頁放在這兩排下面
  const NAV_HEIGHT = 34;
  const TABS_HEIGHT = 30;
  const BAR_HEIGHT = NAV_HEIGHT + TABS_HEIGHT;
  // 分頁的開關、切換、換網址或標題，Rust 都會主動通知（__paBrowserTabsChanged）；輪詢只是保底（例如網頁用 pushState 換網址）
  const TABS_POLL_MS = 5000;
  const SYNC_MS = 150;
  // 角色剛開時名字還沒取好，切過去要等它出現
  const REVEAL_WAIT_MS = 15000;
  const REVEAL_POLL_MS = 300;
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

  // 瀏覽器角色沒有 Claude 對話（沒有 session），名字是「瀏覽器」或「瀏覽器 N」
  const BROWSER_NAME_PATTERN = new RegExp(`^${BROWSER_NAME}( \\d+)?$`);
  const isBrowserAgent = (agentId) =>
    agentId != null && !app().sessionOf(agentId) && BROWSER_NAME_PATTERN.test(app().agentNameOf?.(agentId) ?? '');
  const browserAgentIds = () => app().terminalState().agentIds.filter(isBrowserAgent);
  // 下一個沒人用的名字：瀏覽器、瀏覽器 2、瀏覽器 3…
  const nextBrowserName = () => {
    const used = new Set(browserAgentIds().map((id) => app().agentNameOf(id)));
    const number = [1, ...Array.from({ length: used.size }, (_, i) => i + 2)].find(
      (n) => !used.has(n === 1 ? BROWSER_NAME : `${BROWSER_NAME} ${n}`),
    );
    return number === 1 ? BROWSER_NAME : `${BROWSER_NAME} ${number}`;
  };

  const visibleXterm = () =>
    [...(document.querySelector(RESIZE_HANDLE)?.nextElementSibling?.querySelectorAll('.xterm') ?? [])].find(
      (el) => el.offsetParent !== null,
    ) ?? null;

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 22px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BAR_ID} {
      position: fixed; z-index: 55; height: ${BAR_HEIGHT}px; box-sizing: border-box; display: none; flex-direction: column;
      background: var(--color-bg, #1e1e2e); border-bottom: 2px solid var(--color-border, #4a4a6a);
      font-family: system-ui, sans-serif; font-size: 14px;
    }
    /* 全域的像素字型規則會直接套到每個元素上，只寫在外框不夠：網址、分頁標題要用看得清楚的字 */
    #${BAR_ID} * { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; }
    #${BAR_ID} .pa-bt-nav { flex: none; height: ${NAV_HEIGHT}px; box-sizing: border-box; display: flex; align-items: center; gap: 4px; padding: 3px 6px; }
    #${BAR_ID} .pa-bt-tabs { flex: none; height: ${TABS_HEIGHT}px; box-sizing: border-box; display: flex; align-items: stretch; gap: 2px; padding: 4px 6px 0; background: var(--color-bg-dark, #181828); overflow: hidden; }
    #${BAR_ID} .pa-bt-tab { flex: 0 1 180px; min-width: 60px; display: flex; align-items: center; gap: 4px; padding: 0 4px 0 10px; cursor: pointer; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); border-bottom: 0; opacity: .75; }
    #${BAR_ID} .pa-bt-tab[aria-selected="true"] { opacity: 1; background: var(--color-bg, #1e1e2e); border-color: var(--color-accent-bright, #8b7bff); }
    #${BAR_ID} .pa-bt-tab span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${BAR_ID} .pa-bt-tab button, #${BAR_ID} .pa-bt-new { width: 20px; height: 20px; padding: 0; border: 0; background: transparent; font-size: 13px; }
    #${BAR_ID} .pa-bt-new { align-self: center; flex: none; }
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
  const poppedTextOf = (id) => {
    const owner = window.__paWorkspace?.ownerOf(id);
    if (owner == null) return '🪟 這個瀏覽器在獨立視窗裡（所有 session 的 Claude 都會用它）';
    return `🪟 這個瀏覽器在獨立視窗裡（仍只屬於 ${app().agentNameOf?.(owner) ?? `Agent ${owner}`}）`;
  };
  const popOwnerOf = (id) => {
    const name = app().agentNameOf?.(id) ?? '瀏覽器';
    const owner = window.__paWorkspace?.ownerOf(id);
    const ownerName = owner != null ? app().agentNameOf?.(owner) ?? `Agent ${owner}` : null;
    return ownerName ? `${name}｜屬於 ${ownerName}` : `${name}｜所有 session 共用`;
  };
  // 對話列「送給」的選項：所有 Claude session；預設是這個瀏覽器屬於的 session，沒有就是最近看過的 Claude
  const popTargetsOf = (id) => ({
    list: (window.__paBrowserSelect?.claudeAgents() ?? []).map((agentId) => ({ id: agentId, name: app().agentNameOf?.(agentId) ?? `Agent ${agentId}` })),
    preferred: window.__paWorkspace?.ownerOf(id) ?? window.__paBrowserSelect?.defaultTarget() ?? null,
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
        input.value = await invoke('browser_navigate', { id: shown.id, url: input.value });
        input.blur();
      });
      input.addEventListener('focus', () => input.select());
      const history = (action) => () => shown.id != null && invoke('browser_history', { id: shown.id, action });
      const nav = document.createElement('div');
      nav.className = 'pa-bt-nav';
      const tabsRow = document.createElement('div');
      tabsRow.className = 'pa-bt-tabs';
      bar.append(tabsRow, nav);
      nav.append(
        button({ text: '←', title: '上一頁', onClick: history('back') }),
        button({ text: '→', title: '下一頁', onClick: history('forward') }),
        button({ text: '⟳', title: '重新整理', onClick: history('reload') }),
        button({
          text: '🏠',
          title: '回首頁（Google，方便登入）',
          onClick: () => shown.id != null && invoke('browser_navigate', { id: shown.id, url: HOME_URL }),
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

  // 分頁列：向 Rust 要這個瀏覽器的分頁，畫出來；點分頁切換、✕ 關閉、＋ 開新分頁
  const tabsState = { id: null, key: '', last: 0 };
  const renderTabs = async (id) => {
    tabsState.last = Date.now();
    const tabs = await invoke('browser_tabs', { id }).catch(() => null);
    const row = document.querySelector(`#${BAR_ID} .pa-bt-tabs`);
    if (!tabs || !row || shown.id !== id) return;
    const key = JSON.stringify(tabs.map((tab) => [tab.tab, tab.title, tab.url, tab.active]));
    if (key === tabsState.key && tabsState.id === id) return;
    tabsState.key = key;
    tabsState.id = id;
    const labelOf = (tab) => tab.title || (() => { try { return new URL(tab.url).hostname; } catch { return ''; } })() || '新分頁';
    const newButton = document.createElement('button');
    newButton.type = 'button';
    newButton.className = 'pa-bt-new';
    newButton.textContent = '＋';
    newButton.title = '開新分頁';
    newButton.addEventListener('click', () => invoke('browser_tab_new', { id }).then(() => document.querySelector(`#${BAR_ID} .pa-bt-nav input`)?.focus()));
    row.replaceChildren(
      ...tabs.map((tab) => {
        const el = document.createElement('div');
        el.className = 'pa-bt-tab';
        el.setAttribute('aria-selected', String(tab.active));
        el.title = tab.url;
        const close = document.createElement('button');
        close.type = 'button';
        close.textContent = '✕';
        close.title = '關閉這個分頁';
        close.addEventListener('click', (event) => {
          event.stopPropagation();
          invoke('browser_tab_close', { id, tab: tab.tab });
        });
        el.append(Object.assign(document.createElement('span'), { textContent: labelOf(tab) }), close);
        el.addEventListener('click', () => !tab.active && invoke('browser_tab_switch', { id, tab: tab.tab }));
        // 把分頁拖到主視窗外面放開：整個瀏覽器彈出成獨立視窗，開在放開的位置
        el.draggable = true;
        el.addEventListener('dragstart', (event) => event.dataTransfer?.setData('text/plain', tab.url));
        el.addEventListener('dragend', (event) => {
          const isOutside = event.screenX < window.screenX || event.screenX > window.screenX + window.outerWidth || event.screenY < window.screenY || event.screenY > window.screenY + window.outerHeight;
          if (isOutside) popOut({ id, x: event.screenX, y: event.screenY });
        });
        return el;
      }),
      newButton,
    );
  };

  // 正在看的瀏覽器角色；切換時網址列要換成那一個的網址
  const shown = { id: null };
  const showUrlOf = (id) =>
    invoke('browser_current_url', { id }).then((url) => {
      const input = document.querySelector(`#${BAR_ID} input`);
      if (url && input && shown.id === id && document.activeElement !== input) input.value = url;
    });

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
  const HIDE_ALL = { id: null, x: 0, y: 0, width: 0, height: 0 };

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

  // 最後一個分頁被關掉（browser.rs 的 browser_tab_close）：關掉這個瀏覽器角色，回到沒開瀏覽器的狀態；關不掉就開回一個首頁分頁，不留空白瀏覽器
  window.__paBrowserLastTabClosed = (id) => {
    const reopen = () => invoke('browser_tab_new', { id });
    const close = app().closeAgent;
    if (!close) return reopen();
    close(id).catch(reopen);
  };

  // 角色被關掉：網頁一起收掉
  const known = { ids: new Set() };
  const closeRemoved = () => {
    const current = new Set(browserAgentIds());
    [...known.ids].filter((id) => !current.has(id)).forEach((id) => invoke('browser_close', { id }));
    known.ids = current;
  };

  // 現在要把哪個瀏覽器的網頁放在哪裡：看著瀏覽器角色時蓋滿終端機區；看著綁了瀏覽器的 session 且工作區開在「瀏覽器」分頁時放在工作區右邊（workspace.slotOf）
  const displayTarget = (shownAgentId) => {
    if (document.hidden) return null;
    // 首頁 🗂 工作區開著（workspace-home.js）：只放它的瀏覽器分頁，其他的都藏起來
    const home = window.__paWorkspaceHome?.slot();
    if (home !== undefined) return home;
    const xterm = isBrowserAgent(shownAgentId) ? visibleXterm() : null;
    if (xterm) return { id: shownAgentId, rect: (xterm.parentElement ?? xterm).getBoundingClientRect(), claudeId: null };
    const slot = window.__paWorkspace?.slotOf(shownAgentId);
    return slot ? { id: slot.id, rect: slot.rect, claudeId: slot.claudeId } : null;
  };

  const sync = () => {
    closeRemoved();
    syncPopOwners();
    const shownAgentId = app().terminalState().shownAgentId;
    const target = displayTarget(shownAgentId);
    const bar = document.getElementById(BAR_ID);
    if (target && popped.has(target.id)) {
      shown.id = null;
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
      shown.id = null;
      if (bar) bar.style.display = 'none';
      window.__paBrowserSelect?.layout(null);
      if (placed.key) place(HIDE_ALL);
      return;
    }
    const { rect } = target;
    const shownBar = barOf();
    Object.assign(shownBar.style, {
      display: 'flex',
      left: `${rect.left}px`,
      top: `${rect.top}px`,
      width: `${rect.width}px`,
    });
    if (shown.id !== target.id) {
      shown.id = target.id;
      shownBar.querySelector('input').value = '';
      showUrlOf(target.id);
      tabsState.key = '';
      // 換了一個瀏覽器：分頁列馬上重畫，不等保底輪詢
      tabsState.last = 0;
      syncRecordingOf(target.id);
    }
    renderRecordButton();
    if (Date.now() - tabsState.last >= TABS_POLL_MS) renderTabs(target.id);
    const zoom = pageZoom();
    // 網頁下面留一條對話列給「送給 Claude」（browser-select.js）
    const bottomHeight = window.__paBrowserSelect?.BOTTOM_HEIGHT ?? 0;
    const webArea = { left: rect.left, top: rect.top + BAR_HEIGHT, right: rect.right, bottom: rect.bottom - bottomHeight };
    window.__paBrowserSelect?.layout({ id: target.id, rect, webArea, targetAgent: target.claudeId });
    if (isCoveredByOverlay(webArea)) return freeze({ id: target.id, area: webArea });
    unfreeze();
    place({
      id: target.id,
      x: Math.round(rect.left * zoom),
      y: Math.round((rect.top + BAR_HEIGHT) * zoom),
      width: Math.round(rect.width * zoom),
      height: Math.round(Math.max(0, rect.height - BAR_HEIGHT - bottomHeight) * zoom),
    });
  };

  // 開一個新的瀏覽器角色，等它出現後回傳 agentId（官方啟動流程會自動切到它的終端機）
  const launchBrowser = async () => {
    const before = new Set(browserAgentIds());
    await app().launchSpecial?.({ kind: 'browser', name: nextBrowserName() });
    const deadline = Date.now() + REVEAL_WAIT_MS;
    return new Promise((resolve, reject) => {
      const poll = () => {
        const agentId = browserAgentIds().find((id) => !before.has(id));
        if (agentId != null) return resolve(agentId);
        if (Date.now() > deadline) return reject(new Error('等不到新的瀏覽器角色'));
        setTimeout(poll, REVEAL_POLL_MS);
      };
      poll();
    });
  };

  // agent 用瀏覽器工具開網頁：綁在某個 session 的瀏覽器就開那個 session 的工作區「瀏覽器」分頁，沒綁的切到瀏覽器角色
  window.__paBrowserReveal = (id) => {
    if (popped.has(id)) return popOut({ id });
    const owner = window.__paWorkspace?.ownerOf(id);
    if (owner != null) return window.__paWorkspace.reveal({ agentId: owner, mode: 'browser' });
    if (app().terminalState().shownAgentId !== id) app().activateAgent?.(id);
  };
  // owner：Claude session 要的專屬瀏覽器（綁在它的工作區、不出現在外面）；沒有 owner 才是辦公室裡的全局瀏覽器
  window.__paBrowserCreate = (request, owner = null) => {
    // 開角色時 pixel-agents 會切到它；專屬瀏覽器開好後切回使用者原本在看的
    const shownBefore = app().terminalState().shownAgentId;
    return launchBrowser()
      .then((agentId) => {
        if (owner != null) {
          window.__paWorkspace?.adopt({ agentId: owner, browserId: agentId });
          if (shownBefore != null && shownBefore !== agentId) app().activateAgent?.(shownBefore);
        } else {
          // MCP 要的新瀏覽器：順便綁給最近看過的 Claude（它還沒有綁定的話）
          window.__paWorkspace?.autoBind(agentId);
        }
        return invoke('browser_created', { request, agentId });
      })
      .catch(() => {});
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
  // 分頁有變（開、關、切換、載入完成）：網頁要重新放（目前分頁可能換了）、分頁列重畫
  window.__paBrowserTabsChanged = (id) => {
    placed.key = '';
    if (shown.id === id) {
      tabsState.key = '';
      renderTabs(id);
      showUrlOf(id);
    }
  };
  window.__paBrowserLoaded = (id, url) => {
    const input = document.querySelector(`#${BAR_ID} input`);
    if (input && shown.id === id && document.activeElement !== input) input.value = url;
  };

  // 給工作區（page-view.js）用：有哪些瀏覽器、叫什麼名字、開新的
  window.__paBrowserApi = { ids: browserAgentIds, nameOf: (id) => app().agentNameOf?.(id) ?? null, launch: launchBrowser };

  const createButton = () => {
    const button = document.createElement('button');
    button.id = BUTTON_ID;
    button.type = 'button';
    button.title = '開一個新的內建瀏覽器（登入狀態共用並會保留；agent 也能操作）';
    button.setAttribute('aria-label', '內建瀏覽器');
    button.textContent = '🌐';
    button.addEventListener('click', () => launchBrowser().catch(() => {}));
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
    // 頁面重新整理前先把網頁藏起來，免得蓋在載入畫面上
    window.addEventListener('pagehide', () => invoke('browser_place', HIDE_ALL));
    ensureButton();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
