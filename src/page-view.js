// 每個 session 右邊的「工作區」：上方分頁「📄 頁面｜🌐 瀏覽器」。「頁面」是 Claude 用 answer-me-with-html skill 產生的互動 HTML 頁面（下面是這一塊的說明）；
// 「瀏覽器」分頁可以綁一個全局的內建瀏覽器角色進來（網頁蓋在這一塊，網址列與對話列由 browser.js、browser-select.js 畫），
// 同一個瀏覽器同一時間只綁給一個 session；開關、目前分頁、綁定都依 session 記住。（寫在 <app 資料夾>/answer-me-with-html/pages，見 pages.rs）。
// 跟 Claude 搭配使用，所以是「終端機在左、頁面在右」左右並排：終端機容器右邊留出一塊（margin-right），面板放在騰出來的位置，
// 中間一條可以左右拖曳的線調寬度。「☰ 全部頁面」把整個面板切成清單，列出這個 skill 產生過的所有頁面（最新在前）。每個 agent 各自有自己的一排頁面分頁（一頁一個分頁、可關閉、切換時各頁的狀態都保留）。
// Claude 在這個 agent 的終端機印出新頁面的路徑時，自動多一個分頁並切過去（不搶終端機的游標）；頁面被 am patch 改過就即時更新。
// 頁面是互動的（可選項目、寫評論），iframe 開 allow-scripts 但不開 allow-same-origin：獨立來源，碰不到小程式本身。
// 跟 Claude 說話：面板底下有對話列。在頁面上框選一塊畫面、點一個元素、反白一段文字，選到的東西會變成對話列上的小標籤，
// 連同你打字或講的話（也可以語音）、頁面上做的選擇與評論一起送給這個 agent 並按 Enter，不必再走 skill 的「複製回覆」。
// 下載、複製成圖片、列印也由外層代為處理（橋接腳本見 page-bridge.js）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const PANEL_ID = 'pa-pages-panel';
  const SPLITTER_ID = 'pa-pages-splitter';
  const TOGGLE_ID = 'pa-pages-toggle';
  const TERMINAL_CONTAINER = '.absolute.inset-4';
  const REPLY_PREFIX = '# Re:';
  // 回覆最長多少字：頁面內容不一定可信，不讓它一次塞無限長的東西進終端機
  const MAX_MESSAGE_CHARS = 20000;
  const SYNC_MS = 400;
  // 頁面資料夾由 Rust 監看（pages.rs 的 start_watch），有變動會呼叫 __paPagesChanged 馬上重讀；這兩個只是保底的慢輪詢
  const SCAN_MS = 3000;
  const POLL_MS = 15000;
  const PROJECT_SEARCH_MS = 60000;
  const REPLY_SUBMIT_DELAY_MS = 150;
  const TOAST_MS = 2600;
  const SPLITTER_SIZE = 4;
  // 工作區最上面那一列（頁面｜瀏覽器）的高度：瀏覽器分頁的網頁放在它下面
  const MODES_HEIGHT = 34;
  const MIN_PANEL_WIDTH = 360;
  const MIN_TERMINAL_WIDTH = 360;
  // 第一次開時頁面佔終端機區的幾成寬
  const DEFAULT_RATIO = 0.5;
  const WIDTH_KEY = 'pixel-agents-app:pages-width';

  const app = () => window.__pixelAgentsApp;
  // 工作區視窗（workspace_window.rs）：這個視窗只顯示某個 session 的工作區，撐滿整個視窗；
  // seed 是彈出當下主視窗的狀態（開著的頁面分頁、目前分頁、模式、綁的瀏覽器）。主視窗是 null
  const WS = window.__PA_WS ?? null;
  const clamp =({ value, min, max }) => Math.max(min, Math.min(max, value));
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;
  const containerOf = (xterm) => xterm.closest(TERMINAL_CONTAINER) ?? xterm.parentElement?.parentElement ?? null;

  // 橋接腳本在 page-bridge.js；截圖用的 html-to-image 原始碼由 Rust 提供，啟動時要一次，放進每個頁面的 iframe 裡
  const library = { source: '' };
  invoke('html_to_image_source')
    .then((source) => {
      library.source = source;
    })
    .catch(() => {});
  const withBridge = (html) => window.__paPageBridge.withBridge({ html, librarySource: library.source });

  // ---- 狀態 ----

  const readWidth = () => {
    try {
      const stored = Number(localStorage.getItem(WIDTH_KEY));
      return Number.isFinite(stored) && stored > 0 ? stored : null;
    } catch {
      return null;
    }
  };
  const saveWidth = (value) => {
    try {
      localStorage.setItem(WIDTH_KEY, String(Math.round(value)));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };

  // agentId → { isOpen, paths（分頁，依開啟順序）, active, seen（掃到過的路徑，關掉的分頁不會被再次掃進來）, isScanned }
  const agents = new Map();
  // 工作區的開關與目前分頁依 session 記住（重開程式也在）；綁定的瀏覽器是執行中的角色，重開就沒了，不記
  const WORKSPACE_KEY = 'pixel-agents-app:workspace';
  const readWorkspaceStore = () => {
    try {
      return JSON.parse(localStorage.getItem(WORKSPACE_KEY) ?? '{}');
    } catch {
      return {};
    }
  };
  const saveWorkspace = (agentId) => {
    // 工作區視窗跟主視窗共用 localStorage：視窗裡的開關與模式不記，免得蓋掉主視窗的
    if (WS) return;
    const state = stateOf(agentId);
    try {
      localStorage.setItem(WORKSPACE_KEY, JSON.stringify({ ...readWorkspaceStore(), [app().keyOf(agentId)]: { isOpen: state.isOpen, mode: state.mode } }));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };
  const stateOf = (agentId) => {
    if (!agents.has(agentId)) {
      const saved = readWorkspaceStore()[app().keyOf(agentId)] ?? {};
      agents.set(agentId, { isOpen: Boolean(saved.isOpen), mode: ['browser', 'share'].includes(saved.mode) ? saved.mode : 'pages', paths: [], active: null, seen: new Set(), isScanned: false, attachments: [], remarks: new Map(), sentRemarks: new Set(), replyCount: '', draft: '' });
      // 工作區視窗：接著用主視窗彈出時的分頁與模式（公開網址面板留在主視窗）
      if (WS && agentId === WS.agent) {
        const seed = WS.seed ?? {};
        const paths = Array.isArray(seed.paths) ? seed.paths.filter((path) => typeof path === 'string') : [];
        Object.assign(agents.get(agentId), { isOpen: true, mode: seed.mode === 'browser' ? 'browser' : 'pages', paths, active: paths.includes(seed.active) ? seed.active : paths.at(-1) ?? null, seen: new Set(paths) });
        paths.forEach((path) => loadPage(path));
      }
    }
    return agents.get(agentId);
  };
  // session（agentId）→ 綁在它右邊的全局瀏覽器角色（browserId）；一個瀏覽器只綁給一個 session
  const bindings = new Map();
  const browserApi = () => window.__paBrowserApi ?? null;
  const bindingOf = (agentId) => bindings.get(agentId) ?? null;
  const ownerOf = (browserId) => [...bindings].find(([, id]) => id === browserId)?.[0] ?? null;
  // 專屬瀏覽器：browserId → 它專屬的 session。專屬的只存在那個 session 的工作區裡（左邊卡片隱藏）；
  // 「變成全局」就是把它從這裡拿掉（卡片出現在外面）。綁到別的 session、換成別的瀏覽器、解除綁定，都等於放手變全局
  const owned = new Map();
  const isOwnedBrowser = (browserId) => owned.has(browserId);
  // 工作區視窗：接著用主視窗綁好的瀏覽器（不然切到瀏覽器分頁會再開一個新的）
  if (WS?.seed?.browser != null) {
    bindings.set(WS.agent, WS.seed.browser);
    if (WS.seed.isOwned) owned.set(WS.seed.browser, WS.agent);
  }
  const bind = ({ agentId, browserId }) => {
    const previous = bindings.get(agentId);
    if (previous != null && previous !== browserId) owned.delete(previous);
    [...bindings].forEach(([claudeId, id]) => {
      if (id === browserId && claudeId !== agentId) {
        bindings.delete(claudeId);
        owned.delete(browserId);
      }
    });
    if (browserId == null) bindings.delete(agentId);
    else bindings.set(agentId, browserId);
    touch();
    relayBinding(agentId);
  };
  // 工作區彈出到獨立視窗的 session（主視窗用；Rust 用 __paWorkspacePopped 通知）
  const poppedAgents = new Set();
  const isPoppedOut = (agentId) => !WS && poppedAgents.has(agentId);
  // 主視窗與工作區視窗各自記著綁定：彈出中的 session 換了綁定就告訴另一邊（workspace_binding），另一邊用 syncBinding 套用、不再轉回來
  function relayBinding(agentId) {
    const isShared = WS ? agentId === WS.agent : poppedAgents.has(agentId);
    if (!isShared) return;
    const browserId = bindings.get(agentId) ?? null;
    invoke('workspace_binding', { agent: agentId, browser: browserId, owned: browserId != null && owned.has(browserId) }).catch(() => {});
  }
  const syncBinding = ({ agentId, browserId, isOwned }) => {
    [...bindings].filter(([claudeId, id]) => id === browserId && claudeId !== agentId).forEach(([claudeId]) => bindings.delete(claudeId));
    const previous = bindings.get(agentId);
    if (previous != null && previous !== browserId) owned.delete(previous);
    if (browserId == null) bindings.delete(agentId);
    else bindings.set(agentId, browserId);
    if (browserId != null && isOwned) owned.set(browserId, agentId);
    touch();
  };
  // 路徑 → { title, signature, html, error }
  const pageCache = new Map();
  // `${agentId}|${path}` → iframe；每個分頁各留一個，切換分頁不會讓頁面重新載入、使用者寫到一半的評論也還在
  const frames = new Map();
  // 資料夾裡已經有的頁面（第一次列出時記下，之後出現的才是「新頁面」）
  const knownPages = { paths: null, list: [] };
  const ui = { width: readWidth(), isDirty: true, lastPoll: 0, lastScan: 0, lastNewPages: 0, isListOpen: false, panel: null, splitter: null, baseTop: 0, fullRight: 0, fullWidth: 0 };
  const touch = () => {
    ui.isDirty = true;
  };
  const shownAgentId = () => app().terminalState().shownAgentId;
  // Rust 通知頁面資料夾有變動：下一次同步就重列資料夾、重讀開著的頁面
  window.__paPagesChanged = () => {
    ui.lastNewPages = 0;
    ui.lastPoll = 0;
  };

  // ---- 提示 ----

  let toastTimer = null;
  const showToast = (text) => {
    const toast = document.getElementById('pa-pages-toast') ?? Object.assign(document.createElement('div'), { id: 'pa-pages-toast' });
    toast.textContent = text;
    toast.hidden = false;
    document.body.append(toast);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toast.hidden = true;
    }, TOAST_MS);
  };

  // ---- 讀頁面 ----

  const titleOf = (path) => pageCache.get(path)?.title || path.split(/[\\/]/).pop();

  // 檔案沒變（簽章一樣）Rust 只回 unchanged；檔案不在了（被新頁面取代、被清掉）就把所有 agent 的這個分頁拿掉
  const loadPage = async (path) => {
    const known = pageCache.get(path)?.signature ?? null;
    try {
      const answer = await invoke('page_read', { path, known });
      if (answer.unchanged) return;
      pageCache.set(path, { title: answer.title, signature: answer.signature, html: answer.html, error: null });
    } catch (error) {
      if (String(error).includes('找不到')) {
        agents.forEach((_state, agentId) => closeTab({ agentId, path }));
        return;
      }
      pageCache.set(path, { title: '', signature: null, html: '', error: String(error) });
    }
    touch();
  };

  // ---- 分頁 ----

  const addPage = ({ agentId, path, isOpen }) => {
    const state = stateOf(agentId);
    state.seen.add(path);
    if (!state.paths.includes(path)) state.paths.push(path);
    state.active = path;
    if (isOpen) {
      state.isOpen = true;
      // 新開的頁面要看得到：切到「頁面」分頁、清單收起來
      state.mode = 'pages';
      ui.isListOpen = false;
      saveWorkspace(agentId);
    }
    touch();
    loadPage(path);
  };

  function closeTab({ agentId, path }) {
    const state = stateOf(agentId);
    state.paths = state.paths.filter((candidate) => candidate !== path);
    if (state.active === path) state.active = state.paths.at(-1) ?? null;
    const key = `${agentId}|${path}`;
    frames.get(key)?.remove();
    frames.delete(key);
    touch();
  }

  const setOpen = ({ agentId, isOpen }) => {
    stateOf(agentId).isOpen = isOpen;
    ui.isListOpen = false;
    saveWorkspace(agentId);
    touch();
    sync();
  };
  const setMode = ({ agentId, mode }) => {
    stateOf(agentId).mode = mode;
    saveWorkspace(agentId);
    touch();
    sync();
    // 切到「瀏覽器」時，這個 session 還沒有瀏覽器就直接開一個專屬的（不用再自己選、綁）
    if (mode === 'browser' && bindingOf(agentId) == null) openDedicatedBrowser(agentId);
  };

  // 整個工作區彈出成獨立視窗（workspace_window.rs）：把現在的分頁、模式、綁的瀏覽器帶過去
  const popOut = (agentId) => {
    const state = stateOf(agentId);
    const browserId = bindingOf(agentId);
    const seed = { paths: state.paths, active: state.active, mode: state.mode, browser: browserId, isOwned: browserId != null && isOwnedBrowser(browserId), name: app().agentNameOf?.(agentId) ?? '' };
    invoke('workspace_popout', { agent: agentId, seed }).catch((error) => showToast(`彈出視窗失敗：${window.__paUi.friendlyError(error)}`));
  };
  window.__paWorkspacePopped = (agentId, isPopped) => {
    if (isPopped) poppedAgents.add(agentId);
    else poppedAgents.delete(agentId);
    touch();
    sync();
  };
  if (!WS) {
    invoke('workspace_popped')
      .then(({ agents: ids }) => ids.forEach((agentId) => poppedAgents.add(agentId)))
      .catch(() => {});
  }

  // 終端機裡的頁面路徑被點到（page-links.js）
  app().openPage = (path) => {
    const agentId = shownAgentId();
    if (agentId == null) return;
    addPage({ agentId, path, isOpen: true });
    sync();
  };

  // ---- 掃終端機：Claude 印出新頁面路徑就多一個分頁 ----

  // 只看正在顯示的 agent（沒有辦法從畫面上對到其他 agent 的終端機）。第一次掃到這個 agent 時，緩衝區裡的舊路徑只加進分頁、不自動展開；
  // 之後才出現的新路徑才展開並切過去
  // 終端機有新輸出才需要再掃（xterm 的 onWriteParsed 標記）；閒置時不用每次掃 400 行。舊版 xterm 沒有這個事件就照舊每次都掃
  const watchedTerminals = new WeakSet();
  const dirtyTerminals = new WeakSet();
  const hasNewOutput = (terminal) => {
    if (typeof terminal.onWriteParsed !== 'function') return true;
    if (!watchedTerminals.has(terminal)) {
      watchedTerminals.add(terminal);
      terminal.onWriteParsed(() => dirtyTerminals.add(terminal));
      return true;
    }
    const isDirty = dirtyTerminals.has(terminal);
    dirtyTerminals.delete(terminal);
    return isDirty;
  };

  const scanTerminal = () => {
    const agentId = shownAgentId();
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf?.(xterm) : null;
    if (agentId == null || !terminal || !window.__paPageLinks) return;
    const state = stateOf(agentId);
    // 第一次看這個 agent 一定要掃（把它以前做的頁面找出來）；之後沒有新輸出就跳過
    const isNew = hasNewOutput(terminal);
    if (state.isScanned && !isNew) return;
    const fresh = window.__paPageLinks.pathsIn(terminal).filter((path) => !state.seen.has(path));
    fresh.forEach((path) => addPage({ agentId, path, isOpen: state.isScanned }));
    state.isScanned = true;
  };

  // ---- 看資料夾：有新頁面檔案出現就開 ----

  // 終端機文字不可靠（Claude 的畫面會自己在固定位置斷行、視窗寬度一變又重排），所以直接看頁面資料夾：
  // 第一次列出時記下現有的頁面；之後多出來的檔案，就是 Claude 剛產生的，開在「正在顯示的 agent」身上
  // （同時有好幾個 agent 各自在產頁面時可能歸錯，歸錯的可以關掉，或到「☰ 全部頁面」重開）
  // 有頁面還沒記錄是哪個專案產生的（以前的頁面、或 skill 沒記到）：請 Rust 去 Claude 的對話紀錄找。
  // 紀錄可能有好幾百 MB，同一時間只跑一次，而且隔一陣子才再試；找到了就馬上重列
  const projectSearch = { isRunning: false, last: 0 };
  const findProjects = async (pages) => {
    if (projectSearch.isRunning || Date.now() - projectSearch.last < PROJECT_SEARCH_MS) return;
    if (!pages.some((page) => !page.isProjectChecked)) return;
    projectSearch.isRunning = true;
    projectSearch.last = Date.now();
    try {
      const recorded = await invoke('pages_find_projects');
      if (recorded > 0) window.__paPagesChanged();
    } catch (error) {
      console.warn('找頁面的專案資料夾失敗', error);
    } finally {
      projectSearch.isRunning = false;
    }
  };
  // 開著的 agent 的專案資料夾：Rust 靠這個找各專案的 .answers（新頁面寫在那裡）
  const openFolders = () => {
    const folders = app()
      .terminalState()
      .agentIds.map((agentId) => app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId))
      .filter(Boolean);
    return [...new Set(folders)];
  };
  const pollNewPages = async () => {
    const pages = await invoke('pages_list', { folders: openFolders() }).catch(() => null);
    if (!pages) return;
    pages.forEach((page) => pageCache.set(page.path, { ...(pageCache.get(page.path) ?? { signature: null, html: '', error: null }), title: page.title }));
    const isListChanged = JSON.stringify(pages.map((page) => [page.path, page.modified, page.title])) !== JSON.stringify(knownPages.list.map((page) => [page.path, page.modified, page.title]));
    knownPages.list = pages;
    if (isListChanged) touch();
    findProjects(pages);
    const isFirst = knownPages.paths === null;
    const fresh = pages.filter((page) => !isFirst && !knownPages.paths.has(page.path));
    knownPages.paths = new Set(pages.map((page) => page.path));
    const agentId = shownAgentId();
    if (agentId == null) return;
    // 新頁面依產生順序開（pages_list 是最新在前，反過來）
    fresh.reverse().forEach((page) => addPage({ agentId, path: page.path, isOpen: true }));
    if (fresh.length > 0) sync();
  };

  // ---- 畫面 ----

  const element = ({ tag, className, text, attributes = {} }) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    Object.entries(attributes).forEach(([name, value]) => node.setAttribute(name, value));
    return node;
  };

  // 右鍵選單：開啟、複製路徑、在資料夾中顯示、刪除（移到資源回收筒）。清單的列與分頁都用同一個
  const showPageMenu = ({ event, path }) => {
    event.preventDefault();
    const menu = window.__paGitMenu;
    if (!menu) return;
    // 公開網址（share-panel.js）：分享這一頁給別人看、留言；已經在分享就改成複製網址與停止
    const share = window.__paShare;
    const shared = share?.sharedPage(path) ?? null;
    const shareItems = !share
      ? []
      : shared
        ? [
            { label: '複製分享網址', onClick: () => share.copy(shared.url) },
            { label: '停止分享', onClick: () => share.close(shared.id) },
          ]
        : [{ label: '分享公開網址（別人可以看、可以留言）…', onClick: () => share.sharePage(path) }];
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        {
          label: '開啟',
          onClick: () => {
            const agentId = shownAgentId();
            ui.isListOpen = false;
            if (agentId != null) addPage({ agentId, path, isOpen: true });
            sync();
          },
        },
        { label: '複製路徑', onClick: async () => showToast((await menu.copyText(path)) ? '已複製路徑' : '複製路徑失敗') },
        { label: '在資料夾中顯示', onClick: () => invoke('page_reveal', { path }).catch((error) => showToast(`無法開啟資料夾：${error}`)) },
        ...(shareItems.length ? ['separator', ...shareItems] : []),
        'separator',
        {
          label: '刪除（移到資源回收筒）',
          onClick: async () => {
            try {
              await invoke('page_delete', { path });
              agents.forEach((_state, agentId) => closeTab({ agentId, path }));
              pageCache.delete(path);
              knownPages.list = knownPages.list.filter((page) => page.path !== path);
              touch();
              sync();
              showToast('已移到資源回收筒');
            } catch (error) {
              showToast(`刪除失敗：${window.__paUi.friendlyError(error)}`);
            }
          },
        },
      ],
    });
  };

  // 全部頁面清單：蓋滿面板內容區，點一個就在這個 agent 開成分頁
  const relativeTimeOf = (modified) => {
    const calc = window.__paGitCalc;
    return calc ? calc.relativeTime({ time: Math.floor(modified / 1000), now: Math.floor(Date.now() / 1000) }) : '';
  };
  // 專案資料夾只顯示最後一段（完整路徑放在滑鼠提示）
  const folderNameOf = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
  const renderList = (agentId) => {
    const state = stateOf(agentId);
    const list = ui.host.querySelector('.pa-pg-list') ?? ui.host.appendChild(element({ tag: 'div', className: 'pa-pg-list' }));
    const pages = knownPages.list;
    list.replaceChildren(
      element({ tag: 'div', className: 'pa-pg-list-title', text: pages.length > 0 ? `Claude 用 HTML 回答產生的頁面（${pages.length} 個，最新在前）` : '還沒有頁面。請 Claude「用 HTML 回答」或「畫個圖」，產生後會自動出現。' }),
      ...pages.map((page) => {
        const row = element({ tag: 'button', className: 'pa-pg-item', attributes: { type: 'button', title: `${page.project ? `專案：${page.project}\n檔案：${page.path}` : page.path}\n（可以拖進終端機給 Claude 讀）` } });
        row.append(
          element({ tag: 'span', className: 'pa-pg-item-title', text: page.title }),
          ...(page.project ? [element({ tag: 'span', className: 'pa-pg-item-project', text: `📁 ${folderNameOf(page.project)}` })] : []),
          element({ tag: 'span', className: 'pa-pg-item-meta', text: `${state.paths.includes(page.path) ? '已開啟 · ' : ''}${relativeTimeOf(page.modified)}` }),
        );
        row.addEventListener('contextmenu', (event) => showPageMenu({ event, path: page.path }));
        row.setAttribute('draggable', 'true');
        row.addEventListener('dragstart', (event) => startPageDrag({ event, path: page.path }));
        row.addEventListener('click', () => {
          ui.isListOpen = false;
          addPage({ agentId, path: page.path, isOpen: true });
          sync();
        });
        return row;
      }),
    );
  };

  const ensurePanel = () => {
    if (ui.panel) return ui.panel;
    const panel = element({ tag: 'div', attributes: { id: PANEL_ID } });
    const tabs = element({ tag: 'div', className: 'pa-pg-tabs', attributes: { role: 'tablist' } });
    const allButton = element({ tag: 'button', className: 'pa-pg-btn', text: '☰ 全部頁面', attributes: { type: 'button', title: '列出所有產生過的頁面' } });
    allButton.addEventListener('click', () => {
      ui.isListOpen = !ui.isListOpen;
      touch();
      sync();
    });
    const closeButton = element({ tag: 'button', className: 'pa-pg-btn', text: '✕', attributes: { type: 'button', title: '收起工作區（終端機恢復原本大小）' } });
    closeButton.addEventListener('click', () => {
      if (WS) return void invoke('workspace_popin', { agent: WS.agent }).catch((error) => showToast(`放不回去：${error}`));
      const agentId = shownAgentId();
      if (agentId != null) setOpen({ agentId, isOpen: false });
    });
    if (WS) Object.assign(closeButton, { textContent: '↙ 放回', title: '放回主視窗（關掉這個視窗也一樣）' });
    // ↗：整個工作區（頁面＋瀏覽器）彈出成獨立視窗，可以拖到別的螢幕
    const popButton = element({ tag: 'button', className: 'pa-pg-btn', text: '↗', attributes: { type: 'button', title: '彈出成獨立視窗（頁面＋瀏覽器；可以拖到別的螢幕）' } });
    popButton.addEventListener('click', () => {
      const agentId = shownAgentId();
      if (agentId != null) popOut(agentId);
    });
    popButton.hidden = Boolean(WS);
    // 分享目前這一頁（share-panel.js 的公開網址）：還沒分享就建立並複製網址；已經在分享就複製網址
    const shareButton = element({ tag: 'button', className: 'pa-pg-btn pa-pg-share', text: '🔗 分享', attributes: { type: 'button', title: '把這一頁變成公開網址，貼給別人就能看、也能留言給你' } });
    shareButton.addEventListener('click', async () => {
      const agentId = shownAgentId();
      const path = agentId == null ? null : stateOf(agentId).active;
      if (!path || !window.__paShare) return;
      await window.__paShare.sharePage(path);
      touch();
      sync();
    });
    const header = element({ tag: 'div', className: 'pa-pg-header' });
    header.append(tabs, shareButton, allButton);
    const host = element({ tag: 'div', className: 'pa-pg-host' });
    const composer = element({ tag: 'div', className: 'pa-pg-composer' });
    const chips = element({ tag: 'div', className: 'pa-pg-chips' });
    const input = element({ tag: 'textarea', className: 'pa-pg-input', attributes: { rows: '2', spellcheck: 'false', placeholder: '對 Claude 說…（Enter 送出、Shift+Enter 換行；頁面上的標註在上面的「📌 標註」另外送）' } });
    // 輸入框裡的按鍵不要傳給底下的終端機或 app 的快捷鍵
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        sendToClaude();
      }
    });
    input.addEventListener('input', () => {
      const agentId = shownAgentId();
      if (agentId != null) stateOf(agentId).draft = input.value;
    });
    const micButton = element({ tag: 'button', className: 'pa-pg-btn pa-pg-mic', text: '🎤', attributes: { type: 'button', title: '語音輸入（說完會自動轉成文字）' } });
    micButton.addEventListener('click', toggleVoice);
    const sendButton = element({ tag: 'button', className: 'pa-pg-send', text: '送出', attributes: { type: 'button', title: '送給 Claude（Enter）' } });
    sendButton.addEventListener('click', sendToClaude);
    const row = element({ tag: 'div', className: 'pa-pg-composer-row' });
    row.append(input, micButton, sendButton);
    composer.append(chips, row);
    // 標註：在頁面上框選、點元素、反白文字選到的東西，跟對話列分開，每一則可以各自送，也可以全部一起送
    const annos = element({ tag: 'div', className: 'pa-pg-annos' });
    const annoTitle = element({ tag: 'span', className: 'pa-pg-annos-title' });
    const annoSendAll = element({ tag: 'button', className: 'pa-pg-anno-send', text: '全部送給 Claude', attributes: { type: 'button', title: '把下面每一則標註合成一則訊息送出' } });
    annoSendAll.addEventListener('click', () => {
      const state = stateOf(shownAgentId());
      sendAnnotations({ attachments: [...state.attachments], remarks: unsentRemarks(state) });
    });
    const annoHead = element({ tag: 'div', className: 'pa-pg-annos-head' });
    annoHead.append(annoTitle, annoSendAll);
    const annoList = element({ tag: 'div', className: 'pa-pg-anno-list' });
    annos.append(annoHead, annoList);
    const pagesView = element({ tag: 'div', className: 'pa-ws-pages' });
    pagesView.append(header, host, annos, composer);
    // 工作區最上面一列：分頁（頁面｜瀏覽器）、綁定哪個瀏覽器（瀏覽器分頁才出現）、收起
    const modes = element({ tag: 'div', className: 'pa-ws-modes' });
    // 🔌 公開網址：share-panel.js 那一塊（開著的網址、留言、Dev Tunnels 帳號、轉送連接埠）放進來
    // 公開網址分頁上的標記：開著網址是綠點、有沒看過的訪客留言是數字（share-panel.js 狀態變了會發 pa-share-badges）
    const shareBadges = element({ tag: 'span', className: 'pa-ws-badges' });
    const renderShareBadges = ({ openCount, unreadCount }) =>
      shareBadges.replaceChildren(
        ...(openCount > 0 ? [element({ tag: 'span', className: 'pa-ws-live', attributes: { title: `${openCount} 個公開網址開著，別人連得到` } })] : []),
        ...(unreadCount > 0 ? [element({ tag: 'span', className: 'pa-ws-unread', text: String(unreadCount), attributes: { title: `${unreadCount} 則新的訪客留言` } })] : []),
      );
    if (window.__paShare) {
      renderShareBadges(window.__paShare.badges());
      window.addEventListener('pa-share-badges', (event) => renderShareBadges(event.detail));
    }
    const modeButtons = [['pages', '📄 頁面'], ['browser', '🌐 瀏覽器'], ...(window.__paShare ? [['share', '🔌 公開網址']] : [])].map(([mode, text]) => {
      const button = element({ tag: 'button', className: 'pa-ws-mode', text, attributes: { type: 'button', 'data-mode': mode } });
      if (mode === 'share') button.append(shareBadges);
      button.addEventListener('click', () => {
        const agentId = shownAgentId();
        if (agentId != null) setMode({ agentId, mode });
      });
      return button;
    });
    const bindSelect = element({ tag: 'select', className: 'pa-ws-bind', attributes: { title: '把一個全局的內建瀏覽器綁到這個 session 右邊（同一個瀏覽器同時只會在一個地方顯示）' } });
    bindSelect.addEventListener('change', () => handleBindChange(bindSelect.value));
    modes.append(...modeButtons, bindSelect, element({ tag: 'span', className: 'pa-ws-spacer' }), popButton, closeButton);
    // 瀏覽器分頁沒有綁瀏覽器時的提示；綁了以後網頁（原生子視窗）直接蓋在這一塊上
    const browserView = element({ tag: 'div', className: 'pa-ws-browser' });
    const shareView = element({ tag: 'div', className: 'pa-ws-share' });
    // 主視窗：這個 session 的工作區彈出到獨立視窗時，原位置顯示這一塊
    const poppedView = element({ tag: 'div', className: 'pa-ws-popped' });
    const poppedFront = element({ tag: 'button', text: '🪟 叫到前面', attributes: { type: 'button' } });
    poppedFront.addEventListener('click', () => {
      const agentId = shownAgentId();
      if (agentId != null) popOut(agentId);
    });
    const poppedBack = element({ tag: 'button', text: '↙ 放回這裡', attributes: { type: 'button' } });
    poppedBack.addEventListener('click', () => {
      const agentId = shownAgentId();
      if (agentId != null) invoke('workspace_popin', { agent: agentId }).catch((error) => showToast(`放不回來：${error}`));
    });
    const poppedActions = element({ tag: 'div', className: 'pa-ws-popped-actions' });
    poppedActions.append(poppedFront, poppedBack);
    poppedView.append(element({ tag: 'div', text: '這個 session 的工作區（頁面＋瀏覽器）開在獨立視窗裡。' }), poppedActions);
    panel.append(modes, pagesView, browserView, shareView, poppedView);
    panel.style.display = 'none';
    document.body.append(panel);

    const splitter = element({ tag: 'div', attributes: { id: SPLITTER_ID, role: 'separator', title: '拖曳調整頁面寬度（雙擊還原）' } });
    splitter.style.display = 'none';
    splitter.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      splitter.setPointerCapture(event.pointerId);
      splitter.dataset.dragging = 'true';
      document.body.style.userSelect = 'none';
    });
    splitter.addEventListener('pointermove', (event) => {
      if (splitter.dataset.dragging !== 'true') return;
      ui.width = clamp({ value: ui.fullRight - event.clientX - SPLITTER_SIZE, min: MIN_PANEL_WIDTH, max: Math.max(MIN_PANEL_WIDTH, ui.fullWidth - MIN_TERMINAL_WIDTH - SPLITTER_SIZE) });
      sync();
    });
    const stop = () => {
      if (splitter.dataset.dragging !== 'true') return;
      delete splitter.dataset.dragging;
      document.body.style.userSelect = '';
      if (ui.width) saveWidth(ui.width);
    };
    splitter.addEventListener('pointerup', stop);
    splitter.addEventListener('pointercancel', stop);
    splitter.addEventListener('dblclick', () => {
      ui.width = null;
      saveWidth(0);
      sync();
    });
    document.body.append(splitter);
    Object.assign(ui, { panel, splitter, tabs, host, annos, annoTitle, annoList, annoSendAll, composer, chips, input, micButton, modes, modeButtons, bindSelect, pagesView, browserView, shareView, poppedView, popButton });
    return panel;
  };

  // C:\a\b c.html → file:///C:/a/b%20c.html（file-drop.js 的 pathOfFileUri 會再換回來）
  const fileUriOf = (path) =>
    `file:///${path
      .replaceAll('\\', '/')
      .replace(/^\//, '')
      .split('/')
      .map(encodeURIComponent)
      .join('/')
      .replace(/^([A-Za-z])%3A/, '$1:')}`;
  // 頁面拖進終端機（分頁標籤、全部頁面清單都用）：file-drop.js 認得 text/uri-list 與絕對路徑的 text/plain，會把路徑貼進 Claude 的輸入
  const startPageDrag = ({ event, path }) => {
    event.dataTransfer.effectAllowed = 'copy';
    event.dataTransfer.setData('text/uri-list', fileUriOf(path));
    event.dataTransfer.setData('text/plain', path);
  };
  const renderTabs = (agentId) => {
    const state = stateOf(agentId);
    ui.tabs.replaceChildren(
      ...state.paths.map((path) => {
        const tab = element({ tag: 'div', className: 'pa-pg-tab', attributes: { role: 'tab', 'aria-selected': String(path === state.active), title: `${path}\n（可以拖進終端機給 Claude 讀）`, draggable: 'true' } });
        tab.addEventListener('dragstart', (event) => startPageDrag({ event, path }));
        const close = element({ tag: 'button', className: 'pa-pg-tab-close', text: '✕', attributes: { type: 'button', title: '關閉這個分頁（檔案還在，可從「全部頁面」再開）' } });
        close.addEventListener('click', (event) => {
          event.stopPropagation();
          closeTab({ agentId, path });
          sync();
        });
        tab.append(element({ tag: 'span', className: 'pa-pg-tab-title', text: titleOf(path) }), close);
        tab.addEventListener('contextmenu', (event) => showPageMenu({ event, path }));
        tab.addEventListener('click', () => {
          state.active = path;
          touch();
          sync();
        });
        return tab;
      }),
    );
  };

  // 每個分頁一個 iframe，只顯示目前分頁的；內容變了（簽章不同）才換新的 iframe
  const renderFrames = (agentId) => {
    const state = stateOf(agentId);
    state.paths.forEach((path) => {
      const cached = pageCache.get(path);
      const key = `${agentId}|${path}`;
      const existing = frames.get(key);
      if (!cached || (!cached.html && !cached.error)) return;
      if (existing && existing.dataset.signature === String(cached.signature)) return;
      existing?.remove();
      const frame = element({ tag: 'iframe', className: 'pa-pg-frame', // allow=clipboard-write：頁面（skill 的匯出選單）會先問「有沒有剪貼簿權限」，沒開就把「複製為圖片」停用；實際複製由外層代做
      attributes: { sandbox: 'allow-scripts', allow: 'clipboard-write *', title: cached.title || path } });
      frame.dataset.signature = String(cached.signature);
      frame.dataset.agentId = String(agentId);
      frame.dataset.path = path;
      frame.srcdoc = cached.error ? '' : withBridge(cached.html);
      frames.set(key, frame);
      ui.host.append(frame);
    });
    // 提示文字（讀取失敗、讀取中）；沒有分頁，或按了「☰ 全部頁面」時顯示清單
    ui.host.querySelector('.pa-pg-empty')?.remove();
    const isList = ui.isListOpen || state.paths.length === 0;
    const listEl = ui.host.querySelector('.pa-pg-list');
    if (isList) renderList(agentId);
    if (listEl && !isList) listEl.remove();
    const activeCached = state.active ? pageCache.get(state.active) : null;
    const message = isList ? '' : activeCached?.error ? activeCached.error : !activeCached?.html ? '讀取中…' : null;
    if (message) ui.host.append(element({ tag: 'div', className: 'pa-pg-empty', text: message }));
    ui.host.parentElement.querySelector('.pa-pg-btn:not(.pa-pg-share)').setAttribute('aria-pressed', String(ui.isListOpen));
    // 分享按鈕：目前這一頁有沒有在分享
    const shareButton = ui.host.parentElement.querySelector('.pa-pg-share');
    if (shareButton) {
      const shared = state.active ? window.__paShare?.sharedPage(state.active) : null;
      const label = shared ? '🔗 已分享（看網址）' : '🔗 分享';
      if (shareButton.textContent !== label) shareButton.textContent = label;
      shareButton.hidden = !state.active || !window.__paShare;
      shareButton.title = shared ? `${shared.url}\n按一下看網址、複製或停止分享` : '把這一頁變成公開網址，貼給別人就能看、也能留言給你';
    }
    ui.showComposer = !isList && !message;
    frames.forEach((frame, key) => {
      frame.style.display = key === `${agentId}|${state.active}` && !message && !isList ? 'block' : 'none';
    });
  };

  const render = (agentId) => {
    if (!ui.isDirty) return;
    ui.isDirty = false;
    renderTabs(agentId);
    renderFrames(agentId);
    renderComposer(agentId);
    updateToggle();
  };

  // ---- 工作區：分頁、綁定瀏覽器 ----


  // 綁定選單：現在有哪些瀏覽器、這個 session 綁的是哪個
  // 開一個新的瀏覽器並綁給這個 session；同一個 session 同時只開一個（連點、重畫都不會多開）
  const opening = new Set();
  async function openDedicatedBrowser(agentId) {
    if (opening.has(agentId)) return;
    opening.add(agentId);
    touch();
    try {
      const browserId = await browserApi()?.launch();
      if (browserId != null) {
        bind({ agentId, browserId });
        owned.set(browserId, agentId);
        relayBinding(agentId);
      }
    } catch (error) {
      showToast(`開不了瀏覽器：${error.message ?? error}`);
    } finally {
      opening.delete(agentId);
      touch();
    }
    // 開新瀏覽器角色時小程式會切過去；綁好後切回這個 session
    app().activateAgent?.(agentId);
  }

  const handleBindChange = async (value) => {
    const agentId = shownAgentId();
    if (agentId == null) return;
    if (value === 'new') return openDedicatedBrowser(agentId);
    bind({ agentId, browserId: value === '' ? null : Number(value) });
    sync();
  };

  // 還沒有瀏覽器：開啟中顯示說明，失敗了可以再按一次
  const browserPlaceholder = (agentId) => {
    const box = element({ tag: 'div', className: 'pa-ws-empty' });
    if (opening.has(agentId)) {
      box.textContent = '正在開啟這個 session 專屬的瀏覽器…';
      return box;
    }
    const button = element({ tag: 'button', text: '🌐 開啟這個 session 的瀏覽器', attributes: { type: 'button' } });
    button.addEventListener('click', () => openDedicatedBrowser(agentId));
    box.append(element({ tag: 'div', text: '這個 session 還沒有瀏覽器。' }), button);
    return box;
  };

  const renderWorkspace = (agentId) => {
    const state = stateOf(agentId);
    const api = browserApi();
    // 綁的瀏覽器角色被關掉了就解除
    if (bindings.has(agentId) && api && !api.ids().includes(bindings.get(agentId))) bind({ agentId, browserId: null });
    const isPopped = isPoppedOut(agentId);
    ui.poppedView.style.display = isPopped ? 'flex' : 'none';
    ui.modeButtons.forEach((button) => {
      button.setAttribute('aria-selected', String(button.dataset.mode === state.mode));
      // 工作區視窗沒有公開網址面板（留在主視窗）；彈出中的主視窗只顯示提示
      button.hidden = isPopped || (Boolean(WS) && button.dataset.mode === 'share');
    });
    ui.popButton.hidden = Boolean(WS) || isPopped;
    if (isPopped) {
      [ui.pagesView, ui.browserView, ui.shareView, ui.bindSelect].forEach((view) => (view.style.display = 'none'));
      window.__paShare?.unmount(ui.shareView);
      return;
    }
    ui.pagesView.style.display = state.mode === 'pages' ? 'flex' : 'none';
    ui.browserView.style.display = state.mode === 'browser' ? 'flex' : 'none';
    ui.shareView.style.display = state.mode === 'share' ? 'flex' : 'none';
    if (state.mode === 'share') window.__paShare?.mount(ui.shareView);
    else window.__paShare?.unmount(ui.shareView);
    ui.bindSelect.style.display = state.mode === 'browser' ? 'block' : 'none';
    if (state.mode !== 'browser') return;
    const ids = api?.ids() ?? [];
    const current = bindingOf(agentId);
    const key = `${opening.has(agentId)}|${isOwnedBrowser(current)}|${ids.join(',')}|${ids.map((id) => api.nameOf(id)).join(',')}|${current}|${ids.map((id) => ownerOf(id)).join(',')}`;
    if (ui.bindKey !== key) {
      ui.bindKey = key;
      const option = (value, text, selected = false) => Object.assign(element({ tag: 'option', text }), { value, selected });
      ui.bindSelect.replaceChildren(
        option('', current == null ? '改用別的瀏覽器…' : isOwnedBrowser(current) ? '變成全局瀏覽器（顯示在外面）' : '（解除綁定）', current == null),
        ...ids.map((id) => option(String(id), `${api.nameOf(id) ?? `瀏覽器 ${id}`}${ownerOf(id) != null && ownerOf(id) !== agentId ? '（綁在別的 session，選了會搬過來）' : ''}`, id === current)),
        option('new', '＋ 另外新增一個瀏覽器'),
      );
    }
    // 沒綁瀏覽器：顯示說明；綁了以後這塊是空的，網頁直接蓋在上面
    ui.browserView.replaceChildren(
      ...(current == null ? [browserPlaceholder(agentId)] : []),
    );
  };

  // 給 browser.js：這個 session 的瀏覽器分頁現在顯示在哪裡（沒有顯示就 null）
  const slotOf = (agentId) => {
    if (agentId == null || !ui.panel || ui.panel.style.display === 'none' || isPoppedOut(agentId)) return null;
    const state = stateOf(agentId);
    const browserId = bindingOf(agentId);
    if (!state.isOpen || state.mode !== 'browser' || browserId == null) return null;
    const rect = ui.panel.getBoundingClientRect();
    const top = rect.top + MODES_HEIGHT;
    return { id: browserId, claudeId: agentId, rect: { left: rect.left, top, right: rect.right, bottom: rect.bottom, width: rect.width, height: Math.max(0, rect.bottom - top) } };
  };

  // 這個 session 要看自己的瀏覽器（例如 Claude 剛用瀏覽器工具）：開工作區、切到「瀏覽器」分頁，必要時切到那個 session
  const reveal = ({ agentId, mode }) => {
    const state = stateOf(agentId);
    state.isOpen = true;
    state.mode = mode;
    saveWorkspace(agentId);
    touch();
    if (shownAgentId() !== agentId) app().activateAgent?.(agentId);
    sync();
  };

  window.__paWorkspace = {
    slotOf,
    ownerOf,
    isOwnedBrowser,
    // 全局瀏覽器開了一個 Claude session 接手：這個瀏覽器變成那個 session 專屬的
    adopt: ({ agentId, browserId }) => {
      bind({ agentId, browserId });
      owned.set(browserId, agentId);
      relayBinding(agentId);
    },
    syncBinding,
    // 頭像卡片徽章要的資料（card-badges.js）
    summaryOf: (agentId) => {
      const state = agents.get(agentId);
      return state ? { pages: state.paths.length, isOpen: state.isOpen, mode: state.mode, boundBrowser: bindings.get(agentId) ?? null } : { pages: 0, isOpen: false, mode: "pages", boundBrowser: bindings.get(agentId) ?? null };
    },
    reveal,
    // 訪客在分享的頁面上留言：要通知哪個 session（工作區開著這一頁的，正在看的優先；都沒有就最近看過的 Claude）
    pageOwner: (path) => {
      const owners = [...agents].filter(([, state]) => state.paths.includes(path)).map(([agentId]) => agentId);
      return owners.includes(shownAgentId()) ? shownAgentId() : owners[owners.length - 1] ?? tracked.lastClaude;
    },
    // 打開某個 session 的工作區（首頁「🗂 工作區」開好 session 後用）；給了 path 就順便開成分頁
    open: ({ agentId, path = null }) => {
      if (path) addPage({ agentId, path, isOpen: true });
      else setOpen({ agentId, isOpen: true });
      sync();
    },
    present: (browserId) => {
      const agentId = ownerOf(browserId);
      if (agentId == null) return;
      const state = stateOf(agentId);
      if (state.isOpen && state.mode === 'browser') return;
      state.isOpen = true;
      state.mode = 'browser';
      saveWorkspace(agentId);
      touch();
      sync();
    },
    bind: (args) => bind(args),
    // 新開瀏覽器時順便綁給最近看過的 Claude（它還沒有綁定的話）
    autoBind: (browserId) => {
      const claudeId = tracked.lastClaude;
      if (claudeId != null && !bindings.has(claudeId) && ownerOf(browserId) == null) bind({ agentId: claudeId, browserId });
      return claudeId;
    },
  };

  // 最近看過的 Claude、牠綁的瀏覽器：Claude 用瀏覽器工具（MCP）時預設操作這一個（Rust 端的 browser_prefer）
  const tracked = { lastClaude: null, preferred: undefined };
  const closeOrphanedBrowsers = () => {
    const alive = new Set(app().terminalState().agentIds);
    [...owned].filter(([, owner]) => !alive.has(owner)).forEach(([browserId]) => {
      owned.delete(browserId);
      app().officeView?.()?.props.onCloseAgent?.(browserId);
    });
  };
  const sessionsKey = { value: '' };
  // server 只在對話清單告訴我們 agent 的 sessionId，而且只涵蓋登記過的資料夾（💬 新對話、臨時資料夾都不在裡面）；
  // 對不到的由 Claude 的工作資料夾猜（__paResolveSession），記在這裡
  const guessedSessions = new Map();
  const sessionOfAgent = (agentId) => app().sessionOf?.(agentId) ?? guessedSessions.get(agentId) ?? null;
  const normalizeDir = (path) => (path ?? '').replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
  const reportSessions = () => {
    const entries = app()
      .terminalState()
      .agentIds.map((agentId) => ({ session: sessionOfAgent(agentId), agent: agentId, browser: bindingOf(agentId) ?? null }))
      .filter(({ session }) => session);
    const key = JSON.stringify(entries);
    if (key === sessionsKey.value) return;
    sessionsKey.value = key;
    invoke('browser_sessions', { entries }).catch(() => {});
  };
  // 這個工作資料夾裡、還沒對到 session 的 Claude agent：剛好一個就是它；好幾個時選使用者正在看的那個，不然不猜
  window.__paResolveSession = ({ session, cwd }) => {
    const wanted = normalizeDir(cwd);
    if (!wanted) return;
    const candidates = app()
      .terminalState()
      .agentIds.filter((agentId) => isClaudeAgent(agentId) && !app().sessionOf?.(agentId))
      .filter((agentId) => normalizeDir(app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId)) === wanted);
    const shown = shownAgentId();
    const agentId = candidates.length === 1 ? candidates[0] : candidates.includes(shown) ? shown : null;
    if (agentId == null) return;
    guessedSessions.set(agentId, session);
    reportSessions();
  };
  const trackClaude = () => {
    closeOrphanedBrowsers();
    reportSessions();
    const shown = shownAgentId();
    if (isClaudeAgent(shown)) tracked.lastClaude = shown;
    const preferred = tracked.lastClaude == null ? null : bindingOf(tracked.lastClaude);
    if (preferred !== tracked.preferred) {
      tracked.preferred = preferred;
      invoke('browser_prefer', { id: preferred }).catch(() => {});
    }
  };

  // ---- 版面 ----

  const release = (xterm) => {
    const container = xterm && containerOf(xterm);
    if (container?.style.marginRight) container.style.marginRight = '';
    if (ui.panel) ui.panel.style.display = 'none';
    if (ui.splitter) ui.splitter.style.display = 'none';
  };

  // 終端機容器右邊留出一塊給頁面，頁面放在騰出來的位置，高度跟終端機區一樣；
  // 只有數值變了才寫 margin（寫了就會觸發 pixel-agents 重新計算欄列）
  const layout = (xterm) => {
    // 工作區視窗：工作區蓋滿整個視窗（終端機留在底下，送給 Claude 時用得到）
    if (WS) {
      Object.assign(ui.panel.style, { display: 'flex', left: '0px', top: '0px', width: `${window.innerWidth}px`, height: `${window.innerHeight}px` });
      ui.splitter.style.display = 'none';
      return;
    }
    const container = containerOf(xterm);
    if (!container) return;
    const style = getComputedStyle(container);
    const marginTop = parseFloat(style.marginTop) || 0;
    const marginLeft = parseFloat(style.marginLeft) || 0;
    const marginRight = parseFloat(style.marginRight) || 0;
    const rect = (xterm.parentElement ?? xterm).getBoundingClientRect();
    ui.fullRight = rect.right + marginRight;
    ui.fullWidth = rect.width + marginLeft + marginRight;
    ui.baseTop = rect.top - marginTop;
    const height = rect.height + marginTop;
    const maxWidth = Math.max(MIN_PANEL_WIDTH, ui.fullWidth - MIN_TERMINAL_WIDTH - SPLITTER_SIZE);
    const width = clamp({ value: ui.width ?? ui.fullWidth * DEFAULT_RATIO, min: MIN_PANEL_WIDTH, max: maxWidth });
    const wantedMargin = `${Math.round(width + SPLITTER_SIZE)}px`;
    if (container.style.marginRight !== wantedMargin) container.style.marginRight = wantedMargin;
    Object.assign(ui.panel.style, { display: 'flex', left: `${ui.fullRight - width}px`, top: `${ui.baseTop}px`, width: `${width}px`, height: `${height}px` });
    Object.assign(ui.splitter.style, { display: 'block', left: `${ui.fullRight - width - SPLITTER_SIZE}px`, top: `${ui.baseTop}px`, width: `${SPLITTER_SIZE}px`, height: `${height}px` });
  };

  // ---- 工具列上的「📄 頁面」切換鈕（接在 git.js 建的那排按鈕後面）----

  const updateToggle = () => {
    const toggle = document.getElementById(TOGGLE_ID);
    const agentId = shownAgentId();
    if (!toggle || agentId == null) return;
    const state = stateOf(agentId);
    toggle.setAttribute('aria-pressed', String(state.isOpen));
    const badge = toggle.querySelector('.pa-pg-badge');
    badge.textContent = state.paths.length > 0 ? String(state.paths.length) : '';
    badge.hidden = state.paths.length === 0;
  };

  const toggleShownWorkspace = () => {
    const agentId = shownAgentId();
    if (agentId != null) setOpen({ agentId, isOpen: !stateOf(agentId).isOpen });
  };

  const ensureToggle = () => {
    const pills = document.getElementById('pa-dock-pills');
    if (!pills || document.getElementById(TOGGLE_ID)) return;
    const button = element({ tag: 'button', attributes: { id: TOGGLE_ID, type: 'button', title: '工作區（在終端機右邊）：Claude 產生的 HTML 頁面、綁定的內建瀏覽器（Ctrl+`）' } });
    const text = element({ tag: 'span', className: 'pa-pill-text' });
    text.append(element({ tag: 'span', text: '🗂' }), element({ tag: 'span', className: 'pa-pill-label', text: ' 工作區' }));
    button.append(text, element({ tag: 'span', className: 'pa-pg-badge', attributes: { hidden: '' } }));
    button.addEventListener('click', toggleShownWorkspace);
    pills.append(button);
  };

  // 滑鼠最後點的地方（捕獲階段記 mousedown 的目標與它所有上層）：Ctrl+` 同時是「切工作區」與「檔案／Git 模式切終端機」，靠它判斷這次是哪一個。
  // 點完面板常會整批重畫（被點的列已經不在畫面上），所以當下就存整條祖先鏈，之後不靠 isConnected。
  // 內建瀏覽器、頁面是另外的 webview，點在那裡這邊收不到，會維持上一次點的位置
  const lastClick = { path: null };
  window.addEventListener('mousedown', (event) => void (lastClick.path = event.composedPath().filter((node) => node instanceof Element)), true);
  // 還沒點過回 null（呼叫端決定預設），否則回「最後點的地方（或它的上層）有沒有符合 selector」
  window.__paLastClickIn = (selector) => (lastClick.path === null ? null : lastClick.path.some((node) => node.matches(selector)));

  // Ctrl+`：顯示／隱藏目前 session 的工作區（以前是 Ctrl+Tab）。檔案、Git 模式下，滑鼠最後點在檔案／Git 面板或終端機時，
  // 這個鍵留給 git.js 切終端機（window.__paBackquoteForTerminal）；點在其他地方（工作區、辦公室…）才切工作區。
  // 要在 pixel-agents 自己的 Ctrl+`（切終端機面板）之前攔下，所以用 stopImmediatePropagation
  window.addEventListener(
    'keydown',
    (event) => {
      const isToggleKey = event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey && event.code === 'Backquote';
      if (!isToggleKey || event.repeat || shownAgentId() == null || window.__paBackquoteForTerminal?.()) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      toggleShownWorkspace();
    },
    true,
  );

  // ---- 同步 ----

  const sync = () => {
    ensureToggle();
    // 工作區視窗只看這一個 session：被切走（例如開瀏覽器角色時）就切回來；工作區一直開著
    if (WS && shownAgentId() !== WS.agent) {
      if (app()?.terminalState().agentIds.includes(WS.agent)) app().activateAgent?.(WS.agent);
      return release(null);
    }
    if (WS) stateOf(WS.agent).isOpen = true;
    const agentId = shownAgentId();
    const xterm = agentId != null && !document.hidden ? visibleXterm() : null;
    if (!xterm) return release(null);
    if (Date.now() - ui.lastNewPages >= POLL_MS) {
      ui.lastNewPages = Date.now();
      pollNewPages();
    }
    if (Date.now() - ui.lastScan >= SCAN_MS) {
      ui.lastScan = Date.now();
      scanTerminal();
    }
    const state = stateOf(agentId);
    updateToggle();
    if (!state.isOpen) return release(xterm);
    ensurePanel();
    if (state.mode === 'pages' && Date.now() - ui.lastPoll >= POLL_MS) {
      ui.lastPoll = Date.now();
      if (state.active) loadPage(state.active);
    }
    render(agentId);
    renderWorkspace(agentId);
    layout(xterm);
  };

  // ---- 頁面送來的訊息 ----

  // 這個 iframe 是不是正顯示在畫面上、而且屬於正在看的 agent：只有這種頁面能把回覆送進終端機。
  // 頁面內容可能被模型讀過的網頁、留言帶偏；切到別的 agent 後，舊頁面（只是藏起來、腳本還在跑）不能把字送進另一個 agent 的 Claude
  const isFrameShown = (frame) => frame.style.display === 'block' && Number(frame.dataset.agentId) === shownAgentId();

  // 回覆送進正在顯示的 agent 的終端機並按 Enter；其他文字放進剪貼簿。
  // 兩種都只收畫面上這一頁送來的：藏起來的頁面（腳本還在跑）不能把字送進終端機，也不能偷偷換掉剪貼簿
  const handleText = async ({ text, frame }) => {
    if (!isFrameShown(frame)) return showToast('不是畫面上這一頁送來的，沒有送出');
    if (!text.startsWith(REPLY_PREFIX)) {
      const copied = await window.__paGitMenu?.copyText?.(text);
      return showToast(copied ? '已複製' : '複製失敗');
    }
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return showToast('找不到終端機，沒有送出');
    terminal.paste(text);
    // 貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
    setTimeout(() => terminal.input('\r'), REPLY_SUBMIT_DELAY_MS);
    showToast('已把回覆送給 Claude');
  };

  // 「複製成圖片」：圖片是 base64，在外層寫進剪貼簿（點頁面的動作也算外層的使用者操作，所以寫得進去）
  const handleImage = async ({ data, mime }) => {
    const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0));
    try {
      await invoke('copy_image_to_clipboard', bytes);
      return showToast('已複製圖片');
    } catch (nativeError) {
      // 原生剪貼簿寫不進去（例如不是 PNG）才退回網頁的做法
      try {
        await navigator.clipboard.write([new ClipboardItem({ [mime]: new Blob([bytes], { type: mime }) })]);
        showToast('已複製圖片');
      } catch (error) {
        showToast(`複製圖片失敗：${nativeError}（${error.message ?? error}）`);
      }
    }
  };

  // 「下載 HTML／PNG」：叫出另存新檔；「儲存為 PDF」（列印）沙箱裡做不到，改用瀏覽器開這一頁
  const handleDownload = async ({ name, data, isPrint, path }) => {
    try {
      if (isPrint) {
        await invoke('page_open_external', { path });
        return showToast('已用瀏覽器開啟這一頁，請在那邊列印或存成 PDF');
      }
      const saved = await invoke('save_page_download', { name, data });
      if (saved) showToast(`已儲存：${saved}`);
    } catch (error) {
      showToast(`操作失敗：${window.__paUi.friendlyError(error)}`);
    }
  };

  // ---- 對話列：標籤、送給 Claude、語音 ----

  const KIND_LABEL = { region: '✂ 截圖', element: '▢ 元素', text: '❝ 文字' };
  const MAX_REMARKS = 100;

  // 標籤上的說明：在哪個面板、哪個節點
  const whereOf = (selection) =>
    [selection.panel ? `面板 ${selection.panel.letter}「${selection.panel.title}」` : '', selection.nodeKey ? `節點「${selection.nodeKey}」` : ''].filter(Boolean).join('・');

  const labelOf = (attachment) =>
    [KIND_LABEL[attachment.kind], whereOf(attachment), attachment.kind === 'text' ? `「${attachment.text.slice(0, 24)}${attachment.text.length > 24 ? '…' : ''}」` : ''].filter(Boolean).join(' ');

  // 標註清單的一列：截圖、位置、說明、送出這一則、移除
  const annotationRow = ({ state, attachment }) => {
    const row = element({ tag: 'div', className: 'pa-pg-anno', attributes: { title: attachment.text || '' } });
    if (attachment.image) row.append(Object.assign(element({ tag: 'img', className: 'pa-pg-chip-img' }), { src: `data:image/png;base64,${attachment.image}` }));
    // 每一則各自的說明：送出時接在「【選取 N】」底下，Claude 不用猜哪句話對應哪一塊
    const note = element({ tag: 'input', className: 'pa-pg-chip-note', attributes: { type: 'text', spellcheck: 'false', placeholder: '這裡要怎麼改…（Enter 送出這一則）', value: attachment.note ?? '' } });
    note.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter' && !event.isComposing) {
        event.preventDefault();
        sendAnnotations({ attachments: [attachment], remarks: [] });
      }
    });
    // 不 touch()：重畫會把正在打字的輸入框換掉
    note.addEventListener('input', () => {
      attachment.note = note.value;
    });
    const send = element({ tag: 'button', className: 'pa-pg-anno-send', text: '送出', attributes: { type: 'button', title: '只把這一則送給 Claude' } });
    send.addEventListener('click', () => sendAnnotations({ attachments: [attachment], remarks: [] }));
    const remove = element({ tag: 'button', className: 'pa-pg-chip-x', text: '✕', attributes: { type: 'button', title: '移除這一則' } });
    remove.addEventListener('click', () => {
      state.attachments = state.attachments.filter((other) => other !== attachment);
      touch();
      sync();
    });
    const body = element({ tag: 'div', className: 'pa-pg-anno-body' });
    body.append(element({ tag: 'span', text: labelOf(attachment) }), note);
    row.append(body, send, remove);
    return row;
  };

  // 頁面自己的標註（answer-me-with-html 的 remark）：用面板、引文、種類、批註認同一處；改了批註就算新的、可以再送
  const remarkSignature = (remark) => JSON.stringify([remark.panel?.letter ?? '', remark.quote, remark.kind, remark.note]);
  const remarksOf = (state) => state.remarks.get(state.active) ?? [];
  const unsentRemarks = (state) => remarksOf(state).filter((remark) => !state.sentRemarks.has(remarkSignature(remark)));

  // 頁面標註的一列：種類、位置、引文、批註（批註在頁面上的標註框裡改），送出這一處
  const remarkRow = ({ state, remark }) => {
    const isSent = state.sentRemarks.has(remarkSignature(remark));
    const row = element({ tag: 'div', className: `pa-pg-anno${isSent ? ' pa-pg-anno-sent' : ''}`, attributes: { title: remark.quote } });
    const body = element({ tag: 'div', className: 'pa-pg-anno-body' });
    body.append(element({ tag: 'span', text: [`📝 ${remark.kindLabel}`, whereOf(remark), `「${remark.quote.slice(0, 30)}${remark.quote.length > 30 ? '…' : ''}」`].filter(Boolean).join(' ') }));
    if (remark.note.trim()) body.append(element({ tag: 'span', className: 'pa-pg-anno-note', text: remark.note.trim() }));
    const send = element({ tag: 'button', className: 'pa-pg-anno-send', text: isSent ? '已送出' : '送出', attributes: { type: 'button', title: isSent ? '已經送過；在頁面上改了批註就能再送' : '只把這一處送給 Claude' } });
    send.disabled = isSent;
    send.addEventListener('click', () => sendAnnotations({ attachments: [], remarks: [remark] }));
    row.append(body, send);
    return row;
  };

  const renderAnnotations = (agentId) => {
    const state = stateOf(agentId);
    const remarks = remarksOf(state);
    const pending = state.attachments.length + unsentRemarks(state).length;
    ui.annos.style.display = ui.showComposer && state.attachments.length + remarks.length > 0 ? 'flex' : 'none';
    ui.annoTitle.textContent = `📌 標註（${pending}）`;
    ui.annoSendAll.disabled = pending === 0;
    // 重畫前正在打哪一則的說明：重畫後把焦點與游標放回去（打字到一半有新的標註進來也不會被打斷）
    const editing = [...ui.annoList.children].findIndex((row) => row.querySelector('.pa-pg-chip-note') === document.activeElement);
    const caret = editing >= 0 ? document.activeElement.selectionStart : null;
    const rows = state.attachments.map((attachment) => annotationRow({ state, attachment }));
    ui.annoList.replaceChildren(...rows, ...remarks.map((remark) => remarkRow({ state, remark })));
    const focusIndex = ui.focusNote ? state.attachments.indexOf(ui.focusNote) : editing;
    const isNew = Boolean(ui.focusNote);
    ui.focusNote = null;
    const focusTarget = focusIndex >= 0 ? rows[focusIndex]?.querySelector('.pa-pg-chip-note') : null;
    if (!focusTarget) return;
    focusTarget.focus();
    if (isNew) focusTarget.scrollIntoView({ block: 'nearest' });
    if (caret != null && !isNew) focusTarget.setSelectionRange(caret, caret);
  };

  const renderComposer = (agentId) => {
    const state = stateOf(agentId);
    ui.composer.style.display = ui.showComposer ? 'flex' : 'none';
    if (document.activeElement !== ui.input && ui.input.value !== state.draft) ui.input.value = state.draft;
    ui.micButton.hidden = !SpeechRecognitionApi;
    renderAnnotations(agentId);
    // 頁面上做的選擇、評論（skill 的回覆）：數字是頁面自己算的，送出時才向頁面取內容
    const chips = state.replyCount ? [element({ tag: 'div', className: 'pa-pg-chip', text: `📋 頁面上的選擇與評論（${state.replyCount}）`, attributes: { title: '送出時會一起帶上頁面上選的選項、寫的評論' } })] : [];
    ui.chips.replaceChildren(...chips);
    ui.chips.style.display = chips.length > 0 ? 'flex' : 'none';
  };

  const isClaudeAgent = (agentId) => agentId != null && (Boolean(app().sessionOf(agentId)) || !/^(終端機|瀏覽器)( \d+)?$/.test(app().agentNameOf?.(agentId) ?? ''));

  // 向頁面要 skill 組好的回覆文字（決定、評論、標註）；頁面沒回就當沒有
  const REPLY_WAIT_MS = 1500;
  const pendingReplies = new Map();
  let replyCounter = 0;
  const requestReply = (agentId) =>
    new Promise((resolve) => {
      const state = stateOf(agentId);
      const frame = frames.get(`${agentId}|${state.active}`);
      if (!frame?.contentWindow) return resolve('');
      replyCounter += 1;
      const requestId = replyCounter;
      const timer = setTimeout(() => {
        pendingReplies.delete(requestId);
        resolve('');
      }, REPLY_WAIT_MS);
      pendingReplies.set(requestId, (text) => {
        clearTimeout(timer);
        resolve(text);
      });
      frame.contentWindow.postMessage({ paGetReply: true, requestId }, '*');
    });

  const bytesOf = (base64) => Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));

  // 把對話列的內容組成一段訊息（純計算）：頁面的回覆文字、每個選取（所在位置、原文、圖片路徑）、你說的話
  const composeMessage = ({ pageTitle, replyText, attachments, imagePaths, remarks = [], text, isClaude }) => {
    const lines = [`關於頁面《${pageTitle}》：`];
    if (replyText) lines.push(replyText.trim());
    attachments.forEach((attachment, index) => {
      const head = [`【選取 ${index + 1}】`, KIND_LABEL[attachment.kind].replace(/^\S+ /, ''), whereOf(attachment)].filter(Boolean).join(' ');
      lines.push(head);
      if (attachment.text) lines.push(`> ${attachment.text}`);
      if (attachment.note?.trim()) lines.push(`說明：${attachment.note.trim()}`);
      if (imagePaths[index]) lines.push(`截圖：${isClaude ? '@' : ''}${imagePaths[index]}`);
    });
    remarks.forEach((remark, index) => {
      lines.push([`【頁面標註 ${index + 1}】`, remark.kindLabel, whereOf(remark)].filter(Boolean).join(' '));
      lines.push(`> ${remark.quote}`);
      if (remark.note.trim()) lines.push(`說明：${remark.note.trim()}`);
    });
    if (text) lines.push(text);
    return lines.join('\n');
  };

  // 貼進終端機再按 Enter；貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
  const pasteAndSubmit = ({ terminal, message }) => {
    terminal.paste(message);
    setTimeout(() => terminal.input('\r'), REPLY_SUBMIT_DELAY_MS);
  };

  // 送標註：選到的幾則（框選／元素／文字）與頁面標註合成一則訊息。送出的選取從清單拿掉；頁面標註留在頁面上、清單標「已送出」
  let isSending = false;
  async function sendAnnotations({ attachments, remarks }) {
    const agentId = shownAgentId();
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (agentId == null || isSending) return;
    if (!terminal) return showToast('找不到終端機，沒有送出');
    const state = stateOf(agentId);
    const picked = state.attachments.filter((attachment) => attachments.includes(attachment));
    if (picked.length + remarks.length === 0) return;
    isSending = true;
    try {
      const imagePaths = await Promise.all(picked.map((attachment) => (attachment.image ? invoke('save_clipboard_image', bytesOf(attachment.image)) : '')));
      pasteAndSubmit({ terminal, message: composeMessage({ pageTitle: titleOf(state.active), replyText: '', attachments: picked, imagePaths, remarks, text: '', isClaude: isClaudeAgent(agentId) }) });
      state.attachments = state.attachments.filter((attachment) => !picked.includes(attachment));
      remarks.forEach((remark) => state.sentRemarks.add(remarkSignature(remark)));
      touch();
      sync();
      const count = picked.length + remarks.length;
      showToast(count > 1 ? `已把 ${count} 則標註送給 Claude` : '已把這則標註送給 Claude');
    } catch (error) {
      showToast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    } finally {
      isSending = false;
    }
  }

  async function sendToClaude() {
    const agentId = shownAgentId();
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (agentId == null || !terminal || isSending) return;
    const state = stateOf(agentId);
    const text = ui.input.value.trim();
    if (!text && !state.replyCount) return showToast('先打字說點什麼（頁面上的標註在上面的「📌 標註」送）');
    isSending = true;
    try {
      const replyText = state.replyCount ? await requestReply(agentId) : '';
      pasteAndSubmit({ terminal, message: composeMessage({ pageTitle: titleOf(state.active), replyText, attachments: [], imagePaths: [], text, isClaude: isClaudeAgent(agentId) }) });
      Object.assign(state, { draft: '' });
      ui.input.value = '';
      stopVoice();
      touch();
      showToast('已送給 Claude');
    } catch (error) {
      showToast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    } finally {
      isSending = false;
    }
  }

  // 語音輸入：瀏覽器內建的語音辨識（中文），說完轉成文字接在輸入框後面；不支援的環境整顆麥克風鍵隱藏
  const SpeechRecognitionApi = window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;
  let recognition = null;
  function stopVoice() {
    recognition?.stop();
    recognition = null;
    ui.micButton?.setAttribute('aria-pressed', 'false');
  }
  function toggleVoice() {
    if (!SpeechRecognitionApi) return;
    if (recognition) return stopVoice();
    const base = ui.input.value ? `${ui.input.value} ` : '';
    const next = new SpeechRecognitionApi();
    next.lang = 'zh-TW';
    next.interimResults = true;
    next.continuous = false;
    next.onresult = (event) => {
      ui.input.value = base + [...event.results].map((result) => result[0].transcript).join('');
      ui.input.dispatchEvent(new Event('input'));
    };
    next.onerror = (event) => showToast(`語音輸入失敗：${event.error}`);
    next.onend = () => {
      if (recognition === next) stopVoice();
    };
    recognition = next;
    ui.micButton.setAttribute('aria-pressed', 'true');
    try {
      next.start();
    } catch (error) {
      showToast(`語音輸入無法開始：${error.message ?? error}`);
      stopVoice();
    }
  }

  // ✂ 截圖標註：頁面把自己畫成一張圖交過來，在 iframe 上原位標註（annotator.js），完成的圖送回頁面，
  // 由頁面加上中心點的面板／節點資訊後，照原本的 paSelect 送回來變成一個選取
  const base64OfBlob = (blob) =>
    new Promise((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
      reader.readAsDataURL(blob);
    });
  const annotateFrame = async ({ frame, image }) => {
    const box = frame.getBoundingClientRect();
    const result = await window.__paAnnotator?.open({ image: new Blob([bytesOf(image)], { type: 'image/png' }), area: { left: box.left, top: box.top, width: box.width, height: box.height } });
    if (!result) return;
    frame.contentWindow?.postMessage({ paAnnotated: { image: await base64OfBlob(result.png), fx: result.fx, fy: result.fy } }, '*');
  };

  // 只收我們自己的 iframe 送來的訊息，而且只當成資料處理
  window.addEventListener('message', (event) => {
    const frame = [...frames.values()].find((candidate) => candidate.contentWindow === event.source);
    if (!frame) return;
    const message = event.data ?? {};
    const agentId = Number(frame.dataset.agentId);
    if (typeof message.paAnnotate?.image === 'string' && message.paAnnotate.image) {
      // 標註畫面要蓋在 iframe 上：只收畫面上這一頁送來的
      if (!isFrameShown(frame)) return;
      return void annotateFrame({ frame, image: message.paAnnotate.image });
    }
    if (message.paSelect && typeof message.paSelect === 'object') {
      const { kind, image, text, panel, nodeKey } = message.paSelect;
      if (!KIND_LABEL[kind]) return;
      const attachment = { kind, image: typeof image === 'string' ? image : '', text: String(text ?? '').slice(0, 2000), panel: panel ?? null, nodeKey: nodeKey ?? null, note: '' };
      stateOf(agentId).attachments.push(attachment);
      // 重畫後游標直接放在這個選取的說明框，標一個、寫一句，再標下一個
      ui.focusNote = attachment;
      touch();
      sync();
      return;
    }
    // 頁面自己的標註清單（page-bridge.js 讀 answer-me-with-html 的 remark）：只當資料，全部轉成字串
    if (Array.isArray(message.paRemarks)) {
      const text = (value, max) => String(value ?? '').slice(0, max);
      const remarks = message.paRemarks.slice(0, MAX_REMARKS).map((remark) => ({
        panel: remark?.panel ? { letter: text(remark.panel.letter, 8), title: text(remark.panel.title, 200) } : null,
        quote: text(remark?.quote, 300),
        kind: text(remark?.kind, 40),
        kindLabel: text(remark?.kindLabel, 40),
        note: text(remark?.note, 2000),
      }));
      stateOf(agentId).remarks.set(frame.dataset.path, remarks);
      touch();
      return;
    }
    if (typeof message.paReplyState === 'string') {
      stateOf(agentId).replyCount = message.paReplyState;
      touch();
      return;
    }
    if (typeof message.paReply === 'string') return pendingReplies.get(message.requestId)?.(message.paReply);
    if (typeof message.paImage === 'string' && message.paImage) {
      // 圖片走原生剪貼簿，瀏覽器「要有使用者操作」的限制管不到：只收畫面上這一頁的
      if (!isFrameShown(frame)) return showToast('不是畫面上這一頁送來的，沒有複製');
      return handleImage({ data: message.paImage, mime: String(message.mime || 'image/png') });
    }
    if (typeof message.paDownload?.data === 'string') return handleDownload({ name: String(message.paDownload.name || 'download'), data: message.paDownload.data });
    if (message.paPrint === true) return handleDownload({ isPrint: true, path: frame.dataset.path });
    const text = message.paClipboard;
    if (typeof text !== 'string' || text.length === 0) return;
    if (text.length > MAX_MESSAGE_CHARS) return showToast('內容太長，沒有送出');
    handleText({ text, frame });
  });

  // ---- 樣式 ----

  const css = `
    #${PANEL_ID} {
      position: fixed; z-index: 50; display: none; flex-direction: column; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${PANEL_ID} *, #pa-pages-toast { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; }
    #${SPLITTER_ID} { position: fixed; z-index: 51; background: color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); cursor: col-resize; touch-action: none; }
    #${SPLITTER_ID}::before { content: ''; position: absolute; inset: 0 -3px; }
    #${SPLITTER_ID}:hover, #${SPLITTER_ID}[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-ws-modes { flex: none; display: flex; align-items: stretch; gap: 2px; height: ${MODES_HEIGHT}px; padding: 0 4px; box-sizing: border-box; background: var(--color-bg-dark, #181828); }
    #${PANEL_ID} .pa-ws-mode { cursor: pointer; padding: 0 14px; font: inherit; color: inherit; background: transparent; border: 0; border-bottom: 2px solid transparent; opacity: .7; }
    #${PANEL_ID} .pa-ws-mode:hover { opacity: 1; }
    #${PANEL_ID} .pa-ws-mode[aria-selected="true"] { opacity: 1; border-bottom-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-ws-spacer { flex: 1; }
    #${PANEL_ID} .pa-ws-badges { display: inline-flex; align-items: center; gap: 4px; margin-left: 6px; vertical-align: middle; }
    #${PANEL_ID} .pa-ws-badges:empty { display: none; }
    #${PANEL_ID} .pa-ws-live { width: 8px; height: 8px; border-radius: 50%; background: #4caf50; box-shadow: 0 0 0 2px color-mix(in srgb, #4caf50 30%, transparent); }
    #${PANEL_ID} .pa-ws-unread { min-width: 18px; height: 18px; padding: 0 5px; box-sizing: border-box; border-radius: 9px; background: #e5484d; color: #fff; font-size: 11px; line-height: 18px; text-align: center; font-variant-numeric: tabular-nums; }
    #${PANEL_ID} .pa-ws-bind { align-self: center; max-width: 240px; height: 24px; margin-left: 10px; font: inherit; font-size: 13px; background: var(--color-bg, #1e1e2e); color: inherit; border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ws-pages { flex: 1; min-height: 0; display: flex; flex-direction: column; }
    #${PANEL_ID} .pa-ws-browser { flex: 1; min-height: 0; display: none; align-items: center; justify-content: center; }
    #${PANEL_ID} .pa-ws-share { flex: 1; min-height: 0; display: none; }
    #${PANEL_ID} .pa-ws-popped { flex: 1; min-height: 0; display: none; flex-direction: column; align-items: center; justify-content: center; gap: 14px; padding: 24px; color: var(--color-text-muted, #ffffff80); text-align: center; }
    #${PANEL_ID} .pa-ws-popped-actions { display: flex; gap: 8px; }
    #${PANEL_ID} .pa-ws-popped button { cursor: pointer; padding: 6px 14px; font: inherit; color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    /* 工作區視窗：工作區蓋在辦公室與終端機上面 */
    body[data-pa-ws] #${PANEL_ID} { z-index: 900; }
    /* 瀏覽器分頁的網址列、對話列與「在獨立視窗」提示要在工作區上面（browser.js、browser-select.js 畫的） */
    body[data-pa-ws] #pa-browser-bar, body[data-pa-ws] #pa-browser-composer, body[data-pa-ws] #pa-browser-popped { z-index: 950 !important; }
    /* 右鍵選單（git-menu.js）：主視窗的樣式由 git.js 套上，工作區視窗沒有 Git 面板，這裡補一份一樣的 */
    body[data-pa-ws] .pa-git-menu { position: fixed; z-index: 1000; min-width: 200px; padding: 4px 0; font-size: 14px; user-select: none; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 1px solid var(--color-border, #4a4a6a); box-shadow: 0 4px 14px #0007; }
    body[data-pa-ws] .pa-git-menu button { display: block; width: 100%; padding: 5px 16px; cursor: pointer; text-align: left; font: inherit; color: inherit; background: transparent; border: 0; white-space: nowrap; }
    body[data-pa-ws] .pa-git-menu button:hover:not(:disabled), body[data-pa-ws] .pa-git-menu button:focus-visible { background: var(--color-panel-hover, #3a3a52); outline: none; }
    body[data-pa-ws] .pa-git-menu hr { margin: 4px 0; border: 0; border-top: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-ws-empty { max-width: 360px; padding: 24px; line-height: 1.7; color: var(--color-text-muted, #ffffff80); text-align: center; }
    #${PANEL_ID} .pa-pg-header { flex: none; display: flex; align-items: stretch; height: 36px; border-bottom: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PANEL_ID} .pa-pg-tabs { flex: 1; min-width: 0; display: flex; overflow-x: auto; scrollbar-width: none; }
    #${PANEL_ID} .pa-pg-tab {
      flex: none; max-width: 220px; display: flex; align-items: center; gap: 6px; padding: 0 8px 0 12px; cursor: pointer;
      border-bottom: 2px solid transparent; opacity: .7;
    }
    #${PANEL_ID} .pa-pg-tab:hover { opacity: 1; background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-pg-tab[aria-selected="true"] { opacity: 1; border-bottom-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-pg-tab-title { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-pg-tab-close, #${PANEL_ID} .pa-pg-btn { cursor: pointer; background: transparent; color: inherit; border: 0; font: inherit; }
    #${PANEL_ID} .pa-pg-tab-close { padding: 0 4px; opacity: .6; }
    #${PANEL_ID} .pa-pg-tab-close:hover { opacity: 1; }
    #${PANEL_ID} .pa-pg-btn { flex: none; padding: 0 12px; opacity: .8; }
    #${PANEL_ID} .pa-pg-btn:hover { opacity: 1; background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-pg-host { flex: 1; min-height: 0; position: relative; }
    #${PANEL_ID} .pa-pg-frame { position: absolute; inset: 0; width: 100%; height: 100%; border: 0; background: #fff; }
    #${PANEL_ID} .pa-pg-empty { padding: 24px; color: var(--color-text-muted, #ffffff80); line-height: 1.6; }
    #${PANEL_ID} .pa-pg-btn[aria-pressed="true"] { opacity: 1; background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-pg-list { position: absolute; inset: 0; overflow-y: auto; background: var(--color-bg, #1e1e2e); }
    #${PANEL_ID} .pa-pg-list-title { padding: 14px 16px 8px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-pg-item { display: flex; align-items: center; gap: 12px; width: 100%; padding: 10px 16px; box-sizing: border-box; text-align: left; cursor: pointer; background: transparent; color: inherit; border: 0; font: inherit; }
    #${PANEL_ID} .pa-pg-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-pg-item-title { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-pg-item-project { flex: none; max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; padding: 1px 6px; border-radius: 3px; background: var(--color-panel-hover, #ffffff14); color: var(--color-text-muted, #ffffffb0); }
    #${PANEL_ID} .pa-pg-item-meta { flex: none; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    #${TOGGLE_ID} .pa-pg-badge { margin-left: 6px; min-width: 16px; padding: 0 5px; border-radius: 8px; font-size: 12px; font-weight: 700; line-height: 16px; text-align: center; color: #1e1e2e; background: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-pg-composer { flex: none; display: none; flex-direction: column; gap: 6px; padding: 8px; border-top: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PANEL_ID} .pa-pg-chips { display: none; flex-wrap: wrap; gap: 6px; }
    #${PANEL_ID} .pa-pg-chip { display: flex; align-items: center; gap: 6px; max-width: 100%; padding: 3px 6px; font-size: 13px; border: 1px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); }
    #${PANEL_ID} .pa-pg-chip-img { height: 32px; max-width: 80px; object-fit: cover; border: 1px solid var(--color-border, #4a4a6a); background: #fff; }
    #${PANEL_ID} .pa-pg-chip span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-pg-annos { flex: none; display: none; flex-direction: column; gap: 6px; max-height: 40%; padding: 8px; border-top: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PANEL_ID} .pa-pg-annos-head { display: flex; align-items: center; justify-content: space-between; gap: 6px; font-size: 13px; font-weight: 600; }
    #${PANEL_ID} .pa-pg-anno-list { display: flex; flex-direction: column; gap: 6px; overflow: auto; min-height: 0; }
    #${PANEL_ID} .pa-pg-anno { display: flex; align-items: center; gap: 6px; padding: 4px 6px; font-size: 13px; border: 1px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); }
    #${PANEL_ID} .pa-pg-anno-body { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
    #${PANEL_ID} .pa-pg-anno-body span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-pg-anno .pa-pg-chip-note { width: 100%; box-sizing: border-box; }
    #${PANEL_ID} .pa-pg-anno-note { opacity: .8; font-size: 12px; }
    #${PANEL_ID} .pa-pg-anno-sent { opacity: .5; }
    #${PANEL_ID} .pa-pg-anno-send:disabled { cursor: default; opacity: .6; }
    #${PANEL_ID} .pa-pg-anno-send { flex: none; padding: 4px 10px; cursor: pointer; border: 0; color: #fff; font: inherit; font-size: 12px; background: var(--color-accent, #5b4bd5); }
    #${PANEL_ID} .pa-pg-chip-note { width: 160px; min-width: 80px; padding: 2px 6px; font: inherit; color: inherit; background: var(--color-bg, #1e1e2e); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-pg-chip-note:focus { outline: none; border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-pg-chip-x { cursor: pointer; padding: 0 4px; background: transparent; color: inherit; border: 0; opacity: .6; }
    #${PANEL_ID} .pa-pg-chip-x:hover { opacity: 1; }
    #${PANEL_ID} .pa-pg-composer-row { display: flex; gap: 6px; align-items: stretch; }
    #${PANEL_ID} .pa-pg-input {
      flex: 1; min-width: 0; resize: none; padding: 6px 8px; font: inherit; font-size: 14px; box-sizing: border-box;
      background: var(--color-bg-dark, #181828); color: var(--color-text, #ffffffe6); border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${PANEL_ID} .pa-pg-input:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-pg-mic { border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-pg-mic[aria-pressed="true"] { background: #c4352f; opacity: 1; }
    #${PANEL_ID} .pa-pg-send { flex: none; padding: 0 16px; cursor: pointer; border: 0; color: #fff; font-weight: 600; background: var(--color-accent, #5b4bd5); }
    #${PANEL_ID} .pa-pg-send:hover { filter: brightness(1.15); }
    #pa-pages-toast {
      position: fixed; z-index: 1001; left: 50%; bottom: 24px; transform: translateX(-50%); padding: 8px 16px; max-width: 70vw;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #pa-pages-toast[hidden] { display: none; }
  `;

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    if (WS) document.body.setAttribute('data-pa-ws', '');
    window.__paEvery(sync, SYNC_MS);
    // 對 Rust 回報 session 與綁定、收掉沒人要的瀏覽器：整個程式只由主視窗做一份
    if (!WS) window.__paEvery(trackClaude, SYNC_MS);
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
