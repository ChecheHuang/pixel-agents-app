// Claude 用 answer-me-with-html skill 產生的互動 HTML 頁面，開在「📁 檔案」面板（git.js）的檢視區分頁裡。
// 開哪些頁面由檢視區的分頁決定（git.js 的 app().dockPages），這裡負責讀檔、iframe、對話列與標註；
// iframe 搬動位置會重新載入，所以整塊（#pa-pages-dock）放在 body 底下，蓋在檢視區留的位置上（git.js 每次排版後呼叫 __paPages.place）。
// 側欄的「📄 頁面」清單也由這裡畫（__paPages.listElement）。（頁面寫在 <app 資料夾>/answer-me-with-html/pages，見 pages.rs）
// Claude 在這個 agent 的終端機印出新頁面的路徑時，自動開成分頁並切過去（不搶終端機的游標）；頁面被 am patch 改過就即時更新。
// 頁面是互動的（可選項目、寫評論），iframe 開 allow-scripts 但不開 allow-same-origin：獨立來源，碰不到小程式本身。
// 跟 Claude 說話：頁面底下有對話列。在頁面上框選一塊畫面、點一個元素、反白一段文字，選到的東西會變成對話列上的小標籤，
// 連同你打字或講的話（也可以語音）、頁面上做的選擇與評論一起送給這個 agent 並按 Enter，不必再走 skill 的「複製回覆」。
// 下載、複製成圖片、列印也由外層代為處理（橋接腳本見 page-bridge.js）。
// 另外：對 Rust 回報畫面上的 Claude session（瀏覽器工具靠它認是哪個 session），以及給其他腳本的 window.__paWorkspace 相容層
// （以前 session 右邊的「工作區」已經拿掉，瀏覽器分頁在檔案面板的「🌐 瀏覽器」，見 browser.js、git.js）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 蓋在檔案面板檢視區上的頁面（iframe＋標註＋對話列）
  const PAGES_ID = 'pa-pages-dock';
  const REPLY_PREFIX = '# Re:';
  // 回覆最長多少字：頁面內容不一定可信，不讓它一次塞無限長的東西進終端機
  const MAX_MESSAGE_CHARS = 20000;
  const SYNC_MS = 400;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）；掃終端機、列資料夾的節流都比它長
  const IDLE_MS = 1000;
  // 頁面資料夾由 Rust 監看（pages.rs 的 start_watch），有變動會呼叫 __paPagesChanged 馬上重讀；這兩個只是保底的慢輪詢
  const SCAN_MS = 3000;
  const POLL_MS = 15000;
  const PROJECT_SEARCH_MS = 60000;
  const REPLY_SUBMIT_DELAY_MS = 150;
  const TOAST_MS = 2600;

  const app = () => window.__pixelAgentsApp;
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;

  // 橋接腳本在 page-bridge.js；截圖用的 html-to-image 原始碼由 Rust 提供，啟動時要一次，放進每個頁面的 iframe 裡
  const library = { source: '' };
  invoke('html_to_image_source')
    .then((source) => {
      library.source = source;
    })
    .catch(() => {});
  const withBridge = (html) => window.__paPageBridge.withBridge({ html, librarySource: library.source });

  // ---- 狀態 ----

  // agentId → { paths（檢視區開著的頁面分頁，每次同步從 git.js 抄過來、只讀）, active, seen（掃到過的路徑，關掉的分頁不會被再次掃進來）, isScanned, 對話列與標註 }
  const agents = new Map();
  const stateOf = (agentId) => {
    if (!agents.has(agentId)) agents.set(agentId, { paths: [], active: null, seen: new Set(), isScanned: false, attachments: [], remarks: new Map(), sentRemarks: new Set(), replyCount: '', draft: '' });
    return agents.get(agentId);
  };
  // 路徑 → { title, signature, html, error }
  const pageCache = new Map();
  // `${agentId}|${path}` → iframe；每個分頁各留一個，切換分頁不會讓頁面重新載入、使用者寫到一半的評論也還在
  const frames = new Map();
  // 資料夾裡已經有的頁面（第一次列出時記下，之後出現的才是「新頁面」）
  // renamed：使用者取過名字的頁面（路徑 → 名字）；newest：看過最新的修改時間
  const knownPages = { paths: null, list: [], renamed: new Map(), newest: 0 };
  const ui = { isDirty: true, lastPoll: 0, lastScan: 0, lastNewPages: 0, pagesView: null };
  const touch = () => {
    ui.isDirty = true;
    window.__paUiChanged?.();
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

  // 使用者自己取的名字優先（清單給的）；沒有才用頁面原本的標題
  const titleOf = (path) => knownPages.renamed.get(path) || pageCache.get(path)?.title || path.split(/[\\/]/).pop();

  // 檔案沒變（簽章一樣）Rust 只回 unchanged；檔案不在了（被新頁面取代、被清掉）就把所有 agent 的這個分頁拿掉。
  // 同一頁同時只讀一次（同步每一輪都會檢查有沒有還沒讀的分頁）
  const loadingPages = new Set();
  const loadPage = async (path) => {
    if (loadingPages.has(path)) return;
    loadingPages.add(path);
    const known = pageCache.get(path)?.signature ?? null;
    try {
      const answer = await invoke('page_read', { path, known });
      if (answer.unchanged) return;
      pageCache.set(path, { title: answer.title, signature: answer.signature, html: answer.html, error: null });
    } catch (error) {
      if (String(error).includes('找不到')) {
        app().terminalState().agentIds.forEach((agentId) => app().dockPages?.close({ agentId, path }));
        return;
      }
      pageCache.set(path, { title: '', signature: null, html: '', error: String(error) });
    } finally {
      loadingPages.delete(path);
    }
    touch();
    // 分頁上的標題要跟著換
    app().dockPages?.refresh();
  };

  // ---- 分頁 ----

  // isOpen：開成檢視區的分頁並切過去；否則只記下「看過了」（終端機裡以前的路徑，到側欄「📄 頁面」再開）
  const addPage = ({ agentId, path, isOpen }) => {
    stateOf(agentId).seen.add(path);
    loadPage(path);
    if (isOpen) app().dockPages?.open({ agentId, path });
    touch();
  };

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
  const listSignature = (page) => [page.path, page.modified, page.title, page.isPinned];
  const pollNewPages = async () => {
    const pages = await invoke('pages_list', { folders: openFolders() }).catch(() => null);
    if (!pages) return;
    pages.forEach((page) => pageCache.set(page.path, { ...(pageCache.get(page.path) ?? { signature: null, html: '', error: null }), title: page.title }));
    const isListChanged = JSON.stringify(pages.map(listSignature)) !== JSON.stringify(knownPages.list.map(listSignature));
    knownPages.list = pages;
    knownPages.renamed = new Map(pages.filter((page) => page.isRenamed).map((page) => [page.path, page.title]));
    if (isListChanged) {
      touch();
      app().dockPages?.refresh();
    }
    findProjects(pages);
    const isFirst = knownPages.paths === null;
    // 新頁面一定比看過的都新。清掉一批頁面後，更舊的會遞補進清單（清單有數量上限）：那些不是 Claude 剛產生的，不要自動開
    const fresh = pages.filter((page) => !isFirst && !knownPages.paths.has(page.path) && page.modified > knownPages.newest);
    knownPages.paths = new Set(pages.map((page) => page.path));
    knownPages.newest = Math.max(knownPages.newest, ...pages.map((page) => page.modified));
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
    const listed = knownPages.list.find((page) => page.path === path) ?? null;
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        {
          label: '開啟',
          onClick: () => {
            const agentId = shownAgentId();
            if (agentId != null) addPage({ agentId, path, isOpen: true });
          },
        },
        { label: '複製路徑', onClick: async () => showToast((await menu.copyText(path)) ? '已複製路徑' : '複製路徑失敗') },
        { label: '在資料夾中顯示', onClick: () => invoke('page_reveal', { path }).catch((error) => showToast(`無法開啟資料夾：${error}`)) },
        ...(listed ? ['separator', { label: listed.isPinned ? '取消釘選' : '釘選（排最上面，清理時不會被清掉）', onClick: () => setMark({ path, pinned: !listed.isPinned }) }, { label: '改名…', onClick: () => renamePage(listed) }] : []),
        ...(shareItems.length ? ['separator', ...shareItems] : []),
        'separator',
        {
          label: '刪除（移到資源回收筒）',
          onClick: async () => {
            try {
              await invoke('page_delete', { path });
              forgetPage(path);
              knownPages.list = knownPages.list.filter((page) => page.path !== path);
              touch();
              app().dockPages?.refresh();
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
  // 清單的篩選：打字搜尋（標題與專案名稱）、只看某個專案（點某一列的專案名稱）。整個小程式共用一份，換 agent 不重設
  const listFilter = { query: '', project: null };
  const matchesFilter = ({ page, query, project }) => {
    if (project != null && page.project !== project) return false;
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const haystack = `${page.title} ${page.project ? folderNameOf(page.project) : ''}`.toLowerCase();
    return words.every((word) => haystack.includes(word));
  };
  // 批次清理時預設勾選多久以前的頁面
  const CLEANUP_OLD_MS = 7 * 24 * 60 * 60 * 1000;
  // 清單上「多久以前」的文字多久重畫一次
  const LIST_TIME_STEP_MS = 60000;

  const setMark = async ({ path, pinned, name }) => {
    try {
      await invoke('page_set_mark', { path, pinned: pinned ?? null, name: name ?? null });
      // 記號存在小程式資料夾，頁面資料夾的監看看不到：自己重列一次
      await pollNewPages();
      // 分頁上的標題也要跟著換
      touch();
      app().dockPages?.refresh();
    } catch (error) {
      showToast(`沒有存起來：${window.__paUi.friendlyError(error)}`);
    }
  };
  const renamePage = async (page) => {
    const name = await window.__paUi.ask({ title: '幫這個頁面取名字', lines: ['只改清單與分頁上顯示的名字，不會動到頁面檔案。留空就改回原本的標題。'], value: page.title, isEmptyAllowed: true });
    if (name == null) return;
    await setMark({ path: page.path, name });
  };
  // 頁面被刪掉之後：關掉各個 agent 開著的那個分頁、丟掉讀過的內容
  const forgetPage = (path) => {
    app().terminalState().agentIds.forEach((agentId) => app().dockPages?.close({ agentId, path }));
    pageCache.delete(path);
  };
  // 批次清理：列出沒釘選的頁面（正在只看某個專案時只列那個專案的）讓使用者勾，勾起來的移到資源回收筒
  const cleanUp = async () => {
    const { project } = listFilter;
    const candidates = knownPages.list.filter((page) => !page.isPinned && (project == null || page.project === project));
    if (candidates.length === 0) return showToast('沒有可以清理的頁面（釘選的不會清）');
    const now = Date.now();
    const picked = await window.__paUi.chooseMany({
      title: project ? `清理「${folderNameOf(project)}」的頁面` : '清理頁面',
      lines: ['勾起來的會移到資源回收筒（之後還救得回來）。釘選的頁面不在這裡、不會被清掉。已經先幫你勾好 7 天以前的。'],
      options: candidates.map((page) => ({
        text: `${page.title}　·　${page.project ? `${folderNameOf(page.project)}　·　` : ''}${relativeTimeOf(page.modified)}`,
        isChecked: now - page.modified > CLEANUP_OLD_MS,
      })),
      okText: '移到資源回收筒',
    });
    if (!picked || picked.length === 0) return;
    try {
      const { deleted, failed } = await invoke('pages_delete', { paths: picked.map((index) => candidates[index].path) });
      deleted.forEach(forgetPage);
      await pollNewPages();
      touch();
      app().dockPages?.refresh();
      showToast(failed.length > 0 ? `清掉 ${deleted.length} 個，${failed.length} 個沒清掉：${failed[0].error}` : `已把 ${deleted.length} 個頁面移到資源回收筒`);
    } catch (error) {
      showToast(`清理失敗：${window.__paUi.friendlyError(error)}`);
    }
  };

  // 檔案面板「📄 頁面」側欄的清單（git.js 畫側欄時呼叫）：openPaths 是這個 agent 已開成分頁的，activePath 是目前那一頁。
  // 點一下開成預覽分頁、雙擊固定（跟檔案一樣）；可以拖進終端機、右鍵有釘選、改名、分享與刪除。
  // 外框與搜尋框只建一次、每次都回同一個節點（重建的話打字到一半會掉游標）；列只在內容變了才重畫
  const listUi = { root: null, search: null, filter: null, title: null, rows: null, key: null, inputs: null };
  const ensureList = () => {
    if (listUi.root) return listUi.root;
    const root = element({ tag: 'div', className: 'pa-pg-list' });
    const search = element({ tag: 'input', className: 'pa-pg-search', attributes: { type: 'search', placeholder: '搜尋標題或專案…', spellcheck: 'false', 'aria-label': '搜尋頁面' } });
    search.addEventListener('input', () => {
      listFilter.query = search.value;
      drawList();
    });
    // 輸入框裡的按鍵不要傳給底下的終端機或 app 的快捷鍵；Esc 清掉搜尋
    search.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key !== 'Escape' || search.value === '') return;
      search.value = '';
      listFilter.query = '';
      drawList();
    });
    const clean = element({ tag: 'button', className: 'pa-pg-clean', text: '清理…', attributes: { type: 'button', title: '挑要清掉的頁面，移到資源回收筒（釘選的不會清）' } });
    clean.addEventListener('click', cleanUp);
    const head = element({ tag: 'div', className: 'pa-pg-list-head' });
    head.append(search, clean);
    const filter = element({ tag: 'button', className: 'pa-pg-list-filter', attributes: { type: 'button', hidden: '', title: '點一下回到全部專案' } });
    filter.addEventListener('click', () => {
      listFilter.project = null;
      drawList();
    });
    const title = element({ tag: 'div', className: 'pa-pg-list-title' });
    const rows = element({ tag: 'div', className: 'pa-pg-rows' });
    root.append(head, filter, title, rows);
    Object.assign(listUi, { root, search, filter, title, rows });
    return root;
  };
  const listRow = ({ page, openPaths, activePath, onOpen }) => {
    const row = element({ tag: 'button', className: 'pa-pg-item', attributes: { type: 'button', 'aria-selected': String(page.path === activePath), title: `${page.project ? `專案：${page.project}\n檔案：${page.path}` : page.path}\n（可以拖進終端機；右鍵：釘選、改名、分享、刪除）` } });
    // 列本身是按鈕，裡面不能再放按鈕：星號與專案名稱用 span 自己接點擊
    const star = element({ tag: 'span', className: 'pa-pg-item-star', text: page.isPinned ? '★' : '☆', attributes: { role: 'button', 'aria-pressed': String(page.isPinned), title: page.isPinned ? '取消釘選' : '釘選：排在最上面，清理時不會被清掉' } });
    star.addEventListener('click', (event) => {
      event.stopPropagation();
      setMark({ path: page.path, pinned: !page.isPinned });
    });
    const project = page.project ? element({ tag: 'span', className: 'pa-pg-item-project', text: `📁 ${folderNameOf(page.project)}`, attributes: { role: 'button', title: `只看「${folderNameOf(page.project)}」的頁面` } }) : null;
    project?.addEventListener('click', (event) => {
      event.stopPropagation();
      listFilter.project = listFilter.project === page.project ? null : page.project;
      drawList();
    });
    row.append(
      star,
      element({ tag: 'span', className: 'pa-pg-item-title', text: page.title }),
      ...(project ? [project] : []),
      element({ tag: 'span', className: 'pa-pg-item-meta', text: `${openPaths.has(page.path) ? '已開啟 · ' : ''}${relativeTimeOf(page.modified)}` }),
    );
    row.addEventListener('contextmenu', (event) => showPageMenu({ event, path: page.path }));
    row.setAttribute('draggable', 'true');
    row.addEventListener('dragstart', (event) => startPageDrag({ event, path: page.path }));
    row.addEventListener('click', () => {
      loadPage(page.path);
      onOpen({ path: page.path, isPinned: false });
    });
    row.addEventListener('dblclick', () => onOpen({ path: page.path, isPinned: true }));
    return row;
  };
  const drawList = () => {
    const { inputs, filter, title, rows } = listUi;
    if (!inputs) return;
    const { openPaths, activePath, onOpen } = inputs;
    const all = knownPages.list;
    const shown = all.filter((page) => matchesFilter({ page, query: listFilter.query, project: listFilter.project }));
    const key = JSON.stringify([
      listFilter.query,
      listFilter.project,
      activePath,
      [...openPaths],
      all.map((page) => [page.path, page.modified, page.title, page.isPinned, page.project]),
      Math.floor(Date.now() / LIST_TIME_STEP_MS),
    ]);
    if (listUi.key === key) return;
    listUi.key = key;
    if (filter.hidden === (listFilter.project != null)) filter.hidden = listFilter.project == null;
    filter.textContent = listFilter.project == null ? '' : `只看 📁 ${folderNameOf(listFilter.project)}　✕`;
    const isFiltered = listFilter.query.trim() !== '' || listFilter.project != null;
    title.textContent =
      all.length === 0
        ? '還沒有頁面。請 Claude「用 HTML 回答」或「畫個圖」，產生後會自動開在這裡。'
        : isFiltered
          ? shown.length > 0
            ? `符合的頁面 ${shown.length} 個（共 ${all.length} 個）`
            : `沒有符合的頁面（共 ${all.length} 個）`
          : `Claude 用 HTML 回答產生的頁面（${all.length} 個，釘選的在最上面，其餘最新在前）`;
    rows.replaceChildren(...shown.map((page) => listRow({ page, openPaths, activePath, onOpen })));
  };
  const listElement = ({ openPaths, activePath, onOpen }) => {
    const root = ensureList();
    listUi.inputs = { openPaths, activePath, onOpen };
    drawList();
    return root;
  };

  const ensurePanel = () => {
    if (ui.pagesView) return ui.pagesView;
    // 分享目前這一頁（share-panel.js 的公開網址）：還沒分享就建立並複製網址；已經在分享就複製網址
    const shareButton = element({ tag: 'button', className: 'pa-pg-btn pa-pg-share', text: '🔗 分享', attributes: { type: 'button', title: '把這一頁變成公開網址，貼給別人就能看、也能留言給你' } });
    shareButton.addEventListener('click', async () => {
      const path = ui.slot?.path;
      if (!path || !window.__paShare) return;
      await window.__paShare.sharePage(path);
      touch();
      sync();
    });
    const header = element({ tag: 'div', className: 'pa-pg-header' });
    header.append(element({ tag: 'span', className: 'pa-pg-spacer' }), shareButton);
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
    // 語音輸入共用 voice-field.js（面板是延遲建立的，那時它已經載入）；不支援語音辨識時按鈕在 renderComposer 隱藏
    window.__paVoiceField?.attach({ input, button: micButton, onError: (message) => showToast(message) });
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
    // 頁面整塊放在 body 底下、蓋在檔案面板檢視區的位置上（見 place）
    const pagesView = element({ tag: 'div', attributes: { id: PAGES_ID } });
    pagesView.append(header, host, annos, composer);
    pagesView.style.display = 'none';
    document.body.append(pagesView);
    Object.assign(ui, { host, annos, annoTitle, annoList, annoSendAll, composer, chips, input, micButton, pagesView });
    return pagesView;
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
  // 每個頁面分頁一個 iframe，只顯示目前那一頁的；內容變了（簽章不同）才換新的 iframe。分頁關掉了就把它的 iframe 拿掉
  const renderFrames = (agentId) => {
    const state = stateOf(agentId);
    // 已經關掉的 agent 留下的 iframe 也一起拿掉（不然永遠留在畫面外，腳本還在跑）
    const liveIds = new Set(app().terminalState().agentIds.map(String));
    [...frames].filter(([key]) => !liveIds.has(key.split('|')[0])).forEach(([key, frame]) => {
      frame.remove();
      frames.delete(key);
    });
    [...frames].filter(([key]) => key.startsWith(`${agentId}|`) && !state.paths.includes(key.slice(`${agentId}|`.length))).forEach(([key, frame]) => {
      frame.remove();
      frames.delete(key);
    });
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
    // 提示文字（讀取失敗、讀取中）
    ui.host.querySelector('.pa-pg-empty')?.remove();
    const activeCached = state.active ? pageCache.get(state.active) : null;
    const message = !state.active ? '' : activeCached?.error ? activeCached.error : !activeCached?.html ? '讀取中…' : null;
    if (message) ui.host.append(element({ tag: 'div', className: 'pa-pg-empty', text: message }));
    // 分享按鈕：目前這一頁有沒有在分享
    const shareButton = ui.pagesView.querySelector('.pa-pg-share');
    if (shareButton) {
      const shared = state.active ? window.__paShare?.sharedPage(state.active) : null;
      const label = shared ? '🔗 已分享（看網址）' : '🔗 分享';
      if (shareButton.textContent !== label) shareButton.textContent = label;
      shareButton.hidden = !state.active || !window.__paShare;
      shareButton.title = shared ? `${shared.url}\n按一下看網址、複製或停止分享` : '把這一頁變成公開網址，貼給別人就能看、也能留言給你';
    }
    ui.showComposer = Boolean(state.active) && !message;
    frames.forEach((frame, key) => {
      frame.style.display = key === `${agentId}|${state.active}` && !message ? 'block' : 'none';
    });
  };

  const render = (agentId) => {
    if (!ui.isDirty) return;
    ui.isDirty = false;
    renderFrames(agentId);
    renderComposer(agentId);
  };

  // git.js 每次排版後呼叫：slot＝{ agentId, path, rect } 目前分頁是頁面時檢視區的位置，不是頁面（或面板收著）就是 null。
  // 位置沒變就不寫樣式
  const place = (slot) => {
    ui.slot = slot;
    if (!slot && !ui.pagesView) return;
    ensurePanel();
    const view = ui.pagesView;
    if (!slot) {
      if (view.style.display !== 'none') view.style.display = 'none';
      return;
    }
    const state = stateOf(slot.agentId);
    if (state.active !== slot.path) {
      state.active = slot.path;
      touch();
    }
    const { left, top, width, height } = slot.rect;
    const box = { display: 'flex', left: `${Math.round(left)}px`, top: `${Math.round(top)}px`, width: `${Math.round(width)}px`, height: `${Math.round(height)}px` };
    Object.entries(box).forEach(([name, value]) => {
      if (view.style[name] !== value) view.style[name] = value;
    });
    render(slot.agentId);
  };
  // 給 git.js（檔案面板）：放頁面、分頁標題、側欄的頁面清單
  window.__paPages = { place, titleOf, listElement, cleanUp };

  // ---- 給其他腳本的相容層（以前的 session 工作區；瀏覽器現在是獨立的瀏覽器視窗）----

  const browserApi = () => window.__paBrowserApi ?? null;
  // 這個 session 要看自己的瀏覽器（mode 'browser'）：在瀏覽器視窗看它那一組的目前分頁；還沒有就幫它開一個新分頁。必要時切到那個 session
  const reveal = ({ agentId, mode }) => {
    if (shownAgentId() !== agentId) app().activateAgent?.(agentId);
    if (mode !== 'browser') return;
    const api = browserApi();
    const id = api?.ownedBy(agentId) ?? null;
    if (id != null) return api.popOut(id);
    api?.newTab({ owner: agentId }).catch((error) => showToast(`開不了瀏覽器：${error?.message ?? error}`));
  };

  window.__paWorkspace = {
    ownerOf: (browserId) => browserApi()?.ownerOf(browserId) ?? null,
    // 不屬於任何 session 的那一組交給剛開的 session（browser-select.js 開新 Claude 接手時）：那一組變成它的
    adopt: ({ agentId, browserId }) => browserApi()?.setOwner({ id: browserId, owner: agentId }),
    // 頭像卡片徽章要的資料（card-badges.js）：開著幾個頁面、這個 session 的瀏覽器分頁組
    summaryOf: (agentId) => ({ pages: app().dockPages?.of(agentId).paths.length ?? 0, boundBrowser: browserApi()?.ownedBy(agentId) ?? null }),
    reveal,
    // 訪客在分享的頁面上留言：要通知哪個 session（檔案面板開著這一頁的，正在看的優先；都沒有就最近看過的 Claude）
    pageOwner: (path) => {
      const owners = app().terminalState().agentIds.filter((agentId) => app().dockPages?.of(agentId).paths.includes(path));
      return owners.includes(shownAgentId()) ? shownAgentId() : owners[owners.length - 1] ?? tracked.lastClaude;
    },
  };

  // 最近看過的 Claude 與它的瀏覽器分頁組：Claude 用瀏覽器工具（MCP）時預設操作這一組（Rust 端的 browser_prefer）
  const tracked = { lastClaude: null, preferred: undefined };
  const sessionsKey = { value: '' };
  // server 只在對話清單告訴我們 agent 的 sessionId，而且只涵蓋登記過的資料夾（💬 新對話、臨時資料夾都不在裡面）；
  // 對不到的由 Claude 的工作資料夾猜（__paResolveSession），記在這裡
  const guessedSessions = new Map();
  const sessionOfAgent = (agentId) => app().sessionOf?.(agentId) ?? guessedSessions.get(agentId) ?? null;
  const normalizeDir = (path) => (path ?? '').replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
  const reportSessions = () => {
    const entries = app()
      .terminalState()
      .agentIds.map((agentId) => ({ session: sessionOfAgent(agentId), agent: agentId }))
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
    reportSessions();
    const shown = shownAgentId();
    if (isClaudeAgent(shown)) tracked.lastClaude = shown;
    const preferred = tracked.lastClaude == null ? null : browserApi()?.ownedBy(tracked.lastClaude) ?? null;
    if (preferred !== tracked.preferred) {
      tracked.preferred = preferred;
      invoke('browser_prefer', { id: preferred }).catch(() => {});
    }
  };

  // 滑鼠最後點的地方（捕獲階段記 mousedown 的目標與它所有上層）：Ctrl+` 在檔案／Git 模式切終端機（git.js），靠它判斷滑鼠最後點在哪。
  // 點完面板常會整批重畫（被點的列已經不在畫面上），所以當下就存整條祖先鏈，之後不靠 isConnected。
  // 內建瀏覽器、頁面是另外的 webview，點在那裡這邊收不到，會維持上一次點的位置
  const lastClick = { path: null };
  window.addEventListener('mousedown', (event) => void (lastClick.path = event.composedPath().filter((node) => node instanceof Element)), true);
  // 點進 iframe 裡面收不到 mousedown，只看得到 window 失焦：這時把那個 iframe 當成最後點的地方
  const ancestorsOf = (node) => (node ? [node, ...ancestorsOf(node.parentElement)] : []);
  window.addEventListener('blur', () =>
    setTimeout(() => {
      if (document.activeElement?.tagName === 'IFRAME') lastClick.path = ancestorsOf(document.activeElement);
    }),
  );
  // 還沒點過回 null（呼叫端決定預設），否則回「最後點的地方（或它的上層）有沒有符合 selector」
  window.__paLastClickIn = (selector) => (lastClick.path === null ? null : lastClick.path.some((node) => node.matches(selector)));

  // ---- 同步 ----

  const sync = () => {
    const agentId = shownAgentId();
    const xterm = agentId != null && !document.hidden ? visibleXterm() : null;
    if (!xterm) return;
    if (Date.now() - ui.lastNewPages >= POLL_MS) {
      ui.lastNewPages = Date.now();
      pollNewPages();
    }
    if (Date.now() - ui.lastScan >= SCAN_MS) {
      ui.lastScan = Date.now();
      scanTerminal();
    }
    const state = stateOf(agentId);
    syncPageTabs({ agentId, state });
    if (state.paths.length > 0) {
      ensurePanel();
      if (state.active && Date.now() - ui.lastPoll >= POLL_MS) {
        ui.lastPoll = Date.now();
        loadPage(state.active);
      }
      render(agentId);
    }
  };

  // 從檢視區（git.js）抄這個 agent 開著的頁面分頁與目前那一頁；還沒讀過內容的分頁（從側欄清單剛開的）去讀
  const syncPageTabs = ({ agentId, state }) => {
    const docked = app().dockPages?.of(agentId) ?? { paths: [], active: null };
    if (docked.paths.join('\n') !== state.paths.join('\n')) {
      state.paths = docked.paths;
      touch();
    }
    if (docked.active && docked.active !== state.active) {
      state.active = docked.active;
      touch();
    }
    docked.paths.filter((path) => !pageCache.get(path)?.html && !pageCache.get(path)?.error).forEach(loadPage);
  };

  // ---- 頁面送來的訊息 ----

  // 這個 iframe 是不是正顯示在畫面上、而且屬於正在看的 agent：只有這種頁面能把回覆送進終端機。
  // 頁面內容可能被模型讀過的網頁、留言帶偏；切到別的 agent 後，舊頁面（只是藏起來、腳本還在跑）不能把字送進另一個 agent 的 Claude
  const isFrameShown = (frame) => ui.pagesView?.style.display === 'flex' && frame.style.display === 'block' && Number(frame.dataset.agentId) === shownAgentId();

  // 回覆送進正在顯示的 agent 的終端機並按 Enter；其他文字放進剪貼簿。
  // 兩種都只收畫面上這一頁送來的：藏起來的頁面（腳本還在跑）不能把字送進終端機，也不能偷偷換掉剪貼簿
  const handleText = async ({ text, frame }) => {
    if (!isFrameShown(frame)) return showToast('不是畫面上這一頁送來的，沒有送出');
    if (!text.startsWith(REPLY_PREFIX)) {
      const copied = await window.__paGitMenu?.copyText?.(text);
      return showToast(copied ? '已複製' : '複製失敗');
    }
    // 普通終端機（不是 Claude）會把貼進去的字當指令執行，不能送
    if (!isClaudeAgent(shownAgentId())) return showToast('目前看的不是 Claude，沒有送出');
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return showToast('找不到終端機，沒有送出');
    try {
      await app().ensureClaude(shownAgentId());
    } catch (error) {
      return showToast(error.message);
    }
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
      if (isClaudeAgent(agentId)) await app().ensureClaude(agentId);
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
      if (isClaudeAgent(agentId)) await app().ensureClaude(agentId);
      const replyText = state.replyCount ? await requestReply(agentId) : '';
      pasteAndSubmit({ terminal, message: composeMessage({ pageTitle: titleOf(state.active), replyText, attachments: [], imagePaths: [], text, isClaude: isClaudeAgent(agentId) }) });
      Object.assign(state, { draft: '' });
      ui.input.value = '';
      window.__paVoiceField?.stop();
      touch();
      showToast('已送給 Claude');
    } catch (error) {
      showToast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    } finally {
      isSending = false;
    }
  }

  // 不支援語音辨識的環境整顆麥克風鍵隱藏（辨識本身在 voice-field.js）
  const SpeechRecognitionApi = window.__paSpeechRecognition ?? window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;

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
    // 焦點在頁面裡按 Ctrl+`（page-bridge.js 轉送）：跟外層按一樣，只收畫面上這一頁的
    if (message.paToggleTerminal === true) {
      if (isFrameShown(frame)) window.__paToggleTerminal?.();
      return;
    }
    if (typeof message.paReplyState === 'string') {
      stateOf(agentId).replyCount = message.paReplyState;
      touch();
      return;
    }
    if (typeof message.paReply === 'string') {
      const answer = pendingReplies.get(message.requestId);
      pendingReplies.delete(message.requestId);
      return answer?.(message.paReply);
    }
    if (typeof message.paImage === 'string' && message.paImage) {
      // 圖片走原生剪貼簿，瀏覽器「要有使用者操作」的限制管不到：只收畫面上這一頁的
      if (!isFrameShown(frame)) return showToast('不是畫面上這一頁送來的，沒有複製');
      return handleImage({ data: message.paImage, mime: String(message.mime || 'image/png') });
    }
    // 藏起來（切到別的 agent、腳本還在跑）的頁面不能跳存檔對話框或叫外部瀏覽器，跟上面的圖片、剪貼簿一樣只收畫面上這一頁
    const isDownloadOrPrint = typeof message.paDownload?.data === 'string' || message.paPrint === true;
    if (isDownloadOrPrint && !isFrameShown(frame)) return showToast('不是畫面上這一頁送來的，沒有處理');
    if (typeof message.paDownload?.data === 'string') return handleDownload({ name: String(message.paDownload.name || 'download'), data: message.paDownload.data });
    if (message.paPrint === true) return handleDownload({ isPrint: true, path: frame.dataset.path });
    const text = message.paClipboard;
    if (typeof text !== 'string' || text.length === 0) return;
    if (text.length > MAX_MESSAGE_CHARS) return showToast('內容太長，沒有送出');
    handleText({ text, frame });
  });

  // ---- 樣式 ----

  const css = `
    /* 蓋在檔案面板檢視區上的頁面：比面板（z-index 50）高一層，右鍵選單（1000）還是在它上面 */
    #${PAGES_ID} {
      position: fixed; z-index: 51; display: none; flex-direction: column; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${PAGES_ID} .pa-pg-spacer { flex: 1; }
    #${PAGES_ID} *, #pa-pages-toast { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; }
    #${PAGES_ID} .pa-pg-header { flex: none; display: flex; align-items: stretch; height: 30px; border-bottom: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PAGES_ID} .pa-pg-btn { cursor: pointer; background: transparent; color: inherit; border: 0; font: inherit; }
    #${PAGES_ID} .pa-pg-btn { flex: none; padding: 0 12px; opacity: .8; }
    #${PAGES_ID} .pa-pg-btn:hover { opacity: 1; background: var(--color-panel-hover, #ffffff14); }
    #${PAGES_ID} .pa-pg-host { flex: 1; min-height: 0; position: relative; }
    #${PAGES_ID} .pa-pg-frame { position: absolute; inset: 0; width: 100%; height: 100%; border: 0; background: #fff; }
    #${PAGES_ID} .pa-pg-empty { padding: 24px; color: var(--color-text-muted, #ffffff80); line-height: 1.6; }
    #pa-git-panel .pa-pg-list { min-height: 100%; }
    #pa-git-panel .pa-pg-list-head { position: sticky; top: 0; z-index: 1; display: flex; gap: 6px; padding: 8px 10px; background: var(--color-bg, #1e1e2e); }
    #pa-git-panel .pa-pg-search { flex: 1; min-width: 0; height: 28px; padding: 0 8px; box-sizing: border-box; font: inherit; color: var(--color-text, #ffffffe6); background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a); outline: none; }
    #pa-git-panel .pa-pg-search:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #pa-git-panel .pa-pg-clean { flex: none; height: 28px; padding: 0 10px; cursor: pointer; white-space: nowrap; font: inherit; color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #pa-git-panel .pa-pg-clean:hover { background: var(--color-panel-hover, #3a3a52); }
    #pa-git-panel .pa-pg-list-filter { display: block; margin: 0 10px 4px; padding: 2px 8px; cursor: pointer; font: inherit; font-size: 12px; color: var(--color-text, #ffffffe6); background: color-mix(in srgb, var(--color-accent, #5b4bd5) 35%, transparent); border: 1px solid var(--color-accent-bright, #8b7bff); border-radius: 3px; }
    #pa-git-panel .pa-pg-list-filter[hidden] { display: none; }
    #pa-git-panel .pa-pg-list-title { padding: 6px 16px 8px; color: var(--color-text-muted, #ffffff80); }
    #pa-git-panel .pa-pg-item-star { flex: none; width: 18px; text-align: center; color: var(--color-text-muted, #ffffff80); }
    #pa-git-panel .pa-pg-item-star[aria-pressed="true"] { color: #e5c07b; }
    #pa-git-panel .pa-pg-item-star:hover { color: #e5c07b; }
    #pa-git-panel .pa-pg-item-project:hover { color: var(--color-text, #ffffffe6); outline: 1px solid var(--color-accent-bright, #8b7bff); }
    #pa-git-panel .pa-pg-item { display: flex; align-items: center; gap: 12px; width: 100%; padding: 10px 16px; box-sizing: border-box; text-align: left; cursor: pointer; background: transparent; color: inherit; border: 0; font: inherit; }
    #pa-git-panel .pa-pg-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #pa-git-panel .pa-pg-item[aria-selected="true"] { background: var(--color-panel-hover, #ffffff24); }
    #pa-git-panel .pa-pg-item-title { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #pa-git-panel .pa-pg-item-project { flex: none; max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; padding: 1px 6px; border-radius: 3px; background: var(--color-panel-hover, #ffffff14); color: var(--color-text-muted, #ffffffb0); }
    #pa-git-panel .pa-pg-item-meta { flex: none; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    #${PAGES_ID} .pa-pg-composer { flex: none; display: none; flex-direction: column; gap: 6px; padding: 8px; border-top: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PAGES_ID} .pa-pg-chips { display: none; flex-wrap: wrap; gap: 6px; }
    #${PAGES_ID} .pa-pg-chip { display: flex; align-items: center; gap: 6px; max-width: 100%; padding: 3px 6px; font-size: 13px; border: 1px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); }
    #${PAGES_ID} .pa-pg-chip-img { height: 32px; max-width: 80px; object-fit: cover; border: 1px solid var(--color-border, #4a4a6a); background: #fff; }
    #${PAGES_ID} .pa-pg-chip span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PAGES_ID} .pa-pg-annos { flex: none; display: none; flex-direction: column; gap: 6px; max-height: 40%; padding: 8px; border-top: 2px solid color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${PAGES_ID} .pa-pg-annos-head { display: flex; align-items: center; justify-content: space-between; gap: 6px; font-size: 13px; font-weight: 600; }
    #${PAGES_ID} .pa-pg-anno-list { display: flex; flex-direction: column; gap: 6px; overflow: auto; min-height: 0; }
    #${PAGES_ID} .pa-pg-anno { display: flex; align-items: center; gap: 6px; padding: 4px 6px; font-size: 13px; border: 1px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); }
    #${PAGES_ID} .pa-pg-anno-body { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
    #${PAGES_ID} .pa-pg-anno-body span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PAGES_ID} .pa-pg-anno .pa-pg-chip-note { width: 100%; box-sizing: border-box; }
    #${PAGES_ID} .pa-pg-anno-note { opacity: .8; font-size: 12px; }
    #${PAGES_ID} .pa-pg-anno-sent { opacity: .5; }
    #${PAGES_ID} .pa-pg-anno-send:disabled { cursor: default; opacity: .6; }
    #${PAGES_ID} .pa-pg-anno-send { flex: none; padding: 4px 10px; cursor: pointer; border: 0; color: #fff; font: inherit; font-size: 12px; background: var(--color-accent, #5b4bd5); }
    #${PAGES_ID} .pa-pg-chip-note { width: 160px; min-width: 80px; padding: 2px 6px; font: inherit; color: inherit; background: var(--color-bg, #1e1e2e); border: 1px solid var(--color-border, #4a4a6a); }
    #${PAGES_ID} .pa-pg-chip-note:focus { outline: none; border-color: var(--color-accent-bright, #8b7bff); }
    #${PAGES_ID} .pa-pg-chip-x { cursor: pointer; padding: 0 4px; background: transparent; color: inherit; border: 0; opacity: .6; }
    #${PAGES_ID} .pa-pg-chip-x:hover { opacity: 1; }
    #${PAGES_ID} .pa-pg-composer-row { display: flex; gap: 6px; align-items: stretch; }
    #${PAGES_ID} .pa-pg-input {
      flex: 1; min-width: 0; resize: none; padding: 6px 8px; font: inherit; font-size: 14px; box-sizing: border-box;
      background: var(--color-bg-dark, #181828); color: var(--color-text, #ffffffe6); border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${PAGES_ID} .pa-pg-input:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${PAGES_ID} .pa-pg-mic { border: 1px solid var(--color-border, #4a4a6a); }
    #${PAGES_ID} .pa-pg-mic[aria-pressed="true"] { background: #c4352f; opacity: 1; }
    #${PAGES_ID} .pa-pg-send { flex: none; padding: 0 16px; cursor: pointer; border: 0; color: #fff; font-weight: 600; background: var(--color-accent, #5b4bd5); }
    #${PAGES_ID} .pa-pg-send:hover { filter: brightness(1.15); }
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
    window.__paOnUiChange({ task: sync, pollMs: SYNC_MS, idleMs: IDLE_MS });
    // 對 Rust 回報 session、告訴它最近看的 Claude 用哪一組瀏覽器分頁
    window.__paOnUiChange({ task: trackClaude, pollMs: SYNC_MS, idleMs: IDLE_MS });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
