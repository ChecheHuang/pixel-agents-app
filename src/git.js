// Git 面板的頁面端（Rust 端見 git.rs，純計算見 git-calc.js）：
// - 終端機上方工具列（名字旁邊）有「📁 檔案」「⎇ Git」兩顆切換鈕：檔案／Git 像 VS Code 一樣，左邊全高側欄＋右上檢視，
//   終端機縮到右下照常可用（見 git-dock.js）；標題列的「檔案｜變更」頁籤切換內容，亮著的那顆再點一次就收起、回到只有終端機；每個 agent 各自記住用哪個
// - 「變更」分頁（像 VS Code 的原始檔控制）：資料夾底下每個 git repo 各一段（只有一個也一樣），標題列有分支與 Graph／Pull／Push，
//   展開是提交訊息＋提交按鈕、暫存的變更／變更／未追蹤的檔案，
//   每個檔案可以暫存、取消暫存、捨棄；右邊是左舊右新的並排 diff，沒改的行收成「N 條隱藏行」可展開
// - 檔案樹、變更清單、圖譜的檔案清單每一列都能拖到終端機上放開，把路徑貼進去（見 dock-drag.js）
// - 每個 repo 的「Git Graph」各自一個分頁：所有分支的 commit 圖、分支／標籤徽章、作者、時間；點 commit 看改了哪些檔案與 diff
// - 每隔幾秒自動重讀，agent 改檔案或有新 commit 時畫面會跟著更新
// - 鍵盤：清單用 ↑↓ 選、空白鍵暫存／取消暫存、Delete 捨棄、Enter 跳到 diff（圖譜的檔案清單 Enter 是開在「📁 檔案」面板）；右鍵選單可複製路徑／hash、在 VS Code 開啟
// - 捨棄已追蹤檔案前 Rust 端會先備份，可以在幾秒內按「復原」
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  const calc = window.__paGitCalc;
  const menu = window.__paGitMenu;
  if (!invoke || !calc || !menu || !window.__paGitStyle || !window.__paGitFiles || !window.__paGitDock || !window.__paDockDrag || !window.__paDiffComments) return;
  const { LETTER_LABELS, groupChanges, letterOf, splitPath, followSelection } = calc;
  const { parseRefs, relativeTime, fileTree, formatDateTime, makeTab, isRepoTab } = calc;

  const TOGGLE_ID = 'pa-git-toggle';
  const FILES_TOGGLE_ID = 'pa-files-toggle';
  const PILLS_ID = 'pa-dock-pills';
  const PANEL_ID = 'pa-git-panel';
  const RESIZE_HANDLE = '[title="Drag to resize"], [title="拖曳調整大小"]';
  // 瀏覽器角色有自己的網址列，不放 Git 切換
  const BROWSER_NAME_PATTERN = /^瀏覽器( \d+)?$/;
  const SYNC_MS = 150;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）；比下面幾個重讀間隔都短
  const SYNC_IDLE_MS = 1000;
  const REFRESH_MS = 3000;
  const GRAPH_REFRESH_MS = 10000;
  // 沒打開 Git 畫面時，也每隔一陣子悄悄看一下有沒有沒提交的變更或 stash，讓「⎇ Git」按鈕提醒使用者
  const PEEK_MS = 5000;
  // 檔案監看正常時的保底輪詢（事件可能漏掉）；沒有監看時才用上面那些短間隔
  const WATCHED_POLL_MS = 30000;
  // 檢視區沒在看的 repo（側欄展開著的那幾段）沒有監看時多久重讀一次，最多同時讀幾個
  const SECTION_POLL_MS = 10000;
  // 收著的只要標題列上的變更數，更久才看一次
  const FOLDED_SECTION_POLL_MS = 60000;
  const MAX_SECTION_READS = 4;
  // 除了正在看的 repo，最多再監看幾個；Rust 端有總數上限（git/watch.rs），其他的用輪詢
  const MAX_WATCHED_SECTIONS = 6;
  const GRAPH_WATCHED_POLL_MS = 60000;
  const GRAPH_PAGE = 200;
  // 重讀圖譜時一次最多讀幾筆：跟 Rust 端一次最多給的一樣（git/mod.rs 的 MAX_LOG_COMMITS）
  const GRAPH_RELOAD_MAX = 1000;
  const LOAD_MORE_DISTANCE = 300;
  const HEADER_HEIGHT = 38;
  // 側欄寬度：「檔案」與「變更」共用同一個
  const LIST_WIDTH = 340;
  // 分隔線可以拖曳：各區塊的大小記在 localStorage，下次開啟沿用；雙擊分隔線還原預設
  const SIZES_KEY = 'pixel-agents-app:git-sizes';
  const MIN_PANE_WIDTH = 200;
  // 側欄右邊（檢視與終端機）至少留這麼寬
  const MIN_RIGHT_WIDTH = 360;
  // 展開的 commit 詳情最矮多高（拖曳下緣時）
  const MIN_DETAIL_HEIGHT = 100;
  const MAX_SAVED_SIDE_WIDTH = 700;
  // 圖譜欄（分支線）預設最寬多少；線很多的 repo 不能讓它把訊息欄擠沒了，需要看更多可以拖曳欄位標題上的分隔線
  const GRAPH_DEFAULT_MAX_WIDTH = 140;
  const MIN_GRAPH_WIDTH = 24;
  const GRAPH_WIDTH_VAR = '--pa-git-graph-width';
  // 作者欄寬度：拖「作者」標題左邊那條線調整，訊息欄跟著變寬變窄
  const AUTHOR_WIDTH_VAR = '--pa-git-author-width';
  const AUTHOR_DEFAULT_WIDTH = 90;
  const MIN_AUTHOR_WIDTH = 40;
  const MAX_AUTHOR_WIDTH = 320;
  // 作者欄左邊的間距（樣式 .pa-git-meta 的 margin-left）
  const META_GAP = 8;
  const MENU_CLASS = 'pa-git-menu';
  // 兩顆進入按鈕：離名字按鈕的距離、找不到名字按鈕時離終端機左上角的距離
  const TOGGLE_GAP = 8;
  // 三顆切換鈕完整文字的寬度；名字按鈕到用量條的空隙比這小就改成只顯示圖示
  const PILLS_FULL_WIDTH = 430;
  const TOGGLE_EDGE_GAP = 8;
  // 圖譜
  const ROW_HEIGHT = 30;
  const LANE_WIDTH = 16;
  const NODE_RADIUS = 5;
  const LANE_COLORS = ['#61afef', '#98c379', '#e5c07b', '#c678dd', '#e06c75', '#56b6c2', '#d19a66', '#ff79c6'];
  // 淺色主題（<html data-pa-light="true">，見 theme.js）用深一點的顏色
  const LANE_COLORS_LIGHT = ['#1f5fbf', '#2f7d3b', '#946200', '#9b3fa3', '#c4352f', '#127780', '#a85a12', '#c2306f'];
  const SVG_NS = 'http://www.w3.org/2000/svg';
  // 頁面預設是像素字型（FS Pixel Sans），Git 面板改用各系統自帶的好讀字型：
  // 介面用系統 UI 字型（Win: Segoe UI／微軟正黑體，Mac: 蘋方），程式碼與 hash 用等寬字型（Win: Cascadia，Mac: SF Mono／Menlo）
  const UI_FONT = 'var(--pa-font)';
  const MONO_FONT = '"Cascadia Code", "Cascadia Mono", "JetBrains Mono", "SF Mono", Menlo, Consolas, "PingFang TC", "Microsoft JhengHei UI", "Noto Sans Mono CJK TC", monospace';
  const MESSAGE_MAX_HEIGHT = 160;
  // 通知停留多久：一般提示、「復原」按鈕可以按多久
  const NOTICE_SUCCESS_MS = 6000;
  const NOTICE_UNDO_MS = 10000;
  // 上一處／下一處變更跳過去之後，離 diff 頂端留一點空隙
  const NAV_MARGIN = 6;

  const app = () => window.__pixelAgentsApp;
  const isBrowserAgent = (agentId) =>
    !app().sessionOf(agentId) && BROWSER_NAME_PATTERN.test(app().agentNameOf?.(agentId) ?? '');

  const visibleXterm = () =>
    [...(document.querySelector(RESIZE_HANDLE)?.nextElementSibling?.querySelectorAll('.xterm') ?? [])].find(
      (el) => el.offsetParent !== null,
    ) ?? null;

  const element = ({ tag, className, text, attributes = {} }) => {
    const el = document.createElement(tag);
    if (className) el.className = className;
    if (text != null) el.textContent = text;
    Object.entries(attributes).forEach(([name, value]) => el.setAttribute(name, value));
    return el;
  };
  // 值不一樣才寫：寫了 DOM（就算是同樣的字）會觸發樣式重算與別人的監看器
  const setIfChanged = ({ el, name, value }) => {
    if (el[name] !== value) el[name] = value;
  };
  const svgElement = ({ tag, attributes }) => {
    const el = document.createElementNS(SVG_NS, tag);
    Object.entries(attributes).forEach(([name, value]) => el.setAttribute(name, String(value)));
    return el;
  };

  // ---- 停靠區與拖曳 ----

  // 檔案拖到終端機貼上路徑
  const drag = window.__paDockDrag.create({ app, visibleXterm });
  // 停靠區：終端機上方的位置與高度（建立時給重畫的回呼，見 sync）
  const dock = window.__paGitDock.create({ element, onResize: () => sync() });

  // ---- 狀態 ----

  const readSizes = () => {
    try {
      return JSON.parse(localStorage.getItem(SIZES_KEY) ?? '{}');
    } catch {
      return {};
    }
  };
  // null＝用預設的比例（見樣式）；拖過之後才變成固定的像素
  const sizes = { listWidth: LIST_WIDTH, graphWidth: null, authorWidth: null, detailHeight: null, ...readSizes() };
  // 舊版（側欄與右邊並排、各佔一半）存下來的寬度會讓終端機沒空間，超過上限的還原成預設
  [['listWidth', LIST_WIDTH]].forEach(([key, fallback]) => {
    if (!(sizes[key] <= MAX_SAVED_SIDE_WIDTH)) sizes[key] = fallback;
  });
  // 「變更」分頁套用側欄寬度的函式（面板建好才有）
  const sideWidth = { applyChanges: null };
  const saveSizes = () => {
    try {
      localStorage.setItem(SIZES_KEY, JSON.stringify(sizes));
    } catch {
      // 瀏覽器不讓存（無痕、被擋）就只在這次開著的時候有效
    }
  };
  // 變更清單裡收合起來的群組（'staged'、'unstaged'、'untracked'；底下的 repo 前面加「路徑|」）
  const COLLAPSED_KEY = 'pixel-agents-app:git-collapsed-groups';
  const readCollapsed = () => {
    try {
      return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]'));
    } catch {
      return new Set();
    }
  };
  const collapsedGroups = readCollapsed();
  const groupKeyOf = ({ section, kind }) => (section.repo ? `${section.repo}|${kind}` : kind);
  const toggleGroup = (key) => {
    if (!collapsedGroups.delete(key)) collapsedGroups.add(key);
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsedGroups]));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
    touch();
    render();
  };
  const clamp = ({ value, min, max }) => Math.max(min, Math.min(max, value));

  // 開著停靠區的 agent（agentId → 'git' | 'files'：左邊側欄顯示變更清單還是檔案樹）
  const openDocks = new Map();
  // 把終端機藏起來、檢視拉滿的 agent（Ctrl+` 切換，像 VS Code）
  const hiddenTerminals = new Set();
  // 把檢視（檔案內容、diff）收起來、終端機往上拉滿的 agent；跟 hiddenTerminals 互斥（兩個都藏就沒東西可看）
  const collapsedViews = new Set();
  // 把左邊側欄（檔案樹、變更清單…）收起來、只剩右邊檢視的 agent；每個 agent 各自記，切過去是它原本的樣子
  const collapsedSides = new Set();
  // 各 agent 檢視區開著的分頁（Git Graph、檔案、diff；像 VS Code 的編輯器分頁），頁面重新整理前都記著
  const editorsOf = new Map();
  const EMPTY_EDITOR = { tabs: [], activeId: null };
  // 打到一半的提交訊息：`agentId|repo` → 文字（切換 agent、不同 repo 都不會混在一起）
  const drafts = new Map();
  // 「檔案」分頁（git-files.js）；面板第一次建立時才建
  const filesRef = { tab: null };

  const emptyGraph = () => ({
    commits: [],
    rows: [],
    lanes: [],
    width: 1,
    hasMore: true,
    isLoading: false,
    // 正在往下載入更多（清單最下面那顆按鈕顯示「載入中…」）；背景重讀不算
    isLoadingMore: false,
    lastFetch: 0,
    error: null,
    // signature 是最前面 signatureLimit 筆的簽章（重讀時帶去問「有沒有變」）
    signature: '',
    signatureLimit: 0,
    // 畫好的列（hash → { key, el }）與展開的詳情（{ inputs, el }）：內容沒變就重用，不必每次重畫都重建幾千個節點
    rowEls: new Map(),
    detail: null,
    more: null,
    selectedHash: null,
    files: null,
    // 展開詳情的檔案樹裡反白的那個（鍵盤上下移動；Enter 才開 diff 分頁）
    focusedFile: null,
    // 展開詳情：作者／提交者 email、完整訊息（git_commit_info）；收起來的資料夾
    info: null,
    collapsedDirs: new Set(),
    // 上方工具列的篩選：只看哪幾個分支（完整名稱 refs/heads/…；空的＝全部）、要不要顯示遠端分支
    filter: { branches: [], isRemoteShown: true },
    // 分支選單的內容（git_branches 回的完整名稱；null＝還沒讀）
    branches: null,
    isLoadingBranches: false,
    // 搜尋：打的字、目前停在哪一筆（hash；null＝第一筆）。searchMemo 是上次算的結果，shownMatches 是畫面上標了記號的那幾列
    search: { query: '', hash: null },
    searchMemo: null,
    shownMatches: [],
  });

  // 一個資料夾下可以有好幾個 git repo（放了好幾個專案的資料夾、或 repo 裡還有 repo）：每個 repo 在側欄是一段（section），
  // 狀態、提交、圖譜各自獨立。view.repo 是檢視區正在看的那個（目前分頁屬於誰就是誰），記在這台電腦，下次從它開始
  const REPO_CHOICE_KEY = 'pixel-agents-app:git-repo-choice';
  const REPOS_STALE_MS = 10000;
  const repoChoices = () => {
    try {
      return JSON.parse(localStorage.getItem(REPO_CHOICE_KEY) ?? '{}') ?? {};
    } catch {
      return {};
    }
  };
  const savedRepoOf = (dir) => (dir ? (repoChoices()[dir] ?? null) : null);
  const saveRepoChoice = ({ dir, repo }) => {
    const { [dir]: _previous, ...others } = repoChoices();
    localStorage.setItem(REPO_CHOICE_KEY, JSON.stringify(repo ? { ...others, [dir]: repo } : others));
  };

  const newSection = (repo) => ({
    // repo 的路徑；null＝agent 的資料夾本身
    repo,
    status: null,
    // Rust 給的簽章，下次帶去問「有沒有變」
    statusSignature: null,
    error: null,
    lastFetch: 0,
    isLoading: false,
    graph: emptyGraph(),
    // 等使用者確認捨棄的檔案（`kind:path`）、提交框下面的通知
    confirming: null,
    notice: null,
    // 這次合併自動帶進提交框的訊息（見 updateCommitBox）；null＝沒有進行到一半的操作
    prefilled: null,
    isBusy: false,
    isGenerating: false,
    // 正在 fetch（Graph 工具列的按鈕）
    isFetching: false,
    // 展開或收起；null＝還沒決定（見 isSectionOpen）
    isOpen: null,
    // 畫面上那則通知是照哪一個 notice 物件畫的（undefined＝還沒畫過）
    shownNotice: undefined,
    // 畫面上的節點（見 sectionElOf）；節點留著重用，打字到一半不會被重畫打斷。listKey：變更清單上次是照什麼畫的
    el: null,
    listKey: null,
    // 清單上的列（`kind:path` → { key, el }，見 changeRowOf）與目前反白的那一列：換選取只改兩列的屬性，不重建整份清單
    rowEls: new Map(),
    shownSelection: null,
  });

  // 不開 agent 瀏覽資料夾（唯讀）：同一個檔案面板蓋住中間，用一個假的 agentId 記分頁與檔案樹。
  // id 是 null＝沒在瀏覽；shownAtOpen 是開始瀏覽時正在看的 agent，換了人就結束
  const browse = { id: null, directory: null, shownAtOpen: null, isLaunching: false };

  // 目前正在看的 agent 的資料；isDirty 表示畫面要重畫
  const view = {
    agentId: null,
    // agent 的工作資料夾：檔案、技能、shell 都看它
    dir: null,
    // 檢視區看哪個 repo（null＝資料夾本身）；repos 是資料夾底下找到的 repo 清單（null＝還沒問）
    repo: null,
    repos: null,
    reposAt: 0,
    isLoadingRepos: false,
    // repo（null 也算一個）→ section
    sections: new Map(),
    // 檢視區的分頁（見 git-calc.js 的 openTab）；變更 diff 看 selected，commit diff 看 commitDiff
    editor: EMPTY_EDITOR,
    commitDiff: null,
    selected: null,
    // Rust 整理好的並排 diff 與它的簽章
    diffView: null,
    diffKey: null,
    diffSignature: null,
    // 展開過的隱藏行：foldKey → 那一段的列（向 Rust 要來的）
    expanded: new Map(),
    isLoading: false,
    // 停靠區現在顯示哪一個：'git' | 'files'（沒開就是 undefined）
    dock: undefined,
    // 檔案分頁目前載入的是哪個 agent＋資料夾（變了就重新載入）
    filesKey: null,
    // 重畫後要把哪個清單裡被選的那列捲進可視範圍（鍵盤移動選取時用）：選擇器字串或 null
    reveal: null,
    isDirty: true,
  };
  const sectionOf = (repo) => {
    const key = repo ?? null;
    if (!view.sections.has(key)) view.sections.set(key, newSection(key));
    return view.sections.get(key);
  };
  const activeSection = () => sectionOf(view.repo);
  // view.status、view.graph…指的是檢視區正在看的那個 repo 的
  ['status', 'statusSignature', 'error', 'lastFetch', 'graph'].forEach((name) =>
    Object.defineProperty(view, name, {
      get: () => activeSection()[name],
      set: (value) => {
        activeSection()[name] = value;
      },
    }),
  );
  const touch = () => {
    view.isDirty = true;
    window.__paUiChanged?.();
  };
  // Git 指令對哪個資料夾下
  const dirOf = (section) => section.repo ?? view.dir;
  const gitDir = () => view.repo ?? view.dir;
  const resetView = ({ agentId }) => {
    const dir = agentId === browse.id ? browse.directory.path : (app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId) ?? null);
    Object.assign(view, {
      agentId,
      dir,
      repo: savedRepoOf(dir),
      repos: null,
      reposAt: 0,
      sections: new Map(),
      editor: editorsOf.get(agentId) ?? EMPTY_EDITOR,
      commitDiff: null,
      selected: null,
      diffView: null,
      diffKey: null,
      diffSignature: null,
      expanded: new Map(),
      reveal: null,
      filesKey: null,
    });
    // 還原的分頁可能屬於另一個 repo（別的 agent 看過同一個資料夾）：以分頁為準，標題與內容才會一致
    syncActiveTab();
  };

  // 側欄要列的各段：資料夾本身的 repo 排第一，其餘依路徑。還沒問到、或底下沒有任何 repo 時只有資料夾本身
  const repoEntries = () => (view.repos?.length ? view.repos : [{ path: view.dir, name: '', isRoot: true, branch: null, changes: null }]);
  const sectionEntries = () => repoEntries().map((entry) => ({ entry, section: sectionOf(entry.isRoot ? null : entry.path) }));
  const hasManyRepos = () => (view.repos?.length ?? 0) > 1;
  const folderNameOf = (path) => (path ?? '').replace(/[\\/]+$/, '').split(/[\\/]/).pop();
  const repoNameOf = (repo) => view.repos?.find(({ path, isRoot }) => (repo ? path === repo : isRoot))?.name || folderNameOf(repo ?? view.dir);

  // 各段展開或收起（`資料夾|repo` → true／false）。沒動過的：只有一個 repo、有變更、或正在看的那個展開，其他收著（一個資料夾可能有幾十個）
  const OPEN_SECTIONS_KEY = 'pixel-agents-app:git-open-sections';
  const readOpenSections = () => {
    try {
      return JSON.parse(localStorage.getItem(OPEN_SECTIONS_KEY) ?? '{}') ?? {};
    } catch {
      return {};
    }
  };
  const openKeyOf = (section) => `${view.dir}|${section.repo ?? ''}`;
  const isSectionOpen = ({ section, entry }) => {
    // 只在第一次決定：之後變更提交完了也不會自己收起來
    section.isOpen ??= readOpenSections()[openKeyOf(section)] ?? (!hasManyRepos() || section.repo === view.repo || (entry.changes ?? 0) > 0);
    return section.isOpen;
  };
  const setSectionOpen = ({ section, isOpen }) => {
    section.isOpen = isOpen;
    if (isOpen) section.lastFetch = 0;
    try {
      localStorage.setItem(OPEN_SECTIONS_KEY, JSON.stringify({ ...readOpenSections(), [openKeyOf(section)]: isOpen }));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
    touch();
    sync();
  };

  // ---- 提示與通知 ----

  const TOAST_MS = 2200;
  const toastTimer = { id: null };

  // 面板底部中間短暫出現的提示（複製成功、已復原…）
  const showToast = (text) => {
    const toast = document.querySelector(`#${PANEL_ID} .pa-git-toast`);
    if (!toast) return;
    toast.textContent = text;
    toast.hidden = false;
    clearTimeout(toastTimer.id);
    toastTimer.id = setTimeout(() => {
      toast.hidden = true;
    }, TOAST_MS);
  };

  // 某個 repo 提交框下面的通知：{ text, kind?, isError?, spinner?, ttl?, action?: { label, run } }。
  // ttl（毫秒）到了自動消失；消失前如果已經換成別則通知，就不去動新的那則
  const setNotice = ({ section, notice }) => {
    section.notice = notice;
    touch();
    if (notice?.ttl > 0) {
      setTimeout(() => {
        if (section.notice !== notice) return;
        section.notice = null;
        touch();
        render();
      }, notice.ttl);
    }
  };

  // 載入中：小轉圈＋文字
  const loadingBlock = (text) => {
    const block = element({ tag: 'div', className: 'pa-git-empty' });
    block.append(element({ tag: 'span', className: 'pa-git-spinner' }), document.createTextNode(text));
    return block;
  };

  // 錯誤：訊息＋「重試」按鈕
  const errorBlock = ({ text, onRetry }) => {
    const block = element({ tag: 'div', className: 'pa-git-error' });
    const retry = element({ tag: 'button', className: 'pa-git-link pa-git-retry', text: '重試', attributes: { type: 'button' } });
    retry.addEventListener('click', onRetry);
    block.append(document.createTextNode(text), retry);
    return block;
  };

  // ---- 提醒小標 ----

  const countBadge = (count) => element({ tag: 'span', className: 'pa-git-count-badge', text: String(count), attributes: { title: `有 ${count} 個還沒提交的變更` } });
  const stashBadge = (stashes) =>
    element({ tag: 'span', className: 'pa-git-stash-badge', text: `📦 ${stashes}`, attributes: { title: `有 ${stashes} 筆 stash（用 git stash 暫放起來的變更），記得去看看要不要取回` } });

  // 每個 agent 最近一次悄悄查到的結果：{ dir, changes, stashes, signature, lastFetch, isStale }。
  // isStale：查過之後檔案又有變動（監看通知的），要再查一次
  const peeks = new Map();
  const peeking = new Set();
  const peekStatus = async ({ agentId, dir }) => {
    if (peeking.has(agentId)) return;
    peeking.add(agentId);
    try {
      const previous = peeks.get(agentId);
      // 查的途中又有變動的話，onGitChanged 會再標回去
      if (previous) previous.isStale = false;
      // 帶上次的簽章：沒變 Rust 就只回 { unchanged: true }，不必傳整份變更清單
      const status = await invoke('git_status', { dir, known: previous?.signature ?? null });
      peeks.set(
        agentId,
        status.unchanged
          ? { ...previous, lastFetch: Date.now() }
          : { dir, changes: status.changes.length, stashes: status.stashes ?? 0, signature: status.signature, lastFetch: Date.now(), isStale: previous?.isStale ?? false },
      );
    } catch {
      // 這個資料夾不是 git 專案、或暫時查不到：不提醒，下次再試
      peeks.set(agentId, { dir, changes: 0, stashes: 0, signature: null, lastFetch: Date.now() });
    } finally {
      peeking.delete(agentId);
    }
  };

  // ---- 檔案監看 ----
  // Rust 端用 notify 監看 repo（見 git/watch.rs），有變動才發 git-changed 事件；前端收到就馬上重讀，
  // 不必每 3 秒問一次。監看正常時只留一個很慢的輪詢當保底；監看失敗（系統不給、事件登記不到）就維持原本的輪詢。

  const GIT_CHANGED_EVENT = 'git-changed';
  // listening：事件監聽登記的結果（Promise<boolean>）；dirs：資料夾 → { isWatched, hasFailed, isChecking, checkedAt }（見 git-calc.js 的
  // isWatchCheckDue）；changedAt：資料夾 → 最近一次變動通知的時間
  const watch = { listening: null, dirs: new Map(), changedAt: new Map() };
  const lastFetchOf = ({ dir, startedAt }) => calc.lastFetchAfter({ startedAt, changedAt: watch.changedAt.get(dir), now: Date.now() });

  const onGitChanged = (dir) => {
    watch.changedAt.set(dir, Date.now());
    [...view.sections.values()]
      .filter((section) => dirOf(section) === dir)
      .forEach((section) => {
        section.lastFetch = 0;
        section.graph.lastFetch = 0;
      });
    if ((view.dir === dir || gitDir() === dir) && view.dock === 'files') filesRef.tab?.refresh();
    peeks.forEach((peek) => {
      if (peek.dir === dir) peek.isStale = true;
    });
  };

  // 向 Tauri 登記 git-changed 事件的監聽（頁面沒有 @tauri-apps/api，直接用底層的 invoke）。只登記一次
  const listenForChanges = () => {
    watch.listening ??= (async () => {
      const handler = window.__TAURI_INTERNALS__.transformCallback((event) => onGitChanged(event.payload));
      await invoke('plugin:event|listen', { event: GIT_CHANGED_EVENT, target: { kind: 'Any' }, handler });
      // 監看數有上限而被擠掉、或 repo 被刪掉重建而失效的資料夾先改回定時輪詢；之後又要看它時會重新登記（ensureWatching）
      const lostHandler = window.__TAURI_INTERNALS__.transformCallback((event) => watch.dirs.delete(event.payload));
      await invoke('plugin:event|listen', { event: 'git-watch-lost', target: { kind: 'Any' }, handler: lostHandler });
      return true;
    })();
    return watch.listening;
  };

  const startWatching = async (dir) => {
    try {
      await listenForChanges();
      await invoke('git_watch', { dir });
      return true;
    } catch (error) {
      // 失敗會一直重試，同一個資料夾只在剛開始失敗時記一次
      if (!watch.dirs.get(dir)?.hasFailed) console.warn('Git 檔案監看無法使用，改用定時輪詢：', error);
      return false;
    }
  };

  // 要看某個資料夾時呼叫；重複呼叫沒有副作用。監看失敗的會再試，監看中的隔一陣子確認還有沒有效
  const ensureWatching = (dir) => {
    if (!dir) return;
    const entry = watch.dirs.get(dir);
    if (!calc.isWatchCheckDue({ entry, now: Date.now() })) return;
    const hasFailed = entry?.hasFailed ?? false;
    watch.dirs.set(dir, { isWatched: entry?.isWatched ?? false, hasFailed, isChecking: true, checkedAt: Date.now() });
    (async () => {
      const isWatched = await startWatching(dir);
      watch.dirs.set(dir, { isWatched, hasFailed: !isWatched, isChecking: false, checkedAt: Date.now() });
      // 失敗過、現在才監看成功：上次輪詢之後到現在的變動沒有人通知，補讀一次
      if (hasFailed && isWatched) onGitChanged(dir);
    })();
  };

  // 這個資料夾有在監看就用 watched 的間隔（保底），否則用 polling
  const pollInterval = ({ dir, polling, watched }) => (watch.dirs.get(dir)?.isWatched ? watched : polling);

  // ---- 樣式 ----

  const css = window.__paGitStyle.build({
    TOGGLE_ID,
    PANEL_ID,
    MENU_CLASS,
    MIN_PANE_WIDTH,
    ROW_HEIGHT,
    GRAPH_WIDTH_VAR,
    AUTHOR_WIDTH_VAR,
    HEADER_HEIGHT,
    UI_FONT,
    MONO_FONT,
  });

  // ---- 畫面：共用 ----

  const iconButton = ({ text, title, onClick, isDisabled = false }) => {
    const button = element({ tag: 'button', className: 'pa-git-icon', text, attributes: { type: 'button', title } });
    button.disabled = isDisabled;
    button.addEventListener('click', (event) => {
      event.stopPropagation();
      onClick();
    });
    return button;
  };

  // 程式碼配色（theme.js 依主題設定）：檢視與 diff 向 Rust 要上色結果時帶上
  const codePalette = () => document.documentElement.dataset.paCode ?? 'dark';

  // Rust 上好色的一行（[[文字, 顏色, 樣式位元], …]，見 files/highlight.rs 的 line_json）→ 一串 span
  const tokenSpans = (tokens) =>
    tokens.map(([content, color, bits]) => {
      const part = element({ tag: 'span', text: content });
      if (color) part.style.color = color;
      if (bits & 1) part.style.fontWeight = '700';
      if (bits & 2) part.style.fontStyle = 'italic';
      if (bits & 4) part.style.textDecoration = 'underline';
      return part;
    });

  // ---- diff 的 blame：點一行就框起來，並在那行最後淡淡顯示誰、多久前、哪個 commit 改的（左邊看舊版本、右邊看新版本）----
  // picked：點了哪個 diff（scope）的哪一側第幾行。cache：（版本、檔案、內容簽章）→ { data, isFailed }，同一份只問一次，
  // 問不到（未追蹤、第一個 commit 沒有上一版）也記住不重試；換了 diff 就整個清掉
  const diffBlame = { picked: null, cache: new Map() };
  const pickDiffLine = ({ scope, side, no }) => {
    if (diffBlame.picked?.scope !== scope) diffBlame.cache.clear();
    diffBlame.picked = { scope, side, no };
  };
  // blame：{ path, signature, revs: { left, right } }；rev 是 git_blame 的版本，'worktree'＝工作區，null＝這一側不查
  const showDiffBlame = ({ grid, scope, blame }) => {
    const { picked } = diffBlame;
    if (!blame || picked?.scope !== scope) return;
    const cell = grid.querySelector(`.pa-git-cell[data-side="${picked.side}"][data-no="${picked.no}"]`);
    if (!cell) return;
    cell.classList.add('is-current');
    const rev = blame.revs[picked.side];
    if (rev == null) return;
    const key = `${gitDir()}|${rev}|${blame.path}|${blame.signature ?? ''}`;
    const cached = diffBlame.cache.get(key);
    if (!cached) {
      diffBlame.cache.set(key, { data: null, isFailed: false });
      invoke('git_blame', { dir: gitDir(), path: blame.path, rev: rev === 'worktree' ? null : rev })
        .then((data) => diffBlame.cache.get(key) && Object.assign(diffBlame.cache.get(key), { data }))
        .catch(() => diffBlame.cache.get(key) && Object.assign(diffBlame.cache.get(key), { isFailed: true }))
        // 回來了就補在同一份 diff 上（還在畫面上的話）；整份重畫要重建幾萬個節點
        .finally(() => grid.isConnected && showDiffBlame({ grid, scope, blame }));
      return;
    }
    const entry = cached.data?.commits[cached.data.lines[picked.no - 1]];
    if (!entry) return;
    const { text, title } = calc.blameLabel({ entry, now: Math.floor(Date.now() / 1000) });
    // 左右兩側各問一次，後回來的那次會再走到這裡：先拿掉已經標上的
    grid.querySelector('.pa-git-blame')?.remove();
    cell.querySelector('.pa-git-code')?.append(element({ tag: 'span', className: 'pa-git-blame', text, attributes: { title } }));
  };

  // 變更 diff 左右兩側各是哪個版本（git_blame 的 rev）：未暫存＝暫存區 ↔ 工作區、已暫存＝HEAD ↔ 暫存區；
  // 未追蹤的新檔案沒有歷史可查（只框起點的那行）
  const CHANGE_BLAME_REVS = {
    unstaged: { left: ':', right: 'worktree' },
    staged: { left: 'HEAD', right: ':' },
  };

  // 逐行留言與選取回報（diff-comments.js）
  const comments = window.__paDiffComments.create({
    app,
    element,
    iconButton,
    showToast,
    requestRender: () => {
      touch();
      render();
    },
  });
  // 這個 diff 是哪個檔案的哪個版本。Claude 在 agent 的資料夾工作：repo 根目錄不是那個資料夾時，相對路徑它找不到，改給完整路徑
  const reviewContext = ({ scope, path, version, isWorktree }) => {
    const plain = (folder) => (folder ?? '').replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();
    const joined = absolutePathOf({ path });
    // Claude 要跟它自己一樣的路徑格式（跟 git-files.js 的選取回報相同）
    const absolutePath = /^[A-Za-z]:/.test(joined) ? joined.replaceAll('/', '\\') : joined;
    const isAtRoot = plain(view.status?.root ?? gitDir()) === plain(view.dir);
    return { agentId: view.agentId, dir: view.dir, scope: `${gitDir()}|${scope}`, path: isAtRoot ? path : absolutePath, absolutePath, version, isWorktree };
  };
  const CHANGE_VERSIONS = { staged: '已暫存的變更', unstaged: '未暫存的變更', untracked: '未追蹤的新檔案', conflict: '合併衝突' };

  // 並排的 diff。diffView 是 Rust 整理好的內容（見 git/diffview.rs）：{ kind: 'empty' | 'raw' | 'rows', … }，null＝載入中。
  // scope 讓「隱藏行」的展開狀態在換檔案、重新整理後仍對得上；fetchFold({ id }) 向 Rust 要某一段隱藏行的內容。
  // blame 見 showDiffBlame；context 見 reviewContext。回傳 { fragment, stats }：stats 是 { added, removed }，不是文字差異時是 null
  const renderDiffView = ({ diffView, scope, fetchFold, blame, context }) => {
    const fragment = document.createDocumentFragment();
    if (diffView == null) {
      fragment.append(loadingBlock('載入中…'));
      return { fragment, stats: null };
    }
    if (diffView.kind === 'empty') {
      fragment.append(element({ tag: 'div', className: 'pa-git-empty', text: '沒有可顯示的文字差異（可能是空檔案、權限變更或二進位檔）' }));
      return { fragment, stats: null };
    }
    // 沒有 @@ 的內容（二進位檔、只改權限、讀取錯誤）直接顯示原文
    if (diffView.kind === 'raw') {
      fragment.append(element({ tag: 'pre', className: 'pa-git-raw', text: diffView.text }));
      return { fragment, stats: null };
    }
    const renderRow = (row) => {
      const rowEl = element({ tag: 'div', className: 'pa-git-row' });
      rowEl.append(
        ...[['left', row.left], ['right', row.right]].map(([sideName, side]) => {
          const cell = element({ tag: 'div', className: 'pa-git-cell', attributes: { 'data-kind': side?.kind ?? 'empty', 'data-side': sideName, ...(side ? { 'data-no': String(side.no) } : {}) } });
          if (side) {
            // 有上色結果就照片段畫（沒有的是舊格式或認不得的語法）
            const code = element({ tag: 'span', className: 'pa-git-code', text: side.tokens ? '' : side.text });
            if (side.tokens) code.append(...tokenSpans(side.tokens));
            cell.append(element({ tag: 'span', className: 'pa-git-no', text: String(side.no), attributes: { title: '點行號：在這行留言給 Claude' } }), code);
          }
          return cell;
        }),
      );
      // 「上一處／下一處變更」要跳到的列：每段改動的第一列
      if (row.isChangeStart) rowEl.firstChild.setAttribute('data-change-start', '');
      return rowEl;
    };
    const grid = element({ tag: 'div', className: 'pa-git-sbs' });
    diffView.items.forEach((item) => {
      if (item.row) return grid.append(renderRow(item.row));
      const foldKey = `${scope}:${item.fold.id}`;
      const expanded = view.expanded.get(foldKey);
      if (expanded) return expanded.forEach((row) => grid.append(renderRow(row)));
      const button = element({ tag: 'button', className: 'pa-git-fold', text: `⋯ ${item.fold.len} 條隱藏行（點一下展開）`, attributes: { type: 'button' } });
      button.addEventListener('click', async () => {
        try {
          view.expanded.set(foldKey, await fetchFold({ id: item.fold.id }));
        } catch (error) {
          return showToast(`無法展開：${error}`);
        }
        touch();
        render();
      });
      grid.append(button);
    });
    comments.attach({ grid, context });
    grid.addEventListener('click', (event) => {
      const cell = event.target.closest('.pa-git-cell[data-no]');
      // 拖曳選取文字不算點一行
      if (!cell || document.getSelection()?.isCollapsed === false) return;
      pickDiffLine({ scope, side: cell.dataset.side, no: Number(cell.dataset.no) });
      grid.querySelector('.pa-git-cell.is-current')?.classList.remove('is-current');
      grid.querySelector('.pa-git-blame')?.remove();
      showDiffBlame({ grid, scope, blame });
    });
    showDiffBlame({ grid, scope, blame });
    fragment.append(grid);
    // Rust 截斷過長的 diff 時會在最後一行加「… 內容太長」
    if (diffView.note) fragment.append(element({ tag: 'div', className: 'pa-git-note', text: diffView.note }));
    return { fragment, stats: { added: diffView.added, removed: diffView.removed } };
  };

  const renderFileLabel = ({ path }) => {
    const { name, dir } = splitPath(path);
    return [
      element({ tag: 'span', className: 'pa-git-name', text: name, attributes: { title: path } }),
      element({ tag: 'span', className: 'pa-git-dir', text: dir, attributes: { title: path } }),
    ];
  };

  // 跳到上一處／下一處變更；到頭了就繞回另一端。scroller 是捲動的 diff 區
  const jumpChange = ({ scroller, direction }) => {
    const starts = [...scroller.querySelectorAll('[data-change-start]')];
    if (starts.length === 0) return;
    const top = scroller.getBoundingClientRect().top;
    const offsetOf = (el) => el.getBoundingClientRect().top - top;
    const target =
      direction === 'next'
        ? starts.find((el) => offsetOf(el) > NAV_MARGIN + 1) ?? starts[0]
        : [...starts].reverse().find((el) => offsetOf(el) < NAV_MARGIN - 1) ?? starts[starts.length - 1];
    scroller.scrollTop += offsetOf(target) - NAV_MARGIN;
  };

  // diff 上方的標題列：檔名、+N −M、開啟檔案、上一處／下一處；沒有檔案時整條藏起來。isMissing＝檔案已不在工作區（刪除），不放開啟檔案
  // hasJumps：沒有行數統計但有地方可以跳（衝突檔的每個衝突區塊）
  const renderDiffHead = ({ headEl, path, stats, scroller, isMissing = false, hasJumps = false }) => {
    headEl.hidden = path == null;
    if (path == null) return headEl.replaceChildren();
    const hasChanges = hasJumps || (stats != null && stats.added + stats.removed > 0);
    const nav = element({ tag: 'span', className: 'pa-git-diffnav' });
    const sendButton = comments.sendButton(view.agentId);
    if (sendButton) nav.append(sendButton);
    if (!isMissing) nav.append(openFileButton({ path }));
    nav.append(
      iconButton({ text: '↑', title: '上一處變更', onClick: () => jumpChange({ scroller, direction: 'prev' }), isDisabled: !hasChanges }),
      iconButton({ text: '↓', title: '下一處變更', onClick: () => jumpChange({ scroller, direction: 'next' }), isDisabled: !hasChanges }),
    );
    const stat = element({ tag: 'span', className: 'pa-git-stat' });
    if (stats) {
      stat.append(
        element({ tag: 'span', className: 'pa-git-stat-add', text: `+${stats.added}` }),
        element({ tag: 'span', className: 'pa-git-stat-del', text: `−${stats.removed}` }),
      );
    }
    headEl.replaceChildren(...renderFileLabel({ path }), stat, nav);
  };

  // ---- 畫面：變更分頁 ----

  // action 成功時回傳要顯示的通知（沒有就回 null）；失敗時顯示錯誤，並附「重試」按鈕
  const runAction = async ({ section, action }) => {
    if (section.isBusy) return;
    section.isBusy = true;
    section.confirming = null;
    touch();
    render();
    try {
      setNotice({ section, notice: await action() });
    } catch (error) {
      setNotice({ section, notice: { text: String(error), isError: true, action: { label: '重試', run: () => runAction({ section, action }) } } });
    } finally {
      section.isBusy = false;
      // 下一個計時週期就會重新讀 git status
      section.lastFetch = 0;
      section.graph.lastFetch = 0;
      touch();
      render();
    }
  };

  const stage = ({ section, paths }) =>
    runAction({
      section,
      action: async () => {
        await invoke('git_stage', { dir: dirOf(section), paths });
        return null;
      },
    });
  const unstage = ({ section, paths }) =>
    runAction({
      section,
      action: async () => {
        await invoke('git_unstage', { dir: dirOf(section), paths });
        return null;
      },
    });

  // 把剛捨棄的變更套回去
  const restoreDiscarded = ({ section, backup }) =>
    runAction({
      section,
      action: async () => {
        await invoke('git_restore_discarded', { dir: dirOf(section), backup });
        return { text: '✓ 已復原捨棄的變更', kind: 'success', ttl: NOTICE_SUCCESS_MS };
      },
    });

  // 已追蹤的檔案捨棄前 Rust 端會先備份（回傳 backup），所以可以在 NOTICE_UNDO_MS 內按「復原」；未追蹤的新檔案進資源回收筒
  const discard = ({ section, path, kind }) =>
    runAction({
      section,
      action: async () => {
        const result = await invoke('git_discard', { dir: dirOf(section), path, kind: kind === 'untracked' ? 'untracked' : 'tracked' });
        const { name } = splitPath(path);
        return result.backup
          ? { text: `已捨棄 ${name} 的變更`, ttl: NOTICE_UNDO_MS, action: { label: '復原', run: () => restoreDiscarded({ section, backup: result.backup }) } }
          : { text: `已把 ${name} 移到資源回收筒`, ttl: NOTICE_SUCCESS_MS };
      },
    });

  // ---- 合併衝突 ----

  const conflictsOf = (section) => groupsOf(section).find(({ kind }) => kind === 'conflict')?.files ?? [];
  // 整個檔案選一邊（side：ours＝目前的、theirs＝來源的）；restart＝還原成剛衝突的樣子重來
  const TAKE_DONE = { ours: '整個檔案用目前變更', theirs: '整個檔案用來源變更', restart: '已還原成衝突的樣子' };
  const restartConflict = ({ section, path }) => takeConflictSide({ section, path, side: 'restart' });
  const takeConflictSide = ({ section, path, side }) =>
    runAction({
      section,
      action: async () => {
        await invoke('git_conflict_take', { dir: dirOf(section), path, side });
        const text = `${splitPath(path).name}：${TAKE_DONE[side]}`;
        return side === 'restart' ? { text, ttl: NOTICE_SUCCESS_MS } : { text, ttl: NOTICE_UNDO_MS, action: { label: '重來這個檔案', run: () => restartConflict({ section, path }) } };
      },
    });
  // 解掉檢視區那個檔案的一個衝突區塊；整個檔案都解完時 Rust 會順手暫存
  const resolveConflict = ({ path, index, choice, signature }) => {
    const section = activeSection();
    return runAction({
      section,
      action: async () => {
        const { remaining } = await invoke('git_conflict_resolve', { dir: dirOf(section), path, index, choice, signature });
        const undo = { label: '重來這個檔案', run: () => restartConflict({ section, path }) };
        return remaining === 0
          ? { text: `✓ ${splitPath(path).name} 的衝突都解完了，已暫存`, kind: 'success', ttl: NOTICE_UNDO_MS, action: undo }
          : { text: `${splitPath(path).name}：還有 ${remaining} 個衝突`, ttl: NOTICE_UNDO_MS, action: undo };
      },
    });
  };
  // 三顆按鈕解不了的（要手動混寫）：把衝突的檔案交給正在看的 Claude。只送一行請求，不替它決定怎麼解
  const askAgentToResolve = ({ section, paths }) => {
    if (!(window.__paSecurity?.canRun() ?? false)) return showToast('正在看 Claude 的時候才能交給它解');
    window.__paSkills.send(calc.conflictRequest({ root: section.status?.root ?? dirOf(section), operation: section.status?.operation, paths }));
    showToast('已經把衝突交給 Claude，解完的檔案會移到「暫存的變更」');
  };
  const abortOperation = async (section) => {
    const label = calc.OPERATION_LABELS[section.status?.operation?.kind] ?? '合併';
    const isSure = await window.__paUi.confirm({ title: `中止這次${label}？`, lines: ['會回到開始之前的樣子，已經解好的衝突也會一起還原。'], okText: '中止' });
    if (!isSure) return;
    const draftKey = draftKeyOf(section);
    const prefilled = section.prefilled;
    runAction({
      section,
      action: async () => {
        await invoke('git_operation_abort', { dir: dirOf(section) });
        // 自動帶入的合併訊息沒被改過就一起清掉
        replaceDraft({ draftKey, text: '', shouldReplace: (current) => current.trim() === (prefilled ?? '').trim() });
        return { text: `已中止${label}`, ttl: NOTICE_SUCCESS_MS };
      },
    });
  };

  // 衝突檔的檢視：一般內容照原樣，每個衝突區塊上面一排「接受目前變更｜接受來源變更｜接受兩者變更」（跟 VS Code 一樣）。
  // 目前＝這個分支現在的內容（<<<<<<< 那一邊）、來源＝要合進來的（>>>>>>> 那一邊）
  const CONFLICT_CHOICES = [
    { choice: 'ours', text: '接受目前變更' },
    { choice: 'theirs', text: '接受來源變更' },
    { choice: 'both', text: '接受兩者變更' },
  ];
  const conflictSide = ({ side, title, label, text }) => {
    const box = element({ tag: 'div', className: 'pa-git-conflict-side', attributes: { 'data-side': side } });
    box.append(element({ tag: 'div', className: 'pa-git-conflict-label', text: label ? `${title}（${label}）` : title }), element({ tag: 'pre', text: text || '（這一邊沒有內容）' }));
    return box;
  };
  const renderConflictView = ({ path, conflictView }) => {
    const section = activeSection();
    const root = element({ tag: 'div', className: 'pa-git-conflict' });
    const blocks = conflictView.segments.filter((segment) => segment.text == null);
    const hint =
      conflictView.isMissing
        ? '這個檔案在其中一邊被刪掉了，沒有內容可以逐段比對：用下面的按鈕決定整個檔案要留哪一邊。'
        : blocks.length === 0
          ? '這個檔案裡沒有衝突標記（可能是一邊刪除、一邊修改，或已經在別處解完）：選一邊，或在清單上按「+」標記為已解決。'
          : `還有 ${blocks.length} 個衝突${section.status?.operation?.kind === 'rebase' ? '。rebase 時「目前」是要接上去的那個分支，「來源」是你正在重放的 commit' : ''}`;
    const bar = element({ tag: 'div', className: 'pa-git-conflict-bar' });
    const barButton = ({ text, title, onClick }) => {
      const button = element({ tag: 'button', className: 'pa-git-btn', text, attributes: { type: 'button', title } });
      button.addEventListener('click', onClick);
      return button;
    };
    bar.append(
      element({ tag: 'span', text: hint }),
      element({ tag: 'span', className: 'pa-git-spacer' }),
      barButton({ text: '整檔用目前的', title: '整個檔案用目前變更（這個分支的版本）', onClick: () => takeConflictSide({ section, path, side: 'ours' }) }),
      barButton({ text: '整檔用來源的', title: '整個檔案用來源變更（合進來的版本）', onClick: () => takeConflictSide({ section, path, side: 'theirs' }) }),
      barButton({ text: '交給 Claude 解', title: '請正在看的 Claude 解這個檔案的衝突（要手動混寫兩邊時用）', onClick: () => askAgentToResolve({ section, paths: [path] }) }),
    );
    root.append(bar);
    const indexOf = { next: 0 };
    conflictView.segments.forEach((segment) => {
      if (segment.text != null) return root.append(element({ tag: 'pre', className: 'pa-git-conflict-plain', text: segment.text }));
      const index = indexOf.next;
      indexOf.next += 1;
      const block = element({ tag: 'div', className: 'pa-git-conflict-block', attributes: { 'data-change-start': '' } });
      const actions = element({ tag: 'div', className: 'pa-git-conflict-actions' });
      actions.append(
        ...CONFLICT_CHOICES.map(({ choice, text }) => {
          const button = element({ tag: 'button', className: 'pa-git-link', text, attributes: { type: 'button' } });
          button.addEventListener('click', () => resolveConflict({ path, index, choice, signature: conflictView.signature }));
          return button;
        }),
        element({ tag: 'span', className: 'pa-git-conflict-line', text: `第 ${segment.line} 行` }),
      );
      block.append(
        actions,
        conflictSide({ side: 'ours', title: '目前變更', label: segment.oursLabel, text: segment.ours }),
        ...(segment.base == null ? [] : [conflictSide({ side: 'base', title: '兩邊共同的原始版本', label: '', text: segment.base })]),
        conflictSide({ side: 'theirs', title: '來源變更', label: segment.theirsLabel, text: segment.theirs }),
      );
      root.append(block);
    });
    return root;
  };

  const draftKeyOf = (section) => `${view.agentId}|${section.repo ?? ''}`;
  // 改掉草稿，畫面上那個輸入框也跟著換（途中切走再切回來時，輸入框已經是新的）。shouldReplace 看目前的字決定要不要換
  const replaceDraft = ({ draftKey, text, shouldReplace = () => true }) => {
    if (text) drafts.set(draftKey, text);
    else drafts.delete(draftKey);
    const section = [...view.sections.values()].find((candidate) => draftKeyOf(candidate) === draftKey);
    const textarea = section?.el?.querySelector('.pa-git-message');
    if (!textarea || !shouldReplace(textarea.value)) return null;
    textarea.value = text;
    autosizeMessage(textarea);
    return textarea;
  };
  // 合併、rebase…到一半時這顆是「繼續」：merge／cherry-pick／revert 用框裡的訊息提交，rebase 沿用原本的訊息（框可以是空的）
  const commit = ({ section, textarea }) => {
    const message = textarea.value.trim();
    const operation = section.status?.operation ?? null;
    if (!message && operation?.kind !== 'rebase') return;
    const draftKey = draftKeyOf(section);
    runAction({
      section,
      action: async () => {
        const summary = await invoke(operation ? 'git_operation_continue' : 'git_commit', { dir: dirOf(section), message });
        // 提交途中又打了別的字就留著
        replaceDraft({ draftKey, text: '', shouldReplace: (current) => current.trim() === message });
        return { text: `✓ ${summary || '已提交'}`, kind: 'success', ttl: NOTICE_SUCCESS_MS };
      },
    });
  };

  // 跟遠端同步。git 的錯誤很長，只留說明原因的那幾行（見 git-calc.js 的 remoteErrorSummary）
  const REMOTE_ACTIONS = { pull: { command: 'git_pull', label: 'Pull', doing: '正在從遠端拉下更新…' }, push: { command: 'git_push', label: 'Push', doing: '正在推上遠端…' } };
  const lastLines = ({ text, count }) => String(text).split('\n').filter(Boolean).slice(-count).join(' ');
  const syncRemote = ({ section, kind }) => {
    const { command, label, doing } = REMOTE_ACTIONS[kind];
    return runAction({
      section,
      action: async () => {
        setNotice({ section, notice: { text: doing, spinner: true } });
        render();
        const result = await invoke(command, { dir: dirOf(section) }).catch((error) => {
          throw `${label} 失敗：${calc.remoteErrorSummary(error)}`;
        });
        return { text: `✓ ${label} 完成${result ? `：${lastLines({ text: result, count: 1 })}` : ''}`, kind: 'success', ttl: NOTICE_SUCCESS_MS };
      },
    });
  };

  // 訊息框依內容長高（產生的訊息可能有好幾行），最高 MESSAGE_MAX_HEIGHT
  const autosizeMessage = (textarea) => {
    textarea.style.height = 'auto';
    textarea.style.height = `${Math.min(textarea.scrollHeight + 2, MESSAGE_MAX_HEIGHT)}px`;
  };

  // 請 Claude（claude -p）根據已暫存的變更寫提交訊息，填進輸入框讓使用者改；不會自動提交
  const generateMessage = async (section) => {
    if (section.isGenerating || section.isBusy) return;
    const draftKey = draftKeyOf(section);
    section.isGenerating = true;
    setNotice({ section, notice: { text: 'Claude 正在讀已暫存的變更，寫提交訊息…', spinner: true } });
    render();
    try {
      const message = await invoke('git_generate_message', { dir: dirOf(section) });
      setNotice({ section, notice: null });
      // 途中換到別的 agent：草稿留著，不搶游標
      replaceDraft({ draftKey, text: message })?.focus();
    } catch (error) {
      setNotice({ section, notice: { text: String(error), isError: true, action: { label: '重試', run: () => generateMessage(section) } } });
    } finally {
      section.isGenerating = false;
      touch();
      render();
    }
  };

  const groupsOf = (section) => (section.status ? groupChanges(section.status.changes) : []);

  const updateCommitBox = (section) => {
    const find = (selector) => section.el.querySelector(selector);
    const textarea = find('.pa-git-message');
    const button = find('.pa-git-commit');
    const notice = find('.pa-git-notice');
    const hasStaged = groupsOf(section).some(({ kind, files }) => kind === 'staged' && files.length > 0);
    // 合併、rebase…到一半：提交鈕變成「繼續」，衝突解完才能按；多一顆「中止」
    const operation = section.status?.operation ?? null;
    const conflicts = conflictsOf(section).length;
    const isRebase = operation?.kind === 'rebase';
    const isLocked = section.isBusy || section.isGenerating || (operation ? conflicts > 0 : !hasStaged);
    // git 準備好的合併訊息：每次操作只帶入一次，框裡已經有字就不蓋
    if (operation?.message && section.prefilled !== operation.message) {
      section.prefilled = operation.message;
      replaceDraft({ draftKey: draftKeyOf(section), text: operation.message, shouldReplace: (current) => current.trim() === '' });
    }
    if (!operation && section.prefilled != null) section.prefilled = null;
    const banner = find('.pa-git-operation');
    if (banner.hidden === Boolean(operation)) banner.hidden = !operation;
    setIfChanged({ el: banner, name: 'textContent', value: operation ? calc.operationSummary({ operation, conflicts }) : '' });
    const abort = find('.pa-git-abort');
    if (abort.hidden === Boolean(operation)) abort.hidden = !operation;
    if (abort.disabled !== section.isBusy) abort.disabled = section.isBusy;
    // 每次重畫每一段都會走到這裡（資料夾底下可能有幾十個 repo）：值沒變的不寫
    const placeholder = isRebase ? 'rebase 沿用原本的 commit 訊息，不用填' : `訊息（Ctrl+Enter ${operation ? '繼續' : `提交到 ${section.status?.branch ?? ''}`}）`;
    setIfChanged({ el: textarea, name: 'placeholder', value: placeholder });
    setIfChanged({ el: button, name: 'textContent', value: operation ? '✓ 繼續' : '✓ 提交' });
    button.disabled = isLocked || (!isRebase && textarea.value.trim() === '');
    const continueTitle = conflicts > 0 ? `還有 ${conflicts} 個檔案的衝突沒解` : '衝突都解完了：完成這次操作';
    setIfChanged({ el: button, name: 'title', value: operation ? continueTitle : hasStaged ? '提交暫存的變更' : '先暫存要提交的檔案' });
    const canCheck = Boolean(section.status) && (window.__paSecurity?.canRun() ?? false);
    const security = find('.pa-git-security');
    if (security.disabled === canCheck) security.disabled = !canCheck;
    setIfChanged({ el: security, name: 'title', value: canCheck ? '請正在看的 Claude 檢查這個 repo 有沒有資安問題（只檢查，不改檔案）' : '正在看 Claude 的時候才能用' });
    const generate = find('.pa-git-generate');
    generate.disabled = isLocked;
    if (generate.dataset.generating !== String(section.isGenerating)) {
      generate.dataset.generating = String(section.isGenerating);
      generate.replaceChildren(
        ...(section.isGenerating ? [element({ tag: 'span', className: 'pa-git-spinner' }), document.createTextNode('產生中…')] : [document.createTextNode('✨ 產生')]),
      );
    }
    // 通知：轉圈圈、文字、可能還有「復原」「重試」按鈕。每則通知是一個新物件，同一個就是已經畫好了
    const current = section.notice;
    if (section.shownNotice === current) return;
    section.shownNotice = current;
    notice.hidden = !current;
    notice.dataset.error = String(Boolean(current?.isError));
    notice.dataset.kind = current?.kind ?? '';
    notice.replaceChildren();
    if (!current) return;
    if (current.spinner) notice.append(element({ tag: 'span', className: 'pa-git-spinner' }));
    notice.append(element({ tag: 'span', text: current.text }));
    if (current.action) {
      const link = element({ tag: 'button', className: 'pa-git-link', text: current.action.label, attributes: { type: 'button' } });
      link.addEventListener('click', () => {
        setNotice({ section, notice: null });
        current.action.run();
      });
      notice.append(link);
    }
  };

  // 像 VS Code 變更清單的「開啟檔案」：紙張加右上角箭頭，開在「📁 檔案」面板
  const openFileButton = ({ path, section = activeSection() }) => {
    const button = iconButton({ text: '', title: '開啟檔案', onClick: () => app().openInFiles(absolutePathOf({ path, section })) });
    const svg = svgElement({ tag: 'svg', attributes: { width: 14, height: 14, viewBox: '0 0 16 16', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.3 } });
    svg.append(
      svgElement({ tag: 'path', attributes: { d: 'M9 1.5H3.5v13h9V8' } }),
      svgElement({ tag: 'path', attributes: { d: 'M10 1.5h4.5V6M14.5 1.5 8.5 7.5' } }),
    );
    button.append(svg);
    return button;
  };

  const renderChangeRow = ({ section, kind, file }) => {
    const letter = letterOf({ kind, file });
    const confirmKey = `${kind}:${file.path}`;
    // 反白由 showSelection 標（換選取時只改那兩列）
    const row = element({
      tag: 'div',
      className: 'pa-git-file',
      attributes: { role: 'option', title: `${kind === 'untracked' ? '未追蹤' : LETTER_LABELS[letter] ?? letter}：${file.path}`, 'aria-selected': 'false' },
    });
    row.addEventListener('click', () => selectChange({ section, kind, path: file.path }));
    row.addEventListener('dblclick', () => selectChange({ section, kind, path: file.path, isPinned: true }));
    drag.attach(row, () => dragEntryOf({ path: file.path, section }));
    row.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      selectChange({ section, kind, path: file.path });
      openFileMenu({
        event,
        path: file.path,
        section,
        isMissing: letter === 'D',
        leading: [openInFilesItem({ path: file.path, isMissing: letter === 'D', section }), revealInFilesItem({ path: file.path, isMissing: letter === 'D', section })],
        extra:
          kind === 'conflict'
            ? [
                { label: '整個檔案用目前變更', onClick: () => takeConflictSide({ section, path: file.path, side: 'ours' }) },
                { label: '整個檔案用來源變更', onClick: () => takeConflictSide({ section, path: file.path, side: 'theirs' }) },
                { label: '標記為已解決（暫存）', onClick: () => stage({ section, paths: [file.path] }) },
                { label: '交給 Claude 解', onClick: () => askAgentToResolve({ section, paths: [file.path] }) },
              ]
            : [
                { label: kind === 'staged' ? '取消暫存' : '暫存', onClick: () => (kind === 'staged' ? unstage : stage)({ section, paths: [file.path] }) },
                ...(kind === 'staged' ? [] : [{ label: '捨棄變更…', onClick: () => askDiscard({ section, confirmKey }) }]),
              ],
      });
    });
    row.append(window.__paGitFiles.fileIconOf({ name: splitPath(file.path).name, element }), ...renderFileLabel({ path: file.path }));
    if (section.confirming === confirmKey) {
      const confirm = element({ tag: 'span', className: 'pa-git-confirm' });
      const question = kind === 'untracked' ? '移到資源回收筒？' : '捨棄這個檔案的變更？';
      const yes = element({ tag: 'button', className: 'pa-git-btn', text: '確定', attributes: { type: 'button' } });
      const no = element({ tag: 'button', className: 'pa-git-btn', text: '取消', attributes: { type: 'button' } });
      yes.addEventListener('click', (event) => (event.stopPropagation(), discard({ section, path: file.path, kind })));
      no.addEventListener('click', (event) => {
        event.stopPropagation();
        section.confirming = null;
        touch();
        render();
      });
      confirm.append(element({ tag: 'span', text: question }), yes, no);
      row.append(confirm);
      return row;
    }
    const actions = element({ tag: 'span', className: 'pa-git-actions' });
    // 已刪除的檔案沒東西可開
    if (letter !== 'D') actions.append(openFileButton({ path: file.path, section }));
    if (kind === 'conflict') {
      actions.append(
        iconButton({ text: '◀', title: '整個檔案用目前變更（這個分支的版本）', onClick: () => takeConflictSide({ section, path: file.path, side: 'ours' }) }),
        iconButton({ text: '▶', title: '整個檔案用來源變更（合進來的版本）', onClick: () => takeConflictSide({ section, path: file.path, side: 'theirs' }) }),
        iconButton({ text: '+', title: '標記為已解決（暫存）', onClick: () => stage({ section, paths: [file.path] }) }),
      );
    } else if (kind === 'staged') {
      actions.append(iconButton({ text: '−', title: '取消暫存', onClick: () => unstage({ section, paths: [file.path] }) }));
    } else {
      actions.append(
        iconButton({
          text: '↺',
          title: kind === 'untracked' ? '刪除這個新檔案（移到資源回收筒）' : '捨棄變更',
          onClick: () => askDiscard({ section, confirmKey }),
        }),
        iconButton({ text: '+', title: '暫存', onClick: () => stage({ section, paths: [file.path] }) }),
      );
    }
    row.append(actions, element({ tag: 'span', className: 'pa-git-letter', text: letter, attributes: { 'data-letter': letter } }));
    return row;
  };

  // 清單的一列：狀態字母、是不是正在等確認捨棄都沒變，就用上次畫好的（previous 是上次的 section.rowEls）。
  // 變更上千個檔案時，agent 每寫一個檔狀態就更新一次，不必每次重建整份清單
  const changeRowOf = ({ section, kind, file, previous }) => {
    const id = `${kind}:${file.path}`;
    const key = `${letterOf({ kind, file })}:${section.confirming === id}`;
    const cached = previous.get(id);
    const entry = cached?.key === key ? cached : { key, el: renderChangeRow({ section, kind, file }) };
    section.rowEls.set(id, entry);
    return entry.el;
  };

  // 回傳清單裡依序的節點：每一組的標題列，接著它的檔案
  const renderChangeList = ({ section, groups, previous }) =>
    groups.flatMap(({ kind, title, files }) => {
      const groupKey = groupKeyOf({ section, kind });
      const isCollapsed = collapsedGroups.has(groupKey);
      const header = element({
        tag: 'div',
        className: 'pa-git-group',
        attributes: { role: 'button', 'aria-expanded': String(!isCollapsed), title: isCollapsed ? '點一下展開' : '點一下收合' },
      });
      header.addEventListener('click', () => toggleGroup(groupKey));
      const paths = files.map((file) => file.path);
      header.append(
        element({ tag: 'span', className: 'pa-git-chevron', text: isCollapsed ? '▸' : '▾' }),
        element({ tag: 'span', text: title }),
        element({ tag: 'span', className: 'pa-git-count', text: String(files.length) }),
        element({ tag: 'span', className: 'pa-git-spacer' }),
        kind === 'conflict'
          ? iconButton({ text: '🤖', title: '請正在看的 Claude 解這些衝突', onClick: () => askAgentToResolve({ section, paths }), isDisabled: section.isBusy })
          : kind === 'staged'
            ? iconButton({ text: '−', title: '全部取消暫存', onClick: () => unstage({ section, paths }), isDisabled: section.isBusy })
            : iconButton({ text: '+', title: '全部暫存', onClick: () => stage({ section, paths }), isDisabled: section.isBusy }),
      );
      return [header, ...(isCollapsed ? [] : files.map((file) => changeRowOf({ section, kind, file, previous })))];
    });

  // Git Graph 的圖示：兩條分支線
  const graphIcon = () => {
    const svg = svgElement({ tag: 'svg', attributes: { width: 14, height: 14, viewBox: '0 0 16 16', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.4 } });
    svg.append(
      svgElement({ tag: 'path', attributes: { d: 'M4 5v6M4 8c5 0 8-1 8-3' } }),
      ...[[4, 3], [4, 13], [12, 3]].map(([cx, cy]) => svgElement({ tag: 'circle', attributes: { cx, cy, r: 1.8 } })),
    );
    return svg;
  };

  // 一個 repo 的節點：標題列（點一下展開／收起）、通知、提交框、變更清單。只建一次，之後都更新同一份
  const sectionElOf = (section) => {
    if (section.el) return section.el;
    const el = element({ tag: 'section', className: 'pa-git-section' });
    const head = element({ tag: 'div', className: 'pa-git-section-head', attributes: { role: 'button', tabindex: '0' } });
    const toggle = () => setSectionOpen({ section, isOpen: !section.isOpen });
    head.addEventListener('click', toggle);
    head.addEventListener('keydown', (event) => {
      if (event.target !== head || (event.key !== 'Enter' && event.key !== ' ')) return;
      consume(event);
      toggle();
    });
    const graph = iconButton({ text: '', title: '打開這個 repo 的 Git Graph', onClick: () => openEditorTab({ tab: makeTab({ kind: 'graph', repo: section.repo }) }) });
    graph.classList.add('pa-git-section-graph');
    graph.append(graphIcon());
    const pull = iconButton({ text: '↓', title: '', onClick: () => syncRemote({ section, kind: 'pull' }) });
    pull.classList.add('pa-git-section-pull');
    const push = iconButton({ text: '↑', title: '', onClick: () => syncRemote({ section, kind: 'push' }) });
    push.classList.add('pa-git-section-push');
    const actions = element({ tag: 'span', className: 'pa-git-section-actions' });
    actions.append(graph, pull, push);
    head.append(
      element({ tag: 'span', className: 'pa-git-chevron' }),
      element({ tag: 'span', className: 'pa-git-section-name' }),
      element({ tag: 'span', className: 'pa-git-section-branch' }),
      element({ tag: 'span', className: 'pa-git-section-badges' }),
      element({ tag: 'span', className: 'pa-git-spacer' }),
      actions,
    );

    const textarea = element({ tag: 'textarea', className: 'pa-git-message', attributes: { rows: '1', spellcheck: 'false' } });
    textarea.value = drafts.get(draftKeyOf(section)) ?? '';
    const commitButton = element({ tag: 'button', className: 'pa-git-commit', text: '✓ 提交', attributes: { type: 'button' } });
    commitButton.addEventListener('click', () => commit({ section, textarea }));
    const generateButton = element({ tag: 'button', className: 'pa-git-generate', text: '✨ 產生', attributes: { type: 'button', title: '請 Claude 根據已暫存的變更寫提交訊息（不會自動提交）' } });
    generateButton.addEventListener('click', () => generateMessage(section));
    const securityButton = element({ tag: 'button', className: 'pa-git-security', text: '🛡 資安檢查', attributes: { type: 'button', 'aria-haspopup': 'menu' } });
    securityButton.addEventListener('click', () => {
      const { left: x, bottom: y } = securityButton.getBoundingClientRect();
      window.__paSecurity.openMenu({ x, y, repo: { path: section.status?.root ?? dirOf(section), name: repoNameOf(section.repo) } });
    });
    textarea.addEventListener('input', () => {
      drafts.set(draftKeyOf(section), textarea.value);
      autosizeMessage(textarea);
      updateCommitBox(section);
    });
    // 輸入框裡的按鍵不要傳給底下的終端機或 app 的快捷鍵
    textarea.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !commitButton.disabled) commit({ section, textarea });
    });
    const abortButton = element({ tag: 'button', className: 'pa-git-abort', text: '中止', attributes: { type: 'button', hidden: '', title: '中止這次操作，回到開始之前的樣子' } });
    abortButton.addEventListener('click', () => abortOperation(section));
    const commitRow = element({ tag: 'div', className: 'pa-git-commitrow' });
    commitRow.append(securityButton, generateButton, abortButton, commitButton);
    const commitBox = element({ tag: 'div', className: 'pa-git-commitbox' });
    commitBox.append(element({ tag: 'div', className: 'pa-git-operation', attributes: { hidden: '' } }), textarea, commitRow);
    const list = element({ tag: 'div', className: 'pa-git-section-list', attributes: { tabindex: '0', role: 'listbox' } });
    list.addEventListener('keydown', (event) => onChangesKey({ event, section }));
    // 通知放在會收合的部分外面：收著時按 Pull 也看得到結果
    el.append(head, element({ tag: 'div', className: 'pa-git-notice', attributes: { hidden: '' } }), commitBox, list);
    section.el = el;
    return el;
  };

  const updateSectionHead = ({ section, entry, isOpen }) => {
    const find = (selector) => section.el.querySelector(selector);
    const { status } = section;
    const head = find('.pa-git-section-head');
    if (head.getAttribute('aria-expanded') !== String(isOpen)) head.setAttribute('aria-expanded', String(isOpen));
    setIfChanged({ el: head, name: 'title', value: `${status?.root ?? dirOf(section) ?? ''}\n${isOpen ? '點一下收起' : '點一下展開'}` });
    setIfChanged({ el: find('.pa-git-chevron'), name: 'textContent', value: isOpen ? '▾' : '▸' });
    setIfChanged({ el: find('.pa-git-section-name'), name: 'textContent', value: repoNameOf(section.repo) });
    const branch = status?.branch ?? entry.branch;
    setIfChanged({ el: find('.pa-git-section-branch'), name: 'textContent', value: branch ? `⎇ ${branch}` : '' });
    const changes = status?.changes.length ?? entry.changes ?? 0;
    const stashes = status?.stashes ?? entry.stashes ?? 0;
    const badges = find('.pa-git-section-badges');
    const badgeKey = `${changes}:${stashes}`;
    if (badges.dataset.key !== badgeKey) {
      badges.dataset.key = badgeKey;
      badges.replaceChildren(...(changes > 0 ? [countBadge(changes)] : []), ...(stashes > 0 ? [stashBadge(stashes)] : []));
    }
    // 還沒讀過狀態的（收著的段）用 git_repos 給的
    const ahead = (status ?? entry).ahead ?? 0;
    const behind = (status ?? entry).behind ?? 0;
    const remote = ({ selector, count, title }) => {
      const button = find(selector);
      button.disabled = section.isBusy;
      setIfChanged({ el: button, name: 'title', value: title });
      const text = `${selector.endsWith('pull') ? '↓' : '↑'}${count > 0 ? count : ''}`;
      if (button.textContent !== text) button.textContent = text;
    };
    remote({ selector: '.pa-git-section-pull', count: behind, title: `從遠端拉下更新（git pull）${behind > 0 ? `：遠端多 ${behind} 個 commit` : ''}` });
    remote({ selector: '.pa-git-section-push', count: ahead, title: `推上遠端（git push；還沒有遠端分支時會推到 origin 並設成上游）${ahead > 0 ? `：有 ${ahead} 個 commit 還沒推` : ''}` });
  };

  // 展開的那一段裡面依序要放的節點
  const sectionBody = ({ section, previous }) => {
    const groups = groupsOf(section);
    if (groups.length > 0) return renderChangeList({ section, groups, previous });
    if (section.status) return [element({ tag: 'div', className: 'pa-git-empty', text: '沒有未提交的變更' })];
    if (!section.error) return [loadingBlock('讀取中…')];
    const onRetry = () => {
      Object.assign(section, { error: null, lastFetch: 0 });
      touch();
      render();
    };
    return [errorBlock({ text: section.error, onRetry })];
  };

  const renderChangesSidebar = (panel) => {
    const list = panel.querySelector('.pa-git-list');
    const entries = sectionEntries();
    const els = entries.map(({ section }) => sectionElOf(section));
    // 段落沒增減就不動節點：搬動會讓正在打字的提交框失去游標
    if (els.length !== list.children.length || els.some((el, index) => list.children[index] !== el)) {
      list.replaceChildren(...els);
      entries.forEach(({ section }) => autosizeMessage(section.el.querySelector('.pa-git-message')));
    }
    entries.forEach(({ section, entry }) => {
      const isOpen = isSectionOpen({ section, entry });
      updateSectionHead({ section, entry, isOpen });
      updateCommitBox(section);
      section.el.dataset.open = String(isOpen);
      // 這一段的內容沒變就不重建：別的 repo 有動靜時，不用每一段都重畫
      const key = JSON.stringify([
        isOpen,
        section.statusSignature,
        section.error,
        section.confirming,
        section.isBusy,
        ['conflict', 'staged', 'unstaged', 'untracked'].filter((kind) => collapsedGroups.has(groupKeyOf({ section, kind }))),
      ]);
      if (section.listKey !== key) {
        section.listKey = key;
        const previous = section.rowEls;
        section.rowEls = new Map();
        syncChildren({ parent: section.el.querySelector('.pa-git-section-list'), wanted: isOpen ? sectionBody({ section, previous }) : [] });
      }
      showSelection(section);
    });
  };

  // 把檢視區正在看的那個檔案在清單上反白。清單可能有上千列，換選取（鍵盤上下移動時每按一下一次）只改前後兩列
  const showSelection = (section) => {
    const wanted = section.repo === view.repo ? selectionKey(view.selected) : null;
    const mark = ({ id, isSelected }) => {
      const el = section.rowEls.get(id)?.el;
      if (el && el.getAttribute('aria-selected') !== String(isSelected)) el.setAttribute('aria-selected', String(isSelected));
    };
    if (section.shownSelection !== wanted) mark({ id: section.shownSelection, isSelected: false });
    mark({ id: wanted, isSelected: true });
    section.shownSelection = wanted;
  };

  // 檢視區的兩個 diff 上次是照什麼畫的。畫它用到的東西都沒換（同一個物件或同樣的值）就不重畫：
  // 一份 diff 可能有幾萬個節點，而側欄的通知、別的檔案的狀態更新都會觸發重畫；不重畫也才不會打斷使用者在 diff 裡選取的文字
  const shownDiffs = { change: null, commit: null };
  const isSameInputs = ({ shown, inputs }) => shown != null && shown.length === inputs.length && shown.every((value, index) => value === inputs[index]);
  // 每個 diff 都會用到的：哪個 agent 的哪個 repo、展開了哪些隱藏行、留言與草稿
  const diffInputs = (specific) => [view.agentId, gitDir(), [...view.expanded.keys()].join('\n'), comments.snapshotOf(view.agentId), ...specific];

  // 變更分頁的 diff：分頁對到的檔案已經沒有變更（提交或還原了）時 selected 是 null
  const renderChangeDiff = (panel) => {
    const diffEl = panel.querySelector('.pa-git-changes-diff');
    const headEl = panel.querySelector('.pa-git-changes-head');
    const shownFile = view.selected && view.status?.changes.find((candidate) => candidate.path === view.selected.path);
    const isMissing = shownFile != null && letterOf({ kind: view.selected.kind, file: shownFile }) === 'D';
    const inputs = () => diffInputs([view.error, view.selected?.kind, view.selected?.path, view.diffView, view.diffSignature, isMissing]);
    if (isSameInputs({ shown: shownDiffs.change, inputs: inputs() })) return;
    shownDiffs.change = null;
    if (view.error) {
      const retry = () => {
        view.error = null;
        view.lastFetch = 0;
        touch();
        render();
      };
      diffEl.replaceChildren(errorBlock({ text: view.error, onRetry: retry }));
      shownDiffs.change = inputs();
      return renderDiffHead({ headEl, path: null, stats: null, scroller: diffEl });
    }
    if (!view.selected) {
      diffEl.replaceChildren(element({ tag: 'div', className: 'pa-git-empty', text: '這個檔案已經沒有未提交的變更' }));
      shownDiffs.change = inputs();
      return renderDiffHead({ headEl, path: null, stats: null, scroller: diffEl });
    }
    const { kind, path } = view.selected;
    // 衝突中的檔案不是 diff：畫成一段一段、每個衝突區塊可以選邊
    if (view.diffView?.kind === 'conflict') {
      diffEl.replaceChildren(renderConflictView({ path, conflictView: view.diffView }));
      renderDiffHead({ headEl, path, stats: null, scroller: diffEl, isMissing: view.diffView.isMissing, hasJumps: view.diffView.segments.some((segment) => segment.text == null) });
      shownDiffs.change = inputs();
      return;
    }
    const scope = `${kind}:${path}`;
    const context = reviewContext({ scope, path, version: CHANGE_VERSIONS[kind] ?? '未提交的變更', isWorktree: kind !== 'staged' });
    if (comments.holdsRender({ diffEl, ...context })) return;
    const { fragment, stats } = renderDiffView({
      diffView: view.diffView,
      scope,
      context,
      fetchFold: ({ id }) => invoke('git_diff_fold', { dir: gitDir(), path, kind, palette: codePalette(), id }),
      blame: { path, signature: view.diffSignature, revs: CHANGE_BLAME_REVS[kind] ?? { left: null, right: null } },
    });
    diffEl.replaceChildren(fragment);
    renderDiffHead({ headEl, path, stats, scroller: diffEl, isMissing });
    // 畫的過程會動到留言的草稿（把游標給輸入框之後就不再要），所以畫完才記
    shownDiffs.change = inputs();
  };

  // ---- 畫面：圖譜分頁 ----

  const laneColor = (lane) => (document.documentElement.dataset.paLight === 'true' ? LANE_COLORS_LIGHT : LANE_COLORS)[lane % LANE_COLORS.length];
  const laneX = (lane) => lane * LANE_WIDTH + LANE_WIDTH / 2 + 4;

  // 圖譜線全部畫出來的寬度（線越多越寬）
  const graphNaturalWidth = () => view.graph.width * LANE_WIDTH + 8;
  // 圖譜欄實際顯示的寬度：使用者拖過就用他的，否則取自然寬度但不超過預設上限
  const graphColumnWidth = () =>
    clamp({ value: sizes.graphWidth ?? Math.min(graphNaturalWidth(), GRAPH_DEFAULT_MAX_WIDTH), min: MIN_GRAPH_WIDTH, max: Math.max(MIN_GRAPH_WIDTH, graphNaturalWidth()) });

  const renderGraphCell = ({ row, width, isHead }) => {
    const mid = ROW_HEIGHT / 2;
    const svg = svgElement({ tag: 'svg', attributes: { width: width * LANE_WIDTH + 8, height: ROW_HEIGHT, class: 'pa-git-graphcell' } });
    const line = ({ d, lane }) => svg.append(svgElement({ tag: 'path', attributes: { d, stroke: laneColor(lane), fill: 'none', 'stroke-width': 2 } }));
    const x = laneX(row.index);
    row.passing.forEach((lane) => line({ d: `M ${laneX(lane)} 0 V ${ROW_HEIGHT}`, lane }));
    if (row.hasAbove) line({ d: `M ${x} 0 V ${mid}`, lane: row.index });
    row.merges.forEach((lane) => line({ d: `M ${laneX(lane)} 0 Q ${laneX(lane)} ${mid} ${x} ${mid}`, lane }));
    row.links.forEach((lane) =>
      line({
        d: lane === row.index ? `M ${x} ${mid} V ${ROW_HEIGHT}` : `M ${x} ${mid} C ${x} ${ROW_HEIGHT} ${laneX(lane)} ${mid} ${laneX(lane)} ${ROW_HEIGHT}`,
        lane,
      }),
    );
    svg.append(
      svgElement({
        tag: 'circle',
        attributes: { cx: x, cy: mid, r: NODE_RADIUS, fill: laneColor(row.index), stroke: isHead ? 'var(--color-text, #fff)' : 'var(--color-bg, #1e1e2e)', 'stroke-width': isHead ? 2 : 1.5 },
      }),
    );
    return svg;
  };

  // 分支／標籤：前面一格跟線條同色、放種類圖示，後面是名稱（照 VS Code Git Graph）
  const BADGE_ICONS = { head: '⎇', branch: '⎇', remote: '☁', tag: '🏷', other: '◆' };
  const renderBadge = ({ name, kind, lane }) => {
    const badge = element({ tag: 'span', className: 'pa-git-badge', attributes: { 'data-kind': kind, title: name } });
    badge.style.setProperty('--pa-lane', laneColor(lane));
    badge.append(element({ tag: 'span', className: 'pa-git-badge-icon', text: BADGE_ICONS[kind] ?? BADGE_ICONS.other }), element({ tag: 'span', className: 'pa-git-badge-name', text: name }));
    badge.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      // 不要再觸發整列的 commit 選單
      event.stopPropagation();
      openBadgeMenu({ event, name, kind });
    });
    return badge;
  };

  // 分支／標籤色塊的右鍵選單：checkout 它、複製名稱。HEAD 指著的分支已經在上面了，不能再切
  const BADGE_CHECKOUT = {
    branch: (name) => ({ label: `Checkout 分支 ${name}`, description: `分支「${name}」` }),
    remote: (name) => ({ label: `Checkout 遠端分支 ${name}`, description: `遠端分支「${name}」` }),
    tag: (name) => ({ label: `Checkout 標籤 ${name}（detached）`, description: `標籤「${name}」（不在任何分支上，detached HEAD）` }),
  };
  // 確認視窗開著時可能換到別的 agent：先記下是哪個 repo
  const repoLine = () => (hasManyRepos() ? [`Repo：${repoNameOf(view.repo)}`] : []);
  const renameBranch = async (from) => {
    const dir = gitDir();
    const to = await window.__paUi.ask({
      title: `重新命名分支「${from}」`,
      lines: [...repoLine(), '只改本機分支；遠端上的分支名稱不會跟著改。'],
      value: from,
      okText: '改名',
    });
    if (!to || to === from) return;
    try {
      await invoke('git_rename_branch', { dir, from, to });
      showToast(`已把 ${from} 改名成 ${to}`);
      reloadAll();
    } catch (error) {
      showToast(`改名失敗：${window.__paUi.friendlyError(error)}`);
    }
  };
  const openBadgeMenu = ({ event, name, kind }) => {
    const action = name.endsWith('/HEAD') ? null : BADGE_CHECKOUT[kind]?.(name);
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        ...(kind === 'head' ? [{ label: `目前就在 ${name} 上`, isDisabled: true }] : []),
        ...(action ? [{ label: action.label, onClick: () => checkout({ target: name, description: action.description }) }] : []),
        ...(kind === 'head' || action ? ['separator'] : []),
        // 只有本機分支能改名（遠端分支要 push 才改得到，風險大，不在這裡做）
        ...(kind === 'head' || kind === 'branch' ? [{ label: '重新命名分支…', onClick: () => renameBranch(name) }] : []),
        { label: `複製${kind === 'tag' ? '標籤' : '分支'}名稱（${name}）`, onClick: () => copyToClipboard({ text: name, label: kind === 'tag' ? '標籤名稱' : '分支名稱' }) },
      ],
    });
  };

  const renderCommitRow = ({ commit, row }) => {
    const badges = parseRefs(commit.refs);
    const isSelected = view.graph.selectedHash === commit.hash;
    const rowEl = element({
      tag: 'div',
      className: 'pa-git-commit-row',
      attributes: { role: 'option', 'aria-selected': String(isSelected), 'aria-expanded': String(isSelected), title: `${commit.subject}\n${commit.author}` },
    });
    // 再點一次同一個 commit：收起詳情
    rowEl.addEventListener('click', () => selectCommit(isSelected ? null : commit.hash));
    rowEl.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      openCommitMenu({ event, commit });
    });
    const subject = element({ tag: 'span', className: 'pa-git-subject' });
    subject.append(
      ...badges.map(({ name, kind }) => renderBadge({ name, kind, lane: row.index })),
      element({ tag: 'span', className: 'pa-git-subject-text', text: commit.subject }),
    );
    const time = element({ tag: 'span', className: 'pa-git-meta pa-git-time', text: formatDateTime(commit.time) });
    // 「多久以前」等滑鼠移上去才算：列畫好之後會一直重用，畫的時候算的過一陣子就不準了
    time.addEventListener('mouseenter', () => {
      time.title = relativeTime({ time: commit.time, now: Math.floor(Date.now() / 1000) });
    });
    rowEl.append(
      renderGraphCell({ row, width: view.graph.width, isHead: badges.some(({ kind }) => kind === 'head') }),
      subject,
      time,
      element({ tag: 'span', className: 'pa-git-meta pa-git-author', text: commit.author }),
      element({ tag: 'span', className: 'pa-git-meta pa-git-hash pa-git-hashcol', text: commit.hash.slice(0, 8) }),
    );
    return rowEl;
  };

  // ---- 點開的 commit：在那一列下面展開詳情（左邊資訊、右邊檔案樹），照 VS Code Git Graph ----

  const person = ({ name, email }) => {
    const span = element({ tag: 'span' });
    span.append(document.createTextNode(`${name} `), element({ tag: 'span', className: 'pa-git-cdetail-email', text: `<${email}>` }));
    return span;
  };

  const renderCommitInfo = (commit) => {
    const { info } = view.graph;
    const line = ({ label, value }) => {
      const row = element({ tag: 'div', className: 'pa-git-cdetail-line' });
      row.append(element({ tag: 'b', text: `${label}: ` }), value);
      return row;
    };
    const hash = element({ tag: 'span' });
    hash.append(document.createTextNode(commit.hash), iconButton({ text: '⧉', title: '複製完整 hash', onClick: () => copyToClipboard({ text: commit.hash, label: 'hash' }) }));
    const parents = element({ tag: 'span' });
    commit.parents.forEach((parent, index) => {
      const link = element({ tag: 'button', className: 'pa-git-cdetail-link', text: parent, attributes: { type: 'button', title: '跳到這個 commit' } });
      link.addEventListener('click', (event) => {
        event.stopPropagation();
        view.reveal = '.pa-git-commits';
        selectCommit(parent);
      });
      parents.append(...(index > 0 ? [document.createTextNode(', ')] : []), link);
    });
    const time = info?.time ?? commit.time;
    const date = new Date(time * 1000).toLocaleString('zh-TW', { dateStyle: 'full', timeStyle: 'medium' });
    const box = element({ tag: 'div', className: 'pa-git-cdetail-info' });
    box.append(
      line({ label: 'Commit', value: hash }),
      ...(commit.parents.length ? [line({ label: 'Parents', value: parents })] : []),
      line({ label: 'Author', value: info ? person({ name: info.authorName, email: info.authorEmail }) : document.createTextNode(commit.author) }),
      ...(info ? [line({ label: 'Committer', value: person({ name: info.committerName, email: info.committerEmail }) })] : []),
      line({ label: 'Date', value: document.createTextNode(date) }),
      element({ tag: 'pre', className: 'pa-git-cdetail-message', text: info?.message ?? commit.subject }),
    );
    return box;
  };

  const renderCommitFiles = () => {
    const { graph } = view;
    const box = element({ tag: 'div', className: 'pa-git-detail-files pa-git-cdetail-files', attributes: { tabindex: '0', role: 'listbox' } });
    box.addEventListener('keydown', onCommitFilesKey);
    if (graph.files == null) return box.replaceChildren(loadingBlock('讀取中…')) ?? box;
    if (graph.files.length === 0) return box.replaceChildren(element({ tag: 'div', className: 'pa-git-empty', text: '這個 commit 沒有檔案變更' })) ?? box;
    const rows = fileTree({ files: graph.files, collapsed: graph.collapsedDirs }).map((item) => {
      const indent = `${8 + item.depth * 16}px`;
      if (item.kind === 'dir') {
        const dirRow = element({ tag: 'div', className: 'pa-git-tree-dir', attributes: { title: item.key } });
        dirRow.style.paddingLeft = indent;
        dirRow.append(element({ tag: 'span', className: 'pa-git-tree-chevron', text: item.isCollapsed ? '▸' : '▾' }), element({ tag: 'span', className: 'pa-git-tree-name', text: item.name }));
        dirRow.addEventListener('click', (event) => {
          event.stopPropagation();
          if (graph.collapsedDirs.has(item.key)) graph.collapsedDirs.delete(item.key);
          else graph.collapsedDirs.add(item.key);
          touch();
          render();
        });
        return dirRow;
      }
      const { file } = item;
      const letter = file.status.slice(0, 1);
      const fileRow = element({
        tag: 'div',
        className: 'pa-git-file pa-git-tree-file',
        attributes: { role: 'option', title: file.path, 'aria-selected': String(graph.focusedFile === file.path || isShownCommitFile({ hash: graph.selectedHash, path: file.path })), 'data-letter': letter },
      });
      fileRow.style.paddingLeft = indent;
      fileRow.addEventListener('click', (event) => {
        event.stopPropagation();
        selectCommitFile({ path: file.path });
      });
      fileRow.addEventListener('dblclick', (event) => {
        event.stopPropagation();
        selectCommitFile({ path: file.path, isPinned: true });
      });
      drag.attach(fileRow, () => dragEntryOf({ path: file.path }));
      fileRow.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        event.stopPropagation();
        openFileMenu({ event, path: file.path, isMissing: letter === 'D', leading: [openInFilesItem({ path: file.path, isMissing: letter === 'D' }), revealInFilesItem({ path: file.path, isMissing: letter === 'D' })] });
      });
      const counts = element({ tag: 'span', className: 'pa-git-tree-counts' });
      if (file.added != null) {
        counts.append(
          document.createTextNode('('),
          element({ tag: 'span', className: 'pa-git-stat-add', text: `+${file.added}` }),
          document.createTextNode(' | '),
          element({ tag: 'span', className: 'pa-git-stat-del', text: `-${file.removed}` }),
          document.createTextNode(')'),
        );
      }
      fileRow.append(
        element({ tag: 'span', className: 'pa-git-tree-name', text: item.name }),
        counts,
        element({ tag: 'span', className: 'pa-git-letter', text: letter, attributes: { 'data-letter': letter } }),
      );
      return fileRow;
    });
    box.replaceChildren(...rows);
    return box;
  };

  const renderCommitDetail = (commit) => {
    const detail = element({ tag: 'div', className: 'pa-git-cdetail' });
    // 點詳情裡面不要觸發列的點擊（收起）
    detail.addEventListener('click', (event) => event.stopPropagation());
    const close = iconButton({ text: '✕', title: '收起詳情', onClick: () => selectCommit(null) });
    close.classList.add('pa-git-cdetail-close');
    // 下緣那條線上下拖曳調整詳情高度（雙擊還原），高度記在 sizes 裡，下次展開別的 commit 也一樣高
    const applyHeight = () => {
      detail.style.height = sizes.detailHeight == null ? '' : `${sizes.detailHeight}px`;
    };
    applyHeight();
    const resize = createSplitter({
      axis: 'y',
      onMove: (event) => {
        const commits = detail.closest('.pa-git-commits');
        const maxHeight = Math.max(MIN_DETAIL_HEIGHT, (commits?.clientHeight ?? 0) - ROW_HEIGHT);
        sizes.detailHeight = clamp({ value: event.clientY - detail.getBoundingClientRect().top, min: MIN_DETAIL_HEIGHT, max: maxHeight });
        applyHeight();
      },
      onReset: () => {
        sizes.detailHeight = null;
        applyHeight();
      },
    });
    resize.classList.add('pa-git-cdetail-resize');
    detail.append(renderCommitInfo(commit), renderCommitFiles(), close, resize);
    return detail;
  };

  const renderGraph = (panel) => {
    const { graph } = view;
    updateGraphBar(panel);
    panel.querySelector('.pa-git-commits-pane').style.setProperty(GRAPH_WIDTH_VAR, `${graphColumnWidth()}px`);
    const commits = panel.querySelector('.pa-git-commits');
    const selected = graph.commits.find((commit) => commit.hash === graph.selectedHash);
    if (graph.error) {
      commits.replaceChildren(
        errorBlock({
          text: graph.error,
          onRetry: () => {
            graph.error = null;
            graph.lastFetch = 0;
            touch();
            render();
          },
        }),
      );
    } else if (graph.commits.length === 0) {
      commits.replaceChildren(graph.isLoading || graph.lastFetch === 0 ? loadingBlock('讀取中…') : element({ tag: 'div', className: 'pa-git-empty', text: '還沒有任何 commit' }));
    } else {
      const rows = graph.commits.flatMap((commit, index) => {
        const rowEl = commitRowOf({ graph, commit, row: graph.rows[index], isSelected: commit === selected });
        return commit === selected ? [rowEl, commitDetailOf({ graph, commit })] : [rowEl];
      });
      if (graph.rowEls.size > graph.commits.length) forgetStaleRows(graph);
      syncChildren({ parent: commits, wanted: [...rows, ...(graph.hasMore ? [moreButtonOf(graph)] : [])] });
      markMatches(graph);
    }
  };

  // 清單最下面的「載入更多」；載入中與否沒變就用同一顆
  const moreButtonOf = (graph) => {
    if (graph.more?.isLoading === graph.isLoadingMore) return graph.more.el;
    const el = element({ tag: 'button', className: 'pa-git-more', attributes: { type: 'button' } });
    el.append(...(graph.isLoadingMore ? [element({ tag: 'span', className: 'pa-git-spinner' }), document.createTextNode('載入中…')] : [document.createTextNode('載入更多')]));
    el.addEventListener('click', () => loadGraph({ mode: 'more' }));
    graph.more = { isLoading: graph.isLoadingMore, el };
    return el;
  };

  // 讓 parent 的子節點變成 wanted：已經在對的位置的不動，只拿掉多的、插入缺的
  const syncChildren = ({ parent, wanted }) => {
    const kept = new Set(wanted);
    [...parent.children].filter((child) => !kept.has(child)).forEach((child) => child.remove());
    // 沿著現有的子節點往下走：對得上就前進，對不上就把要的那個插（或搬）到這個位置
    wanted.reduce((cursor, el) => {
      if (cursor === el) return cursor.nextElementSibling;
      parent.insertBefore(el, cursor);
      return cursor;
    }, parent.firstElementChild);
  };

  // 圖譜的一列：內容（commit、線的排版、寬度、有沒有選、深淺色）沒變就用上次畫好的。
  // 載入幾千個 commit 之後，點一個 commit、狀態更新都會重畫，每次重建全部的列要好幾萬個節點
  const commitRowOf = ({ graph, commit, row, isSelected }) => {
    const key = JSON.stringify([commit, row, graph.width, isSelected, view.lightMark]);
    const cached = graph.rowEls.get(commit.hash);
    if (cached?.key === key) return cached.el;
    const el = renderCommitRow({ commit, row });
    graph.rowEls.set(commit.hash, { key, el });
    return el;
  };
  const forgetStaleRows = (graph) => {
    const hashes = new Set(graph.commits.map((commit) => commit.hash));
    [...graph.rowEls.keys()].filter((hash) => !hashes.has(hash)).forEach((hash) => graph.rowEls.delete(hash));
  };

  // 展開的詳情：畫它用到的東西都沒換（同一個物件或同樣的值）就留著，鍵盤焦點、捲動位置、選取的文字都不會被無關的重畫打斷
  const commitDetailOf = ({ graph, commit }) => {
    const shown = activeTab();
    const inputs = [
      commit.hash,
      graph.info,
      graph.files,
      graph.focusedFile,
      [...graph.collapsedDirs].join('\n'),
      shown?.kind === 'commit' && shown.hash === commit.hash ? shown.path : null,
    ];
    if (graph.detail?.inputs.every((value, index) => value === inputs[index])) return graph.detail.el;
    graph.detail = { inputs, el: renderCommitDetail(commit) };
    return graph.detail.el;
  };

  // 目前的分頁是這個 commit 的這個檔案的 diff（展開詳情的檔案樹反白用）
  const isShownCommitFile = ({ hash, path }) => {
    const tab = activeTab();
    return tab?.kind === 'commit' && tab.hash === hash && tab.path === path;
  };

  // commit 裡某個檔案的 diff 分頁
  const renderCommitDiff = (panel) => {
    const diffEl = panel.querySelector('.pa-git-detail-diff');
    const diffHead = panel.querySelector('.pa-git-detail-diffhead');
    const { hash, path, diffView } = view.commitDiff;
    const scope = `${hash}:${path}`;
    // 只有詳情正展開這個 commit 時才知道檔案狀態；其他情況照樣給按鈕，檔案不在時由檔案面板顯示原因
    const file = view.graph.selectedHash === hash ? view.graph.files?.find((candidate) => candidate.path === path) : null;
    const isMissing = file?.status.startsWith('D') ?? false;
    const inputs = () => diffInputs([hash, path, diffView, isMissing]);
    if (isSameInputs({ shown: shownDiffs.commit, inputs: inputs() })) return;
    shownDiffs.commit = null;
    const context = reviewContext({ scope, path, version: `commit ${hash.slice(0, 8)}`, isWorktree: false });
    if (comments.holdsRender({ diffEl, ...context })) return;
    const { fragment, stats } = renderDiffView({
      diffView,
      scope,
      context,
      fetchFold: ({ id }) => invoke('git_commit_diff_fold', { dir: gitDir(), hash, path, palette: codePalette(), id }),
      // commit 內容不會變，不需要簽章
      blame: { path, signature: null, revs: { left: `${hash}^`, right: hash } },
    });
    diffEl.replaceChildren(fragment);
    renderDiffHead({ headEl: diffHead, path, stats, scroller: diffEl, isMissing });
    shownDiffs.commit = inputs();
  };

  // ---- 面板骨架與重畫 ----

  // 可拖曳的分隔線：axis 'x' 是直線（左右調寬度）、'y' 是橫線（上下調高度）；雙擊還原預設。
  // 用 pointer capture，滑鼠拖到分隔線外面也還抓得住
  const createSplitter = ({ axis, onMove, onReset }) => {
    const splitter = element({
      tag: 'div',
      className: 'pa-git-splitter',
      attributes: { role: 'separator', 'data-axis': axis, title: '拖曳調整大小（雙擊還原）' },
    });
    splitter.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      splitter.setPointerCapture(event.pointerId);
      splitter.dataset.dragging = 'true';
      document.body.style.userSelect = 'none';
    });
    splitter.addEventListener('pointermove', (event) => {
      if (splitter.dataset.dragging !== 'true') return;
      onMove(event);
      sync();
    });
    const stop = () => {
      if (splitter.dataset.dragging !== 'true') return;
      delete splitter.dataset.dragging;
      document.body.style.userSelect = '';
      saveSizes();
    };
    splitter.addEventListener('pointerup', stop);
    splitter.addEventListener('pointercancel', stop);
    splitter.addEventListener('dblclick', () => {
      onReset();
      saveSizes();
    });
    return splitter;
  };

  // Graph 上方的工具列：節點只建一次（搜尋框打字到一半不能被重畫換掉），內容由 updateGraphBar 跟著狀態改
  const graphBarOf = () => {
    const bar = element({ tag: 'div', className: 'pa-git-graphbar' });
    const field = ({ className, text, control }) => {
      const label = element({ tag: 'label', className: `pa-git-graphbar-field ${className}` });
      label.append(element({ tag: 'span', text }), control);
      return label;
    };
    const repoSelect = element({ tag: 'select', className: 'pa-git-repo-select', attributes: { title: '換看另一個 repo 的 Graph' } });
    repoSelect.addEventListener('change', () => switchGraphRepo(repoSelect.value || null));
    const branchButton = element({ tag: 'button', className: 'pa-git-btn pa-git-branch-button', attributes: { type: 'button', title: '只看哪些分支（可以勾好幾個）' } });
    branchButton.addEventListener('click', () => openBranchMenu(branchButton));
    const remoteCheck = element({ tag: 'input', className: 'pa-git-remote-check', attributes: { type: 'checkbox' } });
    remoteCheck.addEventListener('change', () => setRemoteShown(remoteCheck.checked));
    const remoteField = element({ tag: 'label', className: 'pa-git-graphbar-field pa-git-graphbar-check', attributes: { title: '要不要畫出遠端分支（origin/…）' } });
    remoteField.append(remoteCheck, element({ tag: 'span', text: '顯示遠端分支' }));
    const search = element({
      tag: 'input',
      className: 'pa-git-search',
      attributes: { type: 'search', placeholder: '搜尋 commit…', title: '找訊息、作者、分支／標籤或 hash 開頭；只找已經載入的 commit。Enter 下一筆、Shift+Enter 上一筆', spellcheck: 'false' },
    });
    search.addEventListener('input', () => setSearchQuery(search.value));
    search.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' && !event.isComposing) {
        event.preventDefault();
        stepSearch(event.shiftKey ? -1 : 1);
      }
      if (event.key === 'Escape' && search.value !== '') {
        event.stopPropagation();
        search.value = '';
        setSearchQuery('');
      }
    });
    const stepButton = ({ text, title, step }) => {
      const button = element({ tag: 'button', className: 'pa-git-btn pa-git-search-step', text, attributes: { type: 'button', title } });
      button.addEventListener('click', () => stepSearch(step));
      return button;
    };
    const fetchButton = element({ tag: 'button', className: 'pa-git-btn pa-git-fetch', attributes: { type: 'button', title: '從遠端抓新的 commit 與分支（git fetch --all --prune），不動你的檔案' } });
    fetchButton.addEventListener('click', fetchRemote);
    const refreshButton = element({ tag: 'button', className: 'pa-git-btn', text: '⟳', attributes: { type: 'button', title: '重新讀取這個 Graph 與分支清單' } });
    refreshButton.addEventListener('click', refreshGraph);
    bar.append(
      field({ className: 'pa-git-graphbar-repo', text: 'Repo', control: repoSelect }),
      field({ className: 'pa-git-graphbar-branches', text: '分支', control: branchButton }),
      remoteField,
      element({ tag: 'span', className: 'pa-git-graphbar-space' }),
      search,
      element({ tag: 'span', className: 'pa-git-search-count' }),
      stepButton({ text: '↑', title: '上一筆（Shift+Enter）', step: -1 }),
      stepButton({ text: '↓', title: '下一筆（Enter）', step: 1 }),
      fetchButton,
      refreshButton,
    );
    return bar;
  };

  // 工具列跟著目前這個 repo 的狀態走；值沒變的不寫
  const updateGraphBar = (panel) => {
    const section = activeSection();
    const { graph } = section;
    const find = (selector) => panel.querySelector(`.pa-git-graphbar ${selector}`);
    // Repo 選單：只有一個 repo 時不顯示
    const repoField = find('.pa-git-graphbar-repo');
    const entries = hasManyRepos() ? repoEntries() : [];
    if (repoField.hidden !== (entries.length === 0)) repoField.hidden = entries.length === 0;
    const repoSelect = find('.pa-git-repo-select');
    const options = entries.map((entry) => ({ value: entry.isRoot ? '' : entry.path, text: repoNameOf(entry.isRoot ? null : entry.path) }));
    const optionsKey = JSON.stringify(options);
    if (repoSelect.dataset.key !== optionsKey) {
      repoSelect.dataset.key = optionsKey;
      repoSelect.replaceChildren(...options.map(({ value, text }) => element({ tag: 'option', text, attributes: { value } })));
    }
    setIfChanged({ el: repoSelect, name: 'value', value: view.repo ?? '' });
    setIfChanged({ el: find('.pa-git-branch-button'), name: 'textContent', value: `${calc.branchSummary(graph.filter.branches)} ▾` });
    setIfChanged({ el: find('.pa-git-remote-check'), name: 'checked', value: graph.filter.isRemoteShown });
    // 換到別的 repo：搜尋框換成那個 repo 打過的字
    setIfChanged({ el: find('.pa-git-search'), name: 'value', value: graph.search.query });
    const { hashes, current } = searchOf(graph);
    const isSearching = graph.search.query.trim() !== '';
    const countText = !isSearching ? '' : hashes.length === 0 ? '找不到' : `${hashes.indexOf(current) + 1}／${hashes.length}`;
    setIfChanged({ el: find('.pa-git-search-count'), name: 'textContent', value: countText });
    panel.querySelectorAll('.pa-git-graphbar .pa-git-search-step').forEach((button) => setIfChanged({ el: button, name: 'disabled', value: hashes.length === 0 }));
    const fetchButton = find('.pa-git-fetch');
    setIfChanged({ el: fetchButton, name: 'disabled', value: section.isFetching });
    if (fetchButton.dataset.fetching !== String(section.isFetching)) {
      fetchButton.dataset.fetching = String(section.isFetching);
      fetchButton.replaceChildren(...(section.isFetching ? [element({ tag: 'span', className: 'pa-git-spinner' }), document.createTextNode('Fetch 中…')] : [document.createTextNode('☁ Fetch')]));
    }
  };

  const panelOf = () =>
    document.getElementById(PANEL_ID) ??
    (() => {
      const panel = element({ tag: 'div', attributes: { id: PANEL_ID } });
      // 標題列的頁籤，切換左邊側欄。Git Graph 從「變更」裡各個 repo 的標題列打開
      const tab = ({ id, text }) => {
        const button = element({ tag: 'button', className: 'pa-git-tab', attributes: { type: 'button', 'data-tab': id, title: '再點一次可以收起／展開左邊的側欄' } });
        button.append(element({ tag: 'span', className: 'pa-git-tab-text', text }), element({ tag: 'span', className: 'pa-git-tab-badge' }));
        button.addEventListener('click', () => selectMode(id));
        return button;
      };
      const terminalButton = element({ tag: 'button', className: 'pa-git-btn', text: '⌨ 終端機', attributes: { type: 'button', title: '顯示／隱藏終端機（Ctrl+`）' } });
      terminalButton.addEventListener('click', toggleTerminal);
      const viewButton = element({ tag: 'button', className: 'pa-git-btn pa-git-viewtoggle', text: '▭ 檢視', attributes: { type: 'button', title: '收合／展開檢視（檔案內容、diff），收起來終端機會往上拉滿' } });
      viewButton.addEventListener('click', toggleView);
      const refresh = element({ tag: 'button', className: 'pa-git-btn', text: '⟳', attributes: { type: 'button', title: '重新整理' } });
      refresh.addEventListener('click', () => {
        [...view.sections.values()].forEach((section) => {
          section.lastFetch = 0;
          section.graph.lastFetch = 0;
        });
        // 順便看有沒有新的 repo
        if (Date.now() - view.reposAt >= REPOS_STALE_MS) loadRepos();
        if (view.dock === 'files') filesRef.tab.refresh();
      });
      const headButton = element({ tag: 'button', className: 'pa-git-btn pa-git-head-button', text: '⌖ HEAD', attributes: { type: 'button', title: '跳到目前所在的 commit', hidden: '' } });
      headButton.addEventListener('click', jumpToHead);
      const header = element({ tag: 'div', className: 'pa-git-header' });
      // 瀏覽模式（不開 agent）才顯示的兩顆
      const launchButton = element({ tag: 'button', className: 'pa-git-btn pa-git-browse-only pa-git-browse-launch', text: '＋ 在這裡開 agent', attributes: { type: 'button', title: '開一個 Claude，目前開著的檔案會跟過去' } });
      launchButton.addEventListener('click', launchFromBrowse);
      const closeButton = element({ tag: 'button', className: 'pa-git-btn pa-git-browse-only', text: '✕ 關閉', attributes: { type: 'button', title: '結束瀏覽（Esc）' } });
      closeButton.addEventListener('click', () => endBrowse());
      header.append(
        tab({ id: 'files', text: '📁 檔案' }),
        tab({ id: 'pages', text: '📄 頁面' }),
        tab({ id: 'skills', text: '🧩 技能' }),
        tab({ id: 'changes', text: '⎇ 變更' }),
        element({ tag: 'span', className: 'pa-git-root' }),
        headButton,
        viewButton,
        terminalButton,
        refresh,
        launchButton,
        closeButton,
      );
      panel.append(header);

      const left = element({ tag: 'div', className: 'pa-git-left' });
      left.append(element({ tag: 'div', className: 'pa-git-list' }));

      // ---- 檢視區：上面一排分頁，下面依目前分頁的種類顯示其中一個（data-holder） ----
      const commitsPane = element({ tag: 'div', className: 'pa-git-commits-pane' });
      const commits = element({ tag: 'div', className: 'pa-git-commits', attributes: { tabindex: '0', role: 'listbox' } });
      commits.addEventListener('keydown', onGraphKey);
      const head = element({ tag: 'div', className: 'pa-git-commit-head' });
      const headGraph = element({ tag: 'div', className: 'pa-git-head-graph' });
      const applyGraphWidth = () => commitsPane.style.setProperty(GRAPH_WIDTH_VAR, `${graphColumnWidth()}px`);
      const applyAuthorWidth = () => commitsPane.style.setProperty(AUTHOR_WIDTH_VAR, `${sizes.authorWidth ?? AUTHOR_DEFAULT_WIDTH}px`);
      const headAuthor = element({ tag: 'span', className: 'pa-git-meta pa-git-author', text: '作者' });
      const headTime = element({ tag: 'span', className: 'pa-git-meta pa-git-time pa-git-head-author', text: '日期' });
      // 線在訊息欄右邊（日期欄左邊）：日期欄固定寬，往左拖＝作者欄變寬、訊息欄變窄
      const authorHandle = createSplitter({
        axis: 'x',
        onMove: (event) => {
          const dateWidth = headTime.getBoundingClientRect().width + META_GAP;
          sizes.authorWidth = clamp({ value: headAuthor.getBoundingClientRect().right - event.clientX - dateWidth - META_GAP / 2, min: MIN_AUTHOR_WIDTH, max: MAX_AUTHOR_WIDTH });
          applyAuthorWidth();
        },
        onReset: () => {
          sizes.authorWidth = null;
          applyAuthorWidth();
        },
      });
      authorHandle.classList.add('pa-git-colhandle', 'pa-git-colhandle-left');
      headTime.append(authorHandle);
      const colHandle = createSplitter({
        axis: 'x',
        onMove: (event) => {
          sizes.graphWidth = clamp({
            value: event.clientX - headGraph.getBoundingClientRect().left,
            min: MIN_GRAPH_WIDTH,
            max: Math.max(MIN_GRAPH_WIDTH, graphNaturalWidth()),
          });
          applyGraphWidth();
        },
        onReset: () => {
          sizes.graphWidth = null;
          applyGraphWidth();
        },
      });
      colHandle.classList.add('pa-git-colhandle');
      headGraph.append(element({ tag: 'span', text: 'Graph', attributes: { title: 'Graph' } }), colHandle);
      head.append(
        headGraph,
        element({ tag: 'span', className: 'pa-git-subject', text: '訊息' }),
        headTime,
        headAuthor,
        element({ tag: 'span', className: 'pa-git-meta pa-git-hashcol', text: '代碼' }),
      );
      commitsPane.append(graphBarOf(), head, commits);
      applyGraphWidth();
      applyAuthorWidth();
      // 捲到接近底部就自動載入下一頁
      commits.addEventListener('scroll', () => {
        if (commits.scrollTop + commits.clientHeight >= commits.scrollHeight - LOAD_MORE_DISTANCE) loadGraph({ mode: 'more' });
      });
      commitsPane.dataset.holder = 'graph';
      const diffPane = ({ holder, headClass, diffClass }) => {
        const pane = element({ tag: 'div', className: 'pa-git-pane', attributes: { 'data-holder': holder } });
        pane.append(
          element({ tag: 'div', className: `pa-git-diffhead ${headClass}`, attributes: { hidden: '' } }),
          element({ tag: 'div', className: `pa-git-diff ${diffClass}`, attributes: { tabindex: '0' } }),
        );
        return pane;
      };

      filesRef.tab = window.__paGitFiles.create({
        invoke,
        element,
        showToast,
        copyToClipboard,
        openInEditor,
        openFileMenu,
        menu,
        splitPath,
        codePalette,
        tokenSpans,
        loadingBlock,
        snapshot: () => ({ dir: view.dir, status: view.status }),
        attachDrag: (row, getEntry) => drag.attach(row, getEntry),
        onFileOpened: ({ path, isPinned }) => openEditorTab({ tab: makeTab({ kind: 'file', path }), isPinned }),
        requestRender: () => {
          touch();
          render();
        },
        sizes,
      });
      filesRef.tab.viewer.dataset.holder = 'file';
      const editor = element({ tag: 'div', className: 'pa-git-editor' });
      editor.append(
        element({ tag: 'div', className: 'pa-git-edtabs', attributes: { role: 'tablist' } }),
        commitsPane,
        diffPane({ holder: 'change', headClass: 'pa-git-changes-head', diffClass: 'pa-git-changes-diff' }),
        diffPane({ holder: 'commit', headClass: 'pa-git-detail-diffhead', diffClass: 'pa-git-detail-diff' }),
        filesRef.tab.viewer,
        // 頁面分頁：這裡只佔位置，頁面（iframe＋對話列）由 page-view.js 蓋在上面（搬動 iframe 會重新載入，所以不放進來）
        element({ tag: 'div', className: 'pa-git-pageslot', attributes: { 'data-holder': 'page' } }),
        element({ tag: 'div', className: 'pa-git-empty pa-git-edempty', text: '從左邊點一個檔案就會開在這裡；在「變更」按 repo 標題列的分支圖示看 Git Graph', attributes: { 'data-holder': 'empty' } }),
      );

      // 「頁面」側欄：Claude 用 HTML 回答產生的頁面清單（清單內容由 page-view.js 畫）
      const pagesLeft = element({ tag: 'div', className: 'pa-git-left pa-pages-left' });
      pagesLeft.append(element({ tag: 'div', className: 'pa-git-list pa-pages-list' }));
      // 「技能」側欄：這個資料夾能用的 skill，點了送進終端機（清單內容由 skills-panel.js 畫）
      const skillsLeft = element({ tag: 'div', className: 'pa-git-left pa-skills-left' });
      skillsLeft.append(element({ tag: 'div', className: 'pa-git-list pa-skills-list' }));

      // 左邊側欄（變更清單、檔案樹或頁面清單，共用寬度）＋分隔線＋檢視區
      const body = element({ tag: 'div', className: 'pa-git-body' });
      const applyListWidth = () => {
        const width = `${sizes.listWidth}px`;
        if (left.style.width !== width) left.style.width = width;
        if (pagesLeft.style.width !== width) pagesLeft.style.width = width;
        if (skillsLeft.style.width !== width) skillsLeft.style.width = width;
        filesRef.tab.applyWidth();
      };
      applyListWidth();
      sideWidth.applyChanges = applyListWidth;
      body.append(
        left,
        filesRef.tab.left,
        pagesLeft,
        skillsLeft,
        createSplitter({
          axis: 'x',
          onMove: (event) => {
            const rect = body.getBoundingClientRect();
            sizes.listWidth = clamp({ value: event.clientX - rect.left, min: MIN_PANE_WIDTH, max: rect.width - MIN_RIGHT_WIDTH });
            applyListWidth();
          },
          onReset: () => {
            sizes.listWidth = LIST_WIDTH;
            applyListWidth();
          },
        }),
        editor,
      );
      panel.append(body, element({ tag: 'div', className: 'pa-git-toast', attributes: { hidden: '' } }));
      panel.addEventListener('keydown', (event) => {
        if (browse.id && event.key === 'Escape' && !(event.target instanceof HTMLInputElement)) endBrowse();
      });
      document.body.append(panel);
      return panel;
    })();

  // 檔案分頁：agent 或資料夾變了就重新載入，再讓它自己重畫
  const renderFiles = () => {
    const key = `${view.agentId}|${view.dir}`;
    if (view.filesKey !== key) {
      view.filesKey = key;
      filesRef.tab.reset({ agentId: view.agentId, dir: view.dir });
      // 換了 agent：它原本開著的檔案分頁要重新載入
      const tab = activeTab();
      if (tab?.kind === 'file') filesRef.tab.showFile(tab.path);
    }
    filesRef.tab.update();
  };

  // ---- 檢視區的分頁（像 VS Code：預覽分頁斜體、雙擊固定、中鍵關閉） ----

  const activeTab = () => view.editor.tabs.find((tab) => tab.id === view.editor.activeId) ?? null;

  // 目前分頁換了：變更 diff、commit diff、檔案內容跟著換
  const syncActiveTab = () => {
    const tab = activeTab();
    if (tab && isRepoTab(tab)) activateRepo(tab.repo);
    const selected = tab?.kind === 'change' ? { kind: tab.group, path: tab.path } : null;
    if (selectionKey(selected) !== selectionKey(view.selected)) Object.assign(view, { selected, diffView: null, diffKey: null, diffSignature: null, lastFetch: 0 });
    if (tab?.kind === 'file' && view.filesKey === `${view.agentId}|${view.dir}`) filesRef.tab.showFile(tab.path);
    if (tab?.kind === 'commit' && (view.commitDiff?.hash !== tab.hash || view.commitDiff?.path !== tab.path)) {
      view.commitDiff = { hash: tab.hash, path: tab.path, diffView: null };
      loadCommitDiff();
    }
    touch();
  };
  const setEditor = (editor) => {
    view.editor = editor;
    editorsOf.set(view.agentId, editor);
    syncActiveTab();
    sync();
  };
  const openEditorTab = ({ tab, isPinned = false }) => {
    revealView();
    setEditor(calc.openTab({ editor: view.editor, tab, isPinned }));
  };
  const closeEditorTab = (id) => setEditor(calc.closeTab({ editor: view.editor, id }));

  const TAB_NOTES = { staged: '已暫存', unstaged: '工作樹', untracked: '未追蹤' };
  const tabLabelOf = (tab) => {
    // 有好幾個 repo 時標出是哪一個的
    const withRepo = (note) => [note, hasManyRepos() ? repoNameOf(tab.repo) : ''].filter(Boolean).join(' · ');
    if (tab.kind === 'graph') return { icon: '⎇', name: 'Git Graph', note: withRepo('') };
    const { name } = splitPath(tab.path);
    if (tab.kind === 'change') return { icon: '±', name, note: withRepo(TAB_NOTES[tab.group] ?? '') };
    if (tab.kind === 'commit') return { icon: '◇', name, note: withRepo(tab.hash.slice(0, 7)) };
    if (tab.kind === 'page') return { icon: '📄', name: window.__paPages?.titleOf(tab.path) ?? name, note: '' };
    return { icon: '', name, note: '' };
  };
  const openTabMenu = ({ event, tab }) =>
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        { label: '關閉', onClick: () => closeEditorTab(tab.id) },
        {
          label: '關閉其他',
          onClick: () => setEditor({ tabs: view.editor.tabs.filter((other) => other.id === tab.id), activeId: tab.id }),
        },
        {
          label: '全部關閉',
          onClick: () => setEditor(EMPTY_EDITOR),
        },
        ...(tab.path ? ['separator', { label: '複製路徑', onClick: () => copyToClipboard({ text: tab.path, label: '路徑' }) }] : []),
      ],
    });
  // 分頁列只在分頁有變時重建
  const renderTabStrip = (panel) => {
    const strip = panel.querySelector('.pa-git-edtabs');
    // 頁面的標題是讀到檔案後才知道的，也要算進去
    const key = JSON.stringify([view.editor, view.editor.tabs.map(tabLabelOf)]);
    if (strip.dataset.key === key) return;
    strip.dataset.key = key;
    strip.replaceChildren(
      ...view.editor.tabs.map((tab) => {
        const { icon, name, note } = tabLabelOf(tab);
        const el = element({
          tag: 'div',
          className: 'pa-git-edtab',
          attributes: { role: 'tab', title: tab.path ?? `Git Graph：${repoNameOf(tab.repo)}`, 'aria-selected': String(tab.id === view.editor.activeId), 'data-preview': String(tab.isPreview) },
        });
        const close = element({ tag: 'button', className: 'pa-git-edtab-close', text: '✕', attributes: { type: 'button', title: '關閉', 'aria-label': `關閉 ${name}` } });
        close.addEventListener('click', (event) => {
          event.stopPropagation();
          closeEditorTab(tab.id);
        });
        el.append(
          ...(icon ? [element({ tag: 'span', className: 'pa-git-edtab-icon', text: icon })] : []),
          element({ tag: 'span', className: 'pa-git-edtab-name', text: name }),
          ...(note ? [element({ tag: 'span', className: 'pa-git-edtab-note', text: note })] : []),
          close,
        );
        el.addEventListener('click', () => {
          setEditor({ ...view.editor, activeId: tab.id });
        });
        el.addEventListener('dblclick', () => setEditor(calc.pinTab({ editor: view.editor, id: tab.id })));
        // 拉到終端機放開，貼上路徑（跟檔案樹、變更清單一樣）
        drag.attach(el, () => tabDragEntryOf(tab));
        // 中鍵關閉（mousedown 擋掉，免得進入自動捲動）
        el.addEventListener('mousedown', (event) => event.button === 1 && event.preventDefault());
        el.addEventListener('auxclick', (event) => event.button === 1 && closeEditorTab(tab.id));
        el.addEventListener('contextmenu', (event) => {
          event.preventDefault();
          openTabMenu({ event, tab });
        });
        return el;
      }),
    );
    strip.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  };

  // 內容有變（isDirty）才重畫，並保留捲動位置
  const render = () => {
    if (!view.isDirty) return;
    view.isDirty = false;
    const panel = panelOf();
    // 詳情的兩欄每次重畫都是新節點：先記住捲動位置，畫完再接回去（沒展開時是 null）
    const scrollables = ['.pa-git-list', '.pa-git-changes-diff', '.pa-git-commits', '.pa-git-detail-files', '.pa-git-cdetail-info', '.pa-git-detail-diff'];
    const scrolls = scrollables.map((selector) => {
      const el = panel.querySelector(selector);
      return el ? { top: el.scrollTop, left: el.scrollLeft } : null;
    });
    // 詳情的檔案樹也是：鍵盤焦點在上面時，畫完要還給新的那個，上下鍵才能連續按
    const hadFilesFocus = document.activeElement?.classList.contains('pa-git-cdetail-files') === true;
    const changeCount = sectionEntries().reduce((sum, { section, entry }) => sum + (section.status?.changes.length ?? entry.changes ?? 0), 0);
    const tabBadge = panel.querySelector('[data-tab="changes"] .pa-git-tab-badge');
    if (tabBadge.dataset.count !== String(changeCount)) {
      tabBadge.dataset.count = String(changeCount);
      tabBadge.replaceChildren(...(changeCount > 0 ? [countBadge(changeCount)] : []));
    }
    setIfChanged({ el: panel.querySelector('.pa-git-root'), name: 'textContent', value: `‎${view.status?.root ?? gitDir() ?? ''}` });
    const isFiles = view.dock === 'files';
    const isPages = view.dock === 'pages';
    const isSkills = view.dock === 'skills';
    const isGit = !isFiles && !isPages && !isSkills;
    const holder = activeTab()?.kind ?? 'empty';
    const isSideCollapsed = String(collapsedSides.has(view.agentId));
    if (panel.dataset.sideCollapsed !== isSideCollapsed) panel.dataset.sideCollapsed = isSideCollapsed;
    const sideTab = isFiles ? 'files' : isPages ? 'pages' : isSkills ? 'skills' : 'changes';
    panel.querySelectorAll('.pa-git-tab').forEach((button) => button.setAttribute('aria-selected', String(button.dataset.tab === sideTab)));
    panel.querySelector('.pa-git-head-button').hidden = holder !== 'graph';
    const changesLeft = panel.querySelector('.pa-git-body > .pa-git-left:not(.pa-files-left):not(.pa-pages-left):not(.pa-skills-left)');
    changesLeft.style.display = isGit ? '' : 'none';
    filesRef.tab.left.style.display = isFiles ? '' : 'none';
    panel.querySelector('.pa-pages-left').style.display = isPages ? '' : 'none';
    panel.querySelector('.pa-skills-left').style.display = isSkills ? '' : 'none';
    panel.querySelectorAll('.pa-git-editor > [data-holder]').forEach((el) => {
      const display = el.dataset.holder === holder ? '' : 'none';
      if (el.style.display !== display) el.style.display = display;
    });
    renderTabStrip(panel);
    if (isFiles || holder === 'file') renderFiles();
    if (isGit) renderChangesSidebar(panel);
    if (isPages) renderPagesSidebar(panel);
    if (isSkills) window.__paSkills?.mount({ list: panel.querySelector('.pa-skills-list'), dir: view.dir });
    if (holder === 'change') renderChangeDiff(panel);
    if (holder === 'graph') renderGraph(panel);
    if (holder === 'commit') renderCommitDiff(panel);
    scrollables.forEach((selector, index) => {
      const el = panel.querySelector(selector);
      if (!el || !scrolls[index]) return;
      el.scrollTop = scrolls[index].top;
      el.scrollLeft = scrolls[index].left;
    });
    if (hadFilesFocus && !document.activeElement?.classList.contains('pa-git-cdetail-files')) panel.querySelector('.pa-git-cdetail-files')?.focus({ preventScroll: true });
    if (view.reveal) {
      panel.querySelector(`${view.reveal} [aria-selected="true"]`)?.scrollIntoView({ block: 'nearest' });
      view.reveal = null;
    }
  };

  // 標題列頁籤：切換左邊側欄。
  // 像 VS Code 的活動列：再點一次目前的側欄頁籤就收起側欄；收著時點任何一個都會展開
  const SIDE_DOCKS = { files: 'files', pages: 'pages', skills: 'skills', changes: 'git' };
  const selectMode = (id) => {
    const dockId = SIDE_DOCKS[id] ?? 'git';
    const { agentId } = view;
    if (view.dock === dockId) {
      if (!collapsedSides.delete(agentId)) collapsedSides.add(agentId);
      touch();
      return sync();
    }
    collapsedSides.delete(agentId);
    openDock({ agentId, id: dockId });
  };

  // ---- 頁面（Claude 用 HTML 回答產生的；讀檔、iframe、對話列都在 page-view.js）----

  // 某個 agent 檢視區的分頁：正在看的 agent 用 view.editor，其他的用記下來的
  const editorOf = (agentId) => (view.agentId === agentId ? view.editor : editorsOf.get(agentId) ?? EMPTY_EDITOR);
  const pagePathsOf = (agentId) => editorOf(agentId).tabs.filter((tab) => tab.kind === 'page').map((tab) => tab.path);
  // update 回傳同一個物件＝沒有變，不重畫
  const updateEditorOf = ({ agentId, update }) => {
    const previous = editorOf(agentId);
    const next = update(previous);
    if (next === previous) return;
    if (view.agentId === agentId) return setEditor(next);
    editorsOf.set(agentId, next);
  };
  const openPageTab = ({ path, isPinned }) => openEditorTab({ tab: makeTab({ kind: 'page', path }), isPinned });
  const renderPagesSidebar = (panel) => {
    const list = panel.querySelector('.pa-pages-list');
    const pages = window.__paPages;
    if (!pages) return list.replaceChildren(element({ tag: 'div', className: 'pa-git-empty', text: '頁面功能沒有載入' }));
    const shown = activeTab();
    // 清單每次都是同一個節點（裡面有搜尋框）：已經放著就不要重放，不然打字到一半會掉游標
    const listEl = pages.listElement({ agentId: view.agentId, openPaths: new Set(pagePathsOf(view.agentId)), activePath: shown?.kind === 'page' ? shown.path : null, onOpen: openPageTab });
    if (list.childNodes.length !== 1 || list.firstChild !== listEl) list.replaceChildren(listEl);
  };
  // 指令面板的「🧩 技能」：打開這個 session 的檔案面板、切到技能頁籤
  app().dockSkills = { open: (agentId) => openDock({ agentId, id: 'skills' }) };
  app().dockPages = {
    // Claude 產生了新頁面、或從別處（首頁工作區、終端機裡的路徑）要開：檔案面板沒開就開在「頁面」側欄，頁面開成固定分頁
    open: ({ agentId, path }) => {
      if (!openDocks.has(agentId)) openDock({ agentId, id: 'pages' });
      updateEditorOf({ agentId, update: (editor) => calc.openTab({ editor, tab: makeTab({ kind: 'page', path }), isPinned: true }) });
      if (view.agentId === agentId) revealView();
    },
    // 頁面檔案不見了（被清掉）：關掉它的分頁
    close: ({ agentId, path }) => updateEditorOf({ agentId, update: (editor) => calc.closeTab({ editor, id: makeTab({ kind: 'page', path }).id }) }),
    // 這個 agent 開著哪些頁面、目前分頁是哪一頁（不是頁面就 null）
    of: (agentId) => {
      const editor = editorOf(agentId);
      const active = editor.tabs.find((tab) => tab.id === editor.activeId);
      return { paths: pagePathsOf(agentId), active: active?.kind === 'page' ? active.path : null };
    },
    // 頁面清單或標題變了：側欄與分頁標題要重畫
    refresh: () => {
      touch();
      if (openDocks.has(app().terminalState().shownAgentId)) render();
    },
  };

  // ---- 讀資料 ----

  const noDirectory = () => {
    view.error = '找不到這個 agent 的工作資料夾（可能還沒收到資料夾清單，或它不是從資料夾清單開的）';
    touch();
    render();
  };

  // 該檔案的 diff 換了（內容或換檔案）：舊的展開紀錄作廢
  const forgetExpanded = (prefix) => {
    [...view.expanded.keys()].filter((key) => key.startsWith(prefix)).forEach((key) => view.expanded.delete(key));
  };
  const selectionKey = (selection) => (selection ? `${selection.kind}:${selection.path}` : null);

  // 檢視區換看另一個 repo：清掉上一個 repo 的 diff；各 repo 的狀態與圖譜留在自己的 section 裡，切回來不用重讀
  const activateRepo = (repo) => {
    const next = repo ?? null;
    if (next === view.repo) return;
    saveRepoChoice({ dir: view.dir, repo: next });
    Object.assign(view, { repo: next, commitDiff: null, selected: null, diffView: null, diffKey: null, diffSignature: null, expanded: new Map() });
    touch();
  };

  // 側欄展開著、但檢視區沒在看的 repo：只讀狀態（正在看的那個由 refreshNow 連 diff 一起讀）
  const refreshSection = async (section) => {
    const dir = dirOf(section);
    const startedAt = Date.now();
    section.isLoading = true;
    try {
      const answer = await invoke('git_status', { dir, known: section.status ? section.statusSignature : null });
      if (answer.unchanged && section.error === null) return;
      if (!answer.unchanged) Object.assign(section, { status: answer, statusSignature: answer.signature });
      section.error = null;
      touch();
    } catch (error) {
      if (section.error === String(error)) return;
      section.error = String(error);
      touch();
    } finally {
      section.isLoading = false;
      section.lastFetch = lastFetchOf({ dir, startedAt });
      render();
    }
  };
  const refreshOtherSections = () => {
    if (view.dock !== 'git' || view.repos == null) return;
    const others = sectionEntries()
      .filter(({ section }) => section.repo !== view.repo)
      .map(({ section, entry }) => ({ section, isOpen: isSectionOpen({ section, entry }) }));
    others
      .filter(({ isOpen }) => isOpen)
      .slice(0, MAX_WATCHED_SECTIONS)
      .forEach(({ section }) => ensureWatching(dirOf(section)));
    const free = MAX_SECTION_READS - others.filter(({ section }) => section.isLoading).length;
    const isDue = ({ section, isOpen }) => {
      const polling = isOpen ? SECTION_POLL_MS : FOLDED_SECTION_POLL_MS;
      return !section.isLoading && Date.now() - section.lastFetch >= pollInterval({ dir: dirOf(section), polling, watched: Math.max(polling, WATCHED_POLL_MS) });
    };
    // 展開的先讀：它們的清單正等著內容，收著的只是更新標題列上的數字
    const due = others.filter(isDue);
    [...due.filter(({ isOpen }) => isOpen), ...due.filter(({ isOpen }) => !isOpen)].slice(0, Math.max(0, free)).forEach(({ section }) => refreshSection(section));
  };

  // 問這個資料夾底下有哪些 repo（同時只問一次）。資料夾本身不是 repo 又還沒選過、或記住的那個不見了，就改看清單的第一個
  const loadRepos = async () => {
    const { agentId, dir } = view;
    if (!dir || view.isLoadingRepos) return;
    view.isLoadingRepos = true;
    try {
      const repos = await invoke('git_repos', { dir }).catch(() => []);
      if (view.agentId !== agentId || view.dir !== dir) return;
      Object.assign(view, { repos, reposAt: Date.now(), lastFetch: 0 });
      const isChoiceValid = view.repo == null ? repos.some(({ isRoot }) => isRoot) || repos.length === 0 : repos.some(({ path, isRoot }) => !isRoot && path === view.repo);
      if (!isChoiceValid) activateRepo(repos.find(({ isRoot }) => isRoot) ? null : (repos[0]?.path ?? null));
      // 還沒讀過、又收著的段只需要標題列上的分支與數字，git_repos 剛剛都查過了：當作剛讀過，不必每個 repo 馬上再各開一次 git
      // （一個資料夾可能有幾十個 repo，每次切到這個 agent 都會走到這裡）
      sectionEntries()
        .filter(({ section, entry }) => section.repo !== view.repo && section.status == null && section.error == null && entry.changes != null && !isSectionOpen({ section, entry }))
        .forEach(({ section }) => {
          section.lastFetch = Date.now();
        });
      touch();
    } finally {
      view.isLoadingRepos = false;
    }
  };

  const refreshNow = async () => {
    if (view.isLoading) return;
    const { agentId } = view;
    if (!view.dir) return noDirectory();
    // 還不知道這個資料夾有哪些 repo：先問（資料夾本身不是 repo 時要靠它選一個），問完會再進來
    if (view.repos == null) return loadRepos();
    const dir = gitDir();
    const startedWith = selectionKey(view.selected);
    const isStale = () => view.agentId !== agentId || gitDir() !== dir || selectionKey(view.selected) !== startedWith;
    ensureWatching(dir);
    const startedAt = Date.now();
    view.isLoading = true;
    try {
      // 帶上次的簽章：status、diff 都沒變時 Rust 只回 { unchanged: true }，這一輪不必傳資料、也不必重畫
      const answer = await invoke('git_status', { dir, known: view.status ? view.statusSignature : null });
      if (isStale()) return;
      const isStatusChanged = !answer.unchanged;
      // 切走又切回來，手上的狀態已經清掉了：下一輪不帶簽章重讀
      if (!isStatusChanged && !view.status) return;
      const status = isStatusChanged ? answer : view.status;
      const selected = followSelection({ groups: groupChanges(status.changes), selected: view.selected });
      // 檔案移到別組（暫存／取消暫存後）：分頁跟著換過去
      const shownTab = activeTab();
      if (selected && shownTab?.kind === 'change' && selected.kind !== shownTab.group) {
        view.editor = calc.retargetTab({ editor: view.editor, id: shownTab.id, tab: makeTab({ kind: 'change', group: selected.kind, path: selected.path, repo: shownTab.repo }) });
        editorsOf.set(agentId, view.editor);
      }
      const diffKey = selectionKey(selected);
      // 跟上次同一個檔案才帶 diff 的簽章
      const known = diffKey != null && diffKey === view.diffKey ? view.diffSignature : null;
      const readSelected = () =>
        selected.kind === 'conflict' ? invoke('git_conflict_view', { dir, path: selected.path, known }) : invoke('git_diff', { dir, path: selected.path, kind: selected.kind, palette: codePalette(), known });
      const diffAnswer = selected ? await readSelected() : null;
      if (isStale()) return;
      const isDiffChanged = diffAnswer != null && !diffAnswer.unchanged;
      const isChanged = isStatusChanged || isDiffChanged || selectionKey(view.selected) !== diffKey || view.error !== null;
      if (isStatusChanged) Object.assign(view, { status, statusSignature: status.signature });
      // 檔案分頁：git 狀態變了（有新檔案、檔案被刪…）就重新列出資料夾；平常只重讀正在看的檔案（沒動就不傳資料）
      if (view.dock === 'files') {
        if (isStatusChanged) filesRef.tab.refresh();
        else filesRef.tab.refreshFile();
      }
      Object.assign(view, { selected, error: null });
      if (diffAnswer == null) Object.assign(view, { diffView: null, diffKey: null, diffSignature: null });
      if (isDiffChanged) {
        forgetExpanded(`${diffKey}:`);
        Object.assign(view, { diffView: diffAnswer, diffKey, diffSignature: diffAnswer.signature });
      }
      peeks.set(agentId, { dir, changes: status.changes.length, stashes: status.stashes ?? 0, signature: view.statusSignature, lastFetch: Date.now() });
      if (isChanged) touch();
    } catch (error) {
      if (!isStale() && view.error !== String(error)) {
        view.error = String(error);
        touch();
      }
    } finally {
      view.isLoading = false;
      // 中途換了 repo：這一輪作廢，馬上再讀新的
      view.lastFetch = isStale() || (!view.status && !view.error) ? 0 : lastFetchOf({ dir, startedAt });
      if (view.agentId === agentId) render();
    }
  };

  // 點變更清單的檔案：在檢視區開它的 diff 分頁（預覽；雙擊固定）
  const selectChange = ({ section, kind, path, isPinned = false }) => {
    // 點到的是資料夾（還沒追蹤的整個資料夾）：沒有內容可顯示，先不處理
    if (calc.isFolderPath(path)) return;
    openEditorTab({ tab: makeTab({ kind: 'change', group: kind, path, repo: section.repo }), isPinned });
  };

  // ---- Git Graph 上方的工具列：換 repo、分支篩選、顯示遠端分支、搜尋、Fetch、重新整理（照 VS Code Git Graph） ----

  // Rust 端 git_log 的 filter 參數
  const logFilterOf = (graph) => ({ branches: graph.filter.branches, showRemotes: graph.filter.isRemoteShown });

  // 換篩選：圖譜從頭讀（線的排版、已載入的筆數都不一樣了）；分支選單與搜尋的字留著
  const setGraphFilter = ({ section, filter }) => {
    const { branches, search } = section.graph;
    section.graph = { ...emptyGraph(), filter, branches, search };
    touch();
    render();
    // 不是正在看的 repo：等切回來時 sync 會讀（lastFetch 是 0）
    if (section === activeSection()) loadGraph({ mode: 'more' });
  };

  const loadBranches = async ({ section, dir }) => {
    const { graph } = section;
    if (graph.isLoadingBranches) return;
    graph.isLoadingBranches = true;
    try {
      const branches = await invoke('git_branches', { dir });
      if (JSON.stringify(branches) === JSON.stringify(graph.branches)) return;
      graph.branches = branches;
      // 選著的分支被刪掉了：從篩選拿掉，不然 git 會說找不到這個分支
      const kept = calc.keptBranches({ chosen: graph.filter.branches, branches, isRemoteShown: graph.filter.isRemoteShown });
      if (kept.length !== graph.filter.branches.length && section.graph === graph) return setGraphFilter({ section, filter: { ...graph.filter, branches: kept } });
      touch();
      render();
    } catch (error) {
      showToast(`讀不到分支清單：${window.__paUi.friendlyError(error)}`);
    } finally {
      graph.isLoadingBranches = false;
    }
  };

  const refreshGraph = () => {
    const section = activeSection();
    const dir = gitDir();
    if (!dir) return;
    loadBranches({ section, dir });
    loadGraph({ mode: section.graph.commits.length > 0 ? 'reload' : 'more' });
  };

  // 從遠端抓新的 commit 與分支（不動工作區）；抓完重讀圖譜與分支選單
  const fetchRemote = async () => {
    const section = activeSection();
    const dir = gitDir();
    if (section.isFetching || !dir) return;
    section.isFetching = true;
    touch();
    render();
    try {
      await invoke('git_fetch', { dir });
      showToast('✓ Fetch 完成');
    } catch (error) {
      showToast(`Fetch 失敗：${calc.remoteErrorSummary(error)}`);
    } finally {
      section.isFetching = false;
      touch();
      render();
    }
    // 途中換到別的 repo 或 agent 就不重讀：那邊切回來時自己會讀
    if (section === activeSection()) refreshGraph();
  };

  // 目前這個 Graph 分頁改看另一個 repo；那個 repo 的 Graph 已經開著就直接切過去，不開第二個
  const switchGraphRepo = (repo) => {
    const tab = activeTab();
    if (tab?.kind !== 'graph') return;
    const next = makeTab({ kind: 'graph', repo });
    const isOpen = view.editor.tabs.some((other) => other.id === next.id);
    setEditor(isOpen ? { ...view.editor, activeId: next.id } : calc.retargetTab({ editor: view.editor, id: tab.id, tab: next }));
  };

  // 分支選單：勾選要看的分支（可以勾好幾個），勾了之後選單留著；「全部分支」清掉勾選
  const openBranchMenu = (anchor) => {
    const section = activeSection();
    const { filter, branches } = section.graph;
    const listed = (branches ?? []).filter((ref) => filter.isRemoteShown || !calc.isRemoteRef(ref));
    const markOf = (isOn) => (isOn ? '✓ ' : '　 ');
    const toggle = (ref) => {
      const chosen = filter.branches.includes(ref) ? filter.branches.filter((other) => other !== ref) : [...filter.branches, ref];
      setGraphFilter({ section, filter: { ...filter, branches: chosen } });
      openBranchMenu(anchor);
    };
    const { left, bottom } = anchor.getBoundingClientRect();
    menu.show({
      x: left,
      y: bottom,
      items: [
        { label: `${markOf(filter.branches.length === 0)}全部分支`, onClick: () => setGraphFilter({ section, filter: { ...filter, branches: [] } }) },
        ...(listed.length > 0 ? ['separator'] : []),
        ...listed.map((ref) => ({ label: `${markOf(filter.branches.includes(ref))}${calc.isRemoteRef(ref) ? '☁ ' : ''}${calc.branchLabelOf(ref)}`, onClick: () => toggle(ref) })),
      ],
    });
  };

  const setRemoteShown = (isRemoteShown) => {
    const section = activeSection();
    const { filter, branches } = section.graph;
    // 關掉遠端：選著的遠端分支一起拿掉
    const chosen = calc.keptBranches({ chosen: filter.branches, branches: branches ?? filter.branches, isRemoteShown });
    setGraphFilter({ section, filter: { branches: chosen, isRemoteShown } });
  };

  // 搜尋只找已經載入的 commit（往下捲會載入更多）。結果記著：commit 清單與搜尋的字都沒換就不重算
  const searchOf = (graph) => {
    const { query } = graph.search;
    const memo = graph.searchMemo;
    const hashes = memo?.commits === graph.commits && memo.query === query ? memo.hashes : calc.matchCommits({ commits: graph.commits, query });
    graph.searchMemo = { commits: graph.commits, query, hashes };
    return { hashes, current: hashes.includes(graph.search.hash) ? graph.search.hash : (hashes[0] ?? null) };
  };
  // 把目前那一筆捲到清單中間（自己算捲動位置：scrollIntoView 會連外層一起捲）
  const revealMatch = (graph) => {
    const rowEl = graph.rowEls.get(searchOf(graph).current)?.el;
    const commits = document.querySelector(`#${PANEL_ID} .pa-git-commits`);
    if (!rowEl?.isConnected || !commits) return;
    commits.scrollTop += rowEl.getBoundingClientRect().top - commits.getBoundingClientRect().top - (commits.clientHeight - ROW_HEIGHT) / 2;
  };
  const showSearch = ({ graph, search }) => {
    graph.search = search;
    touch();
    render();
    revealMatch(graph);
  };
  const setSearchQuery = (query) => showSearch({ graph: view.graph, search: { query, hash: null } });
  const stepSearch = (step) => {
    const { graph } = view;
    const hash = calc.stepMatch({ ...searchOf(graph), step });
    if (hash !== null) showSearch({ graph, search: { ...graph.search, hash } });
  };
  // 符合搜尋的列標上記號（data-match：'true'／目前那筆是 'current'）；列是重用的，只改跟上次不一樣的
  const markMatches = (graph) => {
    const { hashes, current } = searchOf(graph);
    if (hashes.length === 0 && graph.shownMatches.length === 0) return;
    const wanted = new Map(hashes.map((hash) => [hash, hash === current ? 'current' : 'true']));
    [...new Set([...graph.shownMatches, ...hashes])].forEach((hash) => {
      const rowEl = graph.rowEls.get(hash)?.el;
      const value = wanted.get(hash);
      if (!rowEl || rowEl.dataset.match === value) return;
      if (value) rowEl.dataset.match = value;
      else delete rowEl.dataset.match;
    });
    graph.shownMatches = hashes;
  };

  // 接著 pages（已經讀到的幾段，每段是 git_log 的回傳加上 hasMore）往下讀，直到至少有 wanted 筆、或歷史到底了
  const readLogPages = async ({ dir, wanted, pages, filter }) => {
    const last = pages.at(-1);
    const loaded = pages.reduce((sum, page) => sum + page.commits.length, 0);
    if (!last.hasMore || loaded >= wanted) return pages;
    const limit = clamp({ value: wanted - loaded, min: GRAPH_PAGE, max: GRAPH_RELOAD_MAX });
    const batch = await invoke('git_log', { dir, skip: loaded, limit, lanes: last.lanes, known: null, filter });
    return readLogPages({ dir, wanted, filter, pages: [...pages, { ...batch, hasMore: batch.commits.length === limit }] });
  };

  // 向 Rust 讀圖譜並放進 graph；回傳畫面要不要重畫（沒變就不用）。
  // 線的排版由 Rust 算好（git/graph.rs），分頁時把上一批留下的 lanes 帶回去；重讀時帶上次的簽章，沒變就不傳
  const readGraph = async ({ graph, dir, isMore }) => {
    const loaded = graph.commits.length;
    const filter = logFilterOf(graph);
    // 重讀先讀最前面那一段（Rust 一次最多給 GRAPH_RELOAD_MAX 筆）：絕大多數時候它沒變，後面的就不用動
    const limit = isMore ? GRAPH_PAGE : clamp({ value: loaded, min: GRAPH_PAGE, max: GRAPH_RELOAD_MAX });
    const batch = await invoke('git_log', {
      dir,
      skip: isMore ? loaded : 0,
      limit,
      lanes: isMore ? graph.lanes : [],
      // 簽章是上次重讀那幾筆的：筆數不一樣（中間又載入了更多）就對不上，不帶
      known: !isMore && graph.signatureLimit === limit ? graph.signature || null : null,
      filter,
    });
    if (batch.unchanged) {
      // 沒變；上次讀失敗留著的錯誤訊息要拿掉
      const hadError = graph.error !== null;
      graph.error = null;
      return hadError;
    }
    // 從頭讀的（重讀、或第一次載入）記下簽章，下次重讀同樣筆數時帶去問
    if (loaded === 0 || !isMore) Object.assign(graph, { signature: batch.signature, signatureLimit: limit });
    const head = { ...batch, hasMore: batch.commits.length === limit };
    // 手上的比這次讀的多（往下載入過超過 GRAPH_RELOAD_MAX 筆），而最前面這段跟手上的一樣：後面的照舊留著
    const isHeadOnly = !isMore && loaded > batch.commits.length && head.hasMore;
    if (isHeadOnly && graph.error === null && calc.isSameLogHead({ loaded: graph.commits, head: batch.commits })) return false;
    // 重讀到不一樣的：把原本載入的筆數補齊了再一起換上去，使用者捲到的地方才不會不見
    const pages = isMore ? [graph, head] : await readLogPages({ dir, wanted: loaded, filter, pages: [head] });
    Object.assign(graph, {
      commits: pages.flatMap((page) => page.commits),
      rows: pages.flatMap((page) => page.rows),
      lanes: pages.at(-1).lanes,
      width: Math.max(1, ...pages.map((page) => page.width)),
      hasMore: pages.at(-1).hasMore,
      error: null,
    });
    return true;
  };

  // mode：'more' 往下多載一頁；'reload' 從頭重讀（至少讀到目前已載入的筆數）
  const loadGraph = async ({ mode }) => {
    const { graph, agentId } = view;
    const section = activeSection();
    const dir = gitDir();
    const isMore = mode === 'more';
    if (graph.isLoading || !dir || view.repos == null || (isMore && !graph.hasMore)) return;
    ensureWatching(dir);
    const startedAt = Date.now();
    Object.assign(graph, { isLoading: true, isLoadingMore: isMore });
    const isChanged = await readGraph({ graph, dir, isMore }).catch((error) => {
      graph.error = String(error);
      return true;
    });
    Object.assign(graph, { isLoading: false, isLoadingMore: false, lastFetch: lastFetchOf({ dir, startedAt }) });
    // 分支選單：圖譜有變（多了 commit、分支動了）才重問，平常不多開一次 git
    if (view.agentId === agentId && graph.error === null && (isChanged || graph.branches == null)) loadBranches({ section, dir });
    // 重讀大多數時候都沒變，不必重畫（重畫還會讓整個面板馬上再同步一輪）；載入更多的話按鈕要換回來
    if (view.agentId !== agentId || !(isChanged || isMore)) return;
    touch();
    render();
  };

  // 點 commit 詳情裡的檔案：在檢視區開這個 commit 的 diff 分頁（預覽；雙擊固定）
  const selectCommitFile = ({ path, isPinned = false }) => {
    const hash = view.graph.selectedHash;
    if (!hash) return;
    view.graph.focusedFile = path;
    openEditorTab({ tab: makeTab({ kind: 'commit', hash, path, repo: view.repo }), isPinned });
  };

  // 讀 commit 分頁的 diff（開分頁時、換主題重新上色時）
  const loadCommitDiff = async () => {
    const { agentId } = view;
    const dir = gitDir();
    const { hash, path } = view.commitDiff ?? {};
    if (!hash) return;
    const diffView = await invoke('git_commit_diff', { dir, hash, path, palette: codePalette() }).catch((error) => ({ kind: 'raw', text: String(error) }));
    if (view.agentId !== agentId || view.commitDiff?.hash !== hash || view.commitDiff?.path !== path) return;
    view.commitDiff = { ...view.commitDiff, diffView };
    touch();
    render();
  };

  // hash 是 null：收起詳情。點開 commit 不自動開 diff（跟 VS Code Git Graph 一樣），點了檔案才開
  const selectCommit = async (hash) => {
    const { graph, agentId } = view;
    const dir = gitDir();
    const isSameCommit = graph.selectedHash === hash;
    Object.assign(graph, { selectedHash: hash, files: null, focusedFile: null, info: null });
    if (!isSameCommit) graph.collapsedDirs = new Set();
    touch();
    sync();
    if (hash == null) return;
    const isCurrent = () => view.agentId === agentId && graph.selectedHash === hash;
    // 詳情與檔案清單各自讀，誰先回來誰先顯示
    invoke('git_commit_info', { dir, hash })
      .then((info) => {
        if (!isCurrent()) return;
        graph.info = info;
        touch();
        render();
      })
      // 讀不到就維持顯示清單上的作者與標題，只提示一下
      .catch((error) => showToast(`讀不到 commit 詳情：${window.__paUi.friendlyError(error)}`));
    try {
      const files = await invoke('git_commit_files', { dir, hash });
      if (!isCurrent()) return;
      graph.files = files;
    } catch (error) {
      graph.files = [];
      showToast(`讀不到檔案清單：${window.__paUi.friendlyError(error)}`);
    }
    touch();
    render();
  };

  // ---- 複製、右鍵選單、在編輯器開啟 ----

  const copyToClipboard = async ({ text, label }) => {
    showToast((await menu.copyText(text)) ? `已複製${label}` : `複製${label}失敗`);
  };

  // editor：'vscode' 或 'vscode-insiders'。Rust 端用系統開啟 vscode:// 網址，不需要 code 指令在 PATH 上
  const openInEditor = async ({ path, editor, section = activeSection() }) => {
    try {
      await invoke('git_open_in_editor', { dir: dirOf(section), path, editor });
    } catch (error) {
      showToast(String(error));
    }
  };

  // Git 路徑（相對於 repo 根目錄）→ 拖到終端機時的 { relative（相對於 agent 工作資料夾）, absolute }
  const dragEntryOf = ({ path: gitPath, section = activeSection() }) => {
    const normalize = (value) => (value ?? '').replace(/\\/g, '/').replace(/\/+$/, '');
    const root = normalize(section.status?.root ?? dirOf(section));
    const dir = normalize(view.dir);
    const prefix = root && dir.toLowerCase().startsWith(`${root.toLowerCase()}/`) ? `${dir.slice(root.length + 1)}/` : '';
    const relative = prefix && gitPath.startsWith(prefix) ? gitPath.slice(prefix.length) : gitPath;
    return { relative, absolute: `${root}/${gitPath}` };
  };

  // 分頁拖到終端機：檔案分頁的路徑相對於檔案面板的資料夾、變更與 commit 相對於 Git 根目錄、頁面本來就是絕對路徑；Git Graph 不能拖
  const tabDragEntryOf = (tab) => {
    if (!tab.path) return null;
    if (tab.kind === 'file') return { relative: tab.path, absolute: `${(view.dir ?? '').replace(/\\/g, '/')}/${tab.path}` };
    if (tab.kind === 'page') return { relative: tab.path, absolute: tab.path };
    return dragEntryOf({ path: tab.path, section: sectionOf(tab.repo) });
  };

  const absolutePathOf = ({ path, section = activeSection() }) => `${section.status?.root ?? dirOf(section)}/${path}`;

  // 檔案的右鍵選單；leading 放在最上面、extra 放在最下面，都是這個地方才有的項目（例如開啟檔案、暫存、捨棄）；isMissing＝檔案已不在工作區，無法開啟
  // 「變更」與圖譜的檔案清單才需要（檔案分頁本身就是檔案面板）：跟清單列上的開啟檔案按鈕一樣，開在「📁 檔案」面板
  const openInFilesItem = ({ path, isMissing, section }) => ({ label: '開啟檔案', isDisabled: isMissing, onClick: () => app().openInFiles(absolutePathOf({ path, section })) });
  const revealInFilesItem = ({ path, isMissing, section }) => ({ label: '在檔案樹中顯示', isDisabled: isMissing, onClick: () => revealInFiles(absolutePathOf({ path, section })) });

  const openFileMenu = ({ event, path, section = activeSection(), isMissing, leading = [], extra = [] }) =>
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        ...(leading.length > 0 ? [...leading, 'separator'] : []),
        { label: '複製路徑', onClick: () => copyToClipboard({ text: path, label: '路徑' }) },
        { label: '複製完整路徑', onClick: () => copyToClipboard({ text: absolutePathOf({ path, section }), label: '完整路徑' }) },
        'separator',
        { label: '在 VS Code 開啟', isDisabled: isMissing, onClick: () => openInEditor({ path, editor: 'vscode', section }) },
        { label: '在 VS Code Insiders 開啟', isDisabled: isMissing, onClick: () => openInEditor({ path, editor: 'vscode-insiders', section }) },
        ...(extra.length > 0 ? ['separator', ...extra] : []),
      ],
    });

  // 重新讀狀態與圖（checkout、改分支名之後）
  const reloadAll = () => {
    view.lastFetch = 0;
    view.graph.lastFetch = 0;
    loadGraph({ mode: 'reload' });
  };

  const checkout = async ({ target, description }) => {
    const dir = gitDir();
    const isConfirmed = await window.__paUi.confirm({
      title: `切換到 ${description}？`,
      lines: [...repoLine(), '工作區有還沒提交的變更時，git 可能會拒絕切換（不會弄丟你的變更）。'],
      okText: '切換',
    });
    if (!isConfirmed) return;
    try {
      const result = await invoke('git_checkout', { dir, target });
      showToast(result ? result.split('\n').filter(Boolean).pop() : `已切換到 ${target}`);
    } catch (error) {
      showToast(`切換失敗：${String(error).split('\n').filter(Boolean).slice(-2).join(' ')}`);
    }
    reloadAll();
  };

  const openCommitMenu = ({ event, commit }) =>
    menu.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        // 這個 commit 上的分支（本機與遠端）各一個 checkout；目前所在的分支不用
        ...parseRefs(commit.refs)
          .filter(({ kind, name }) => (kind === 'branch' || kind === 'remote') && !name.endsWith('/HEAD'))
          .map(({ name, kind }) => ({ label: `Checkout ${kind === 'remote' ? '遠端分支' : '分支'} ${name}`, onClick: () => checkout({ target: name, description: `${kind === 'remote' ? '遠端分支' : '分支'}「${name}」` }) })),
        { label: `Checkout 這個 commit（${commit.hash.slice(0, 7)}，detached）`, onClick: () => checkout({ target: commit.hash, description: `commit ${commit.hash.slice(0, 7)}（不在任何分支上，detached HEAD）` }) },
        'separator',
        { label: `複製 hash（${commit.hash.slice(0, 7)}）`, onClick: () => copyToClipboard({ text: commit.hash.slice(0, 7), label: 'hash' }) },
        { label: '複製完整 hash', onClick: () => copyToClipboard({ text: commit.hash, label: '完整 hash' }) },
        'separator',
        { label: '複製標題', onClick: () => copyToClipboard({ text: commit.subject, label: '標題' }) },
        {
          label: '複製完整訊息',
          onClick: async () => {
            try {
              copyToClipboard({ text: await invoke('git_commit_message', { dir: gitDir(), hash: commit.hash }), label: '完整訊息' });
            } catch (error) {
              showToast(String(error));
            }
          },
        },
      ],
    });

  // 圖譜：跳到 HEAD（目前所在的 commit）並選取它
  const jumpToHead = () => {
    const commit = view.graph.commits.find((candidate) => parseRefs(candidate.refs).some(({ kind }) => kind === 'head'));
    if (!commit) return showToast('HEAD 不在已載入的 commit 裡，先往下載入更多');
    view.reveal = '.pa-git-commits';
    selectCommit(commit.hash);
  };

  // ---- 鍵盤 ----

  // ↑↓ 移一個、PageUp／PageDown 移十個、Home／End 到頭尾；不是移動用的按鍵回 null
  const KEY_STEPS = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 };
  const targetIndex = ({ key, current, length }) => {
    if (key === 'Home') return 0;
    if (key === 'End') return length - 1;
    const step = KEY_STEPS[key];
    if (step === undefined) return null;
    // 還沒選任何一個時，往下從第一個開始、往上從最後一個開始
    const base = current < 0 ? (step > 0 ? -1 : length) : current;
    return clamp({ value: base + step, min: 0, max: length - 1 });
  };

  // 處理掉這個按鍵：不讓瀏覽器預設動作（捲動）與底下的終端機、App 快捷鍵再收到
  const consume = (event) => {
    event.preventDefault();
    event.stopPropagation();
  };

  const orderedChanges = (section) =>
    groupsOf(section)
      .filter(({ kind }) => !collapsedGroups.has(groupKeyOf({ section, kind })))
      .flatMap(({ kind, files }) => files.map((file) => ({ kind, path: file.path })));

  const askDiscard = ({ section, confirmKey }) => {
    section.confirming = confirmKey;
    touch();
    render();
  };

  // 變更清單：↑↓ 選檔案、空白鍵暫存／取消暫存、Delete 捨棄（會先確認；確認時 Enter 同意、Esc 取消）、Enter 跳到 diff
  const onChangesKey = ({ event, section }) => {
    const items = orderedChanges(section);
    if (items.length === 0) return;
    const current = section.repo === view.repo ? items.findIndex((item) => view.selected?.kind === item.kind && view.selected?.path === item.path) : -1;
    const selected = items[current];
    const index = targetIndex({ key: event.key, current, length: items.length });
    if (index !== null) {
      consume(event);
      view.reveal = '.pa-git-list';
      return selectChange({ section, ...items[index] });
    }
    if (!selected) return;
    const confirmKey = `${selected.kind}:${selected.path}`;
    if (event.key === ' ') {
      consume(event);
      return (selected.kind === 'staged' ? unstage : stage)({ section, paths: [selected.path] });
    }
    if ((event.key === 'Delete' || event.key === 'Backspace') && selected.kind !== 'staged' && selected.kind !== 'conflict') {
      consume(event);
      return askDiscard({ section, confirmKey });
    }
    if (event.key === 'Escape' && section.confirming) {
      consume(event);
      section.confirming = null;
      touch();
      return render();
    }
    if (event.key === 'Enter') {
      consume(event);
      if (section.confirming === confirmKey) return discard({ section, path: selected.path, kind: selected.kind });
      document.querySelector(`#${PANEL_ID} .pa-git-changes-diff`)?.focus();
    }
  };

  // 圖譜的 commit 清單：↑↓ 選 commit、Enter 跳到 diff
  const onGraphKey = (event) => {
    const { commits, selectedHash } = view.graph;
    if (commits.length === 0) return;
    const index = targetIndex({ key: event.key, current: commits.findIndex((commit) => commit.hash === selectedHash), length: commits.length });
    if (index !== null) {
      consume(event);
      view.reveal = '.pa-git-commits';
      return selectCommit(commits[index].hash);
    }
    // Enter：跳到展開詳情的檔案樹，用上下鍵選檔案
    if (event.key === 'Enter') {
      consume(event);
      document.querySelector(`#${PANEL_ID} .pa-git-cdetail-files`)?.focus();
    }
  };

  // commit 的檔案清單：↑↓ 選檔案
  const onCommitFilesKey = (event) => {
    const { graph } = view;
    if (!graph.files?.length) return;
    // 上下鍵照畫面上的樹狀順序走（收起來的資料夾裡的檔案跳過）
    const files = fileTree({ files: graph.files, collapsed: graph.collapsedDirs }).filter((item) => item.kind === 'file').map((item) => item.file);
    const selectedFile = graph.focusedFile;
    // Enter：開這個檔案在這個 commit 的 diff 分頁（固定分頁；Graph 分頁留在後面）
    if (event.key === 'Enter' && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey) {
      if (!files.some((candidate) => candidate.path === selectedFile)) return;
      consume(event);
      return selectCommitFile({ path: selectedFile, isPinned: true });
    }
    // 上下鍵只移動反白，不開分頁：開了分頁 Graph 會被蓋到後面，就不能繼續選
    const index = targetIndex({ key: event.key, current: files.findIndex((file) => file.path === selectedFile), length: files.length });
    if (index === null) return;
    consume(event);
    graph.focusedFile = files[index].path;
    view.reveal = '.pa-git-detail-files';
    touch();
    render();
  };

  // ---- 位置同步與開關 ----

  // 開（或切換）某個 agent 的停靠區
  const openDock = ({ agentId, id }) => {
    if (agentId == null) return;
    // 打開 Git 時順便看有沒有新的 repo（新 clone 的）
    if (id === 'git' && view.agentId === agentId && Date.now() - view.reposAt >= REPOS_STALE_MS) loadRepos();
    openDocks.set(agentId, id);
    view.lastFetch = 0;
    view.graph.lastFetch = 0;
    touch();
    sync();
  };
  // Ctrl+` 顯示／隱藏終端機（檔案、Git 模式下）：隱藏時檢視拉滿，再按一次回來並把游標還給終端機
  const toggleTerminal = () => {
    const agentId = app().terminalState().shownAgentId;
    if (agentId == null || !openDocks.has(agentId)) return;
    if (hiddenTerminals.has(agentId)) {
      hiddenTerminals.delete(agentId);
      sync();
      visibleXterm()?.querySelector('textarea')?.focus();
    } else {
      hiddenTerminals.add(agentId);
      collapsedViews.delete(agentId);
      document.activeElement?.blur?.();
      sync();
    }
  };

  // 收合／展開檢視：收起來時終端機往上拉到標題列正下方（跟隱藏終端機相反）
  const toggleView = () => {
    const agentId = app().terminalState().shownAgentId;
    if (agentId == null || !openDocks.has(agentId)) return;
    if (!collapsedViews.delete(agentId)) {
      collapsedViews.add(agentId);
      hiddenTerminals.delete(agentId);
    }
    sync();
  };
  // 選了檔案、變更、commit 就是想看內容：檢視收著時自動展開
  const revealView = () => {
    if (collapsedViews.delete(app().terminalState().shownAgentId)) sync();
  };

  // 收起：終端機恢復原本大小
  const closeDock = (agentId) => {
    openDocks.delete(agentId);
    hiddenTerminals.delete(agentId);
    collapsedViews.delete(agentId);
    collapsedSides.delete(agentId);
    dock.release(visibleXterm());
    const panel = document.getElementById(PANEL_ID);
    if (panel) panel.style.display = 'none';
    sync();
  };

  // 切換鈕裡的「圖示＋文字」，精簡模式（見 sync）只留圖示
  const pillText = ({ icon, label }) => {
    const wrapper = element({ tag: 'span', className: 'pa-pill-text' });
    wrapper.append(element({ tag: 'span', text: icon }), element({ tag: 'span', className: 'pa-pill-label', text: ` ${label}` }));
    return wrapper;
  };

  // 工具列上的切換鈕：檔案／Git（亮著的那顆再點一次就收起，回到終端機滿版）；回傳 { container, git, files }
  // 這個 session 的 shell 要開在哪個資料夾：pixel-agents 知道的專案資料夾，不然就是小程式開它時用的資料夾
  const shellDirOf = (agentId) => app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId) ?? null;
  const openFolderOf = (agentId) => {
    const dir = shellDirOf(agentId);
    const failed = (error) => window.__paUi.notice({ title: '打不開這個資料夾', lines: [window.__paUi.friendlyError(error)] });
    if (!dir) return failed('還不知道這個 agent 的工作資料夾');
    window.__TAURI_INTERNALS__.invoke('files_open_folder', { dir }).catch(failed);
  };
  app().openFolderOf = openFolderOf;

  const pillsOf = () => {
    const existing = document.getElementById(PILLS_ID);
    if (existing) return { container: existing, git: document.getElementById(TOGGLE_ID), files: document.getElementById(FILES_TOGGLE_ID) };
    const container = element({ tag: 'div', attributes: { id: PILLS_ID } });
    const shown = () => app().terminalState().shownAgentId;
    const files = element({ tag: 'button', attributes: { id: FILES_TOGGLE_ID, type: 'button', title: '瀏覽這個 agent 工作資料夾的檔案（唯讀）；再點一次收起' } });
    const git = element({ tag: 'button', attributes: { id: TOGGLE_ID, type: 'button', title: '看這個 agent 工作資料夾的 Git：變更、提交、分支圖' } });
    // 開一個普通的 shell（終端機面板，shell-panel.js）：任何模式都可以按，純 Claude 模式開了之後終端機上方會多一排分頁
    const shell = element({ tag: 'button', attributes: { id: 'pa-shell-toggle', type: 'button', title: '在這個 session 的專案資料夾開一個新的終端機（shell）' } });
    shell.append(pillText({ icon: '⌨', label: '終端機' }));
    shell.addEventListener('click', () => {
      const xterm = visibleXterm();
      if (xterm) window.__paShellPanel?.openFor({ agentId: shown(), xterm, dir: shellDirOf(shown()) });
    });
    const folder = element({ tag: 'button', attributes: { id: 'pa-open-folder', type: 'button', title: '用檔案總管打開這個 agent 的工作資料夾' } });
    folder.append(pillText({ icon: '📂', label: '開資料夾' }));
    folder.addEventListener('click', () => openFolderOf(shown()));
    files.append(pillText({ icon: '📁', label: '檔案' }));
    git.append(pillText({ icon: '⎇', label: 'Git' }));
    // 亮著的那顆（sync 標的 aria-pressed）再點一次＝收起；檔案那顆在「頁面」「技能」頁籤時也算亮著
    const toggleDock = ({ button, id }) => (button.getAttribute('aria-pressed') === 'true' ? closeDock(shown()) : openDock({ agentId: shown(), id }));
    files.addEventListener('click', () => toggleDock({ button: files, id: 'files' }));
    git.addEventListener('click', () => toggleDock({ button: git, id: 'git' }));
    container.style.display = 'none';
    container.append(files, git, shell, folder);
    document.body.append(container);
    return { container, git, files };
  };

  // 按鈕文字「⎇ Git」後面接小標；有東西要提醒時外框變橘色
  const updateToggleBadges = ({ toggle, peek }) => {
    const key = `${peek?.changes ?? 0}:${peek?.stashes ?? 0}`;
    if (toggle.dataset.badges === key) return;
    toggle.dataset.badges = key;
    toggle.dataset.alert = String((peek?.changes ?? 0) > 0 || (peek?.stashes ?? 0) > 0);
    toggle.replaceChildren(
      pillText({ icon: '⎇', label: 'Git' }),
      ...(peek?.changes > 0 ? [countBadge(peek.changes)] : []),
      ...(peek?.stashes > 0 ? [stashBadge(peek.stashes)] : []),
    );
    toggle.title =
      peek?.changes > 0 || peek?.stashes > 0
        ? `${peek.changes > 0 ? `有 ${peek.changes} 個還沒提交的變更` : ''}${peek.changes > 0 && peek.stashes > 0 ? '、' : ''}${peek.stashes > 0 ? `有 ${peek.stashes} 筆 stash` : ''}，點開來看看`
        : '看這個 agent 工作資料夾的 Git：變更、提交、分支圖';
  };

  // 這個 agent 的側欄寬度；收合（collapsedSides）時只剩右邊的檢視（寬度 0，終端機也往左貼齊）
  const sideWidthOf = (agentId) => (collapsedSides.has(agentId) ? 0 : sizes.listWidth);
  // ---- 瀏覽模式（不開 agent） ----

  // 面板蓋在左邊清單右側的整塊畫面上
  const placeBrowsePanel = (panel) => {
    const left = Math.max(0, ...[...document.querySelectorAll('.pa-col-sidebar, .pa-col-cards')].map((el) => el.getBoundingClientRect().right).filter((right) => right < window.innerWidth / 2));
    const wanted = { display: 'flex', left: `${left}px`, top: '0px', width: `${window.innerWidth - left}px`, height: `${window.innerHeight}px` };
    Object.entries(wanted).forEach(([name, value]) => setIfChanged({ el: panel.style, name, value }));
  };

  const endBrowse = () => {
    if (!browse.id) return;
    const id = browse.id;
    Object.assign(browse, { id: null, directory: null, shownAtOpen: null, isLaunching: false });
    editorsOf.delete(id);
    collapsedSides.delete(id);
    const panel = document.getElementById(PANEL_ID);
    if (panel) {
      delete panel.dataset.browse;
      panel.style.display = 'none';
    }
    touch();
    sync();
  };

  const browseFolder = (directory) => {
    const id = `browse:${directory.path}`;
    if (browse.id && browse.id !== id) editorsOf.delete(browse.id);
    Object.assign(browse, { id, directory, shownAtOpen: app().terminalState().shownAgentId, isLaunching: false });
    touch();
    sync();
  };
  app().browseFolder = browseFolder;

  const launchFromBrowse = async () => {
    const { id, directory } = browse;
    if (!id || browse.isLaunching) return;
    browse.isLaunching = true;
    try {
      const agentId = await app().launchClaude({ directory, name: directory.name });
      if (browse.id !== id) return;
      const dir = app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId) ?? directory.path;
      // 開著的分頁、展開的資料夾、捲到哪，都交給新的 agent
      editorsOf.set(agentId, view.editor);
      filesRef.tab.handOver({ agentId, dir });
      openDocks.set(agentId, 'files');
      endBrowse();
    } catch (error) {
      browse.isLaunching = false;
      window.__paUi.notice({ title: '開不了 agent', lines: [String(error?.message ?? error)] });
    }
  };

  const syncBrowse = () => {
    const panel = panelOf();
    document.getElementById(PILLS_ID)?.style.setProperty('display', 'none');
    dock.release(visibleXterm());
    window.__paShellPanel?.place(null);
    window.__paPages?.place(null);
    if (view.agentId !== browse.id) resetView({ agentId: browse.id });
    if (view.dock !== 'files') {
      view.dock = 'files';
      touch();
    }
    if (panel.dataset.browse !== 'true') panel.dataset.browse = 'true';
    if (panel.dataset.viewCollapsed !== 'false') panel.dataset.viewCollapsed = 'false';
    render();
    filesRef.tab.applyWidth();
    placeBrowsePanel(panel);
    if (Date.now() - view.lastFetch >= pollInterval({ dir: gitDir(), polling: REFRESH_MS, watched: WATCHED_POLL_MS })) refreshNow();
  };

  // 點左邊的角色卡就是要回到 agent（點的是同一個時 shownAgentId 不會變）
  document.addEventListener('click', (event) => browse.id && !browse.isLaunching && event.target instanceof Element && event.target.closest('.pa-col-cards') && endBrowse(), true);

  const sync = () => {
    const shownAgentId = app().terminalState().shownAgentId;
    if (browse.id) {
      if (document.hidden) return;
      if (browse.isLaunching || shownAgentId === browse.shownAtOpen) return syncBrowse();
      return endBrowse();
    }
    const xterm = shownAgentId != null && !isBrowserAgent(shownAgentId) ? visibleXterm() : null;
    const pillsContainer = document.getElementById(PILLS_ID);
    const panel = document.getElementById(PANEL_ID);
    if (!xterm || document.hidden) {
      if (pillsContainer) pillsContainer.style.display = 'none';
      if (panel) panel.style.display = 'none';
      dock.release(null);
      window.__paShellPanel?.place(null);
      window.__paPages?.place(null);
      return;
    }
    // 切換淺色／深色主題後，圖譜線的顏色要重畫
    const lightMark = document.documentElement.dataset.paLight;
    if (view.lightMark !== lightMark) {
      view.lightMark = lightMark;
      touch();
    }
    // 程式碼配色變了：diff 重新向 Rust 要（簽章含配色，清掉後下一輪一定拿到新顏色），展開過的隱藏行也作廢
    const paletteMark = codePalette();
    if (view.paletteMark !== paletteMark) {
      const isFirst = view.paletteMark === undefined;
      view.paletteMark = paletteMark;
      if (!isFirst) {
        Object.assign(view, { diffSignature: null, lastFetch: 0 });
        view.expanded.clear();
        if (view.commitDiff) loadCommitDiff();
      }
    }
    const dockView = openDocks.get(shownAgentId);
    const pills = pillsOf();
    // 工具列上的切換鈕：放在名字按鈕後面（跟名字同一列）；找不到名字按鈕就放終端機左上角。目前的模式反白
    pills.container.style.display = 'flex';
    const isTopbarCollapsed = document.documentElement.dataset.paTopbar === 'collapsed';
    const nameRect = isTopbarCollapsed ? null : document.querySelector('.pa-agent-name')?.getBoundingClientRect();
    const arrowRect = document.querySelector('.pa-topbar-toggle')?.getBoundingClientRect();
    const baseRect = (xterm.parentElement ?? xterm).getBoundingClientRect();
    // 頂端列收起、或名字按鈕到用量條之間放不下完整文字時，只顯示圖示
    // 用量條固定置中、不跟著切換鈕移動（以前會推開它，開終端機時左右跳動）；放不下就只靠這裡把切換鈕縮成圖示
    const usage = isTopbarCollapsed ? null : document.querySelector('[data-testid="usage-panel"], .pa-usage');
    const usageLeft = usage ? usage.getBoundingClientRect().left : null;
    const isCompact = isTopbarCollapsed || (nameRect != null && usageLeft != null && usageLeft - nameRect.right < PILLS_FULL_WIDTH);
    // 值沒變就不寫：這裡每次同步都會走到，寫了就會觸發樣式重算與別人的監看器
    const press = ({ button, isPressed }) => {
      if (button.getAttribute('aria-pressed') !== String(isPressed)) button.setAttribute('aria-pressed', String(isPressed));
    };
    if (pills.container.dataset.compact !== String(isCompact)) pills.container.dataset.compact = String(isCompact);
    const left = nameRect ? nameRect.right + TOGGLE_GAP : arrowRect ? arrowRect.right + TOGGLE_GAP / 2 : baseRect.left + TOGGLE_EDGE_GAP;
    const top = nameRect
      ? nameRect.top + (nameRect.height - pills.container.offsetHeight) / 2
      : arrowRect
        ? arrowRect.top + (arrowRect.height - pills.container.offsetHeight) / 2
        : baseRect.top + TOGGLE_EDGE_GAP;
    Object.assign(pills.container.style, { left: `${left}px`, top: `${top}px` });
    press({ button: pills.files, isPressed: dockView === 'files' || dockView === 'pages' || dockView === 'skills' });
    press({ button: pills.git, isPressed: dockView === 'git' });
    // 面板開著時 refreshNow 也會更新 peeks，小標要跟著變（值沒變就不碰 DOM）
    updateToggleBadges({ toggle: pills.git, peek: peeks.get(shownAgentId) });
    if (!dockView) {
      // 收起：終端機恢復原本大小，順便讀 Git 狀態給「⎇ Git」上的小標。
      // 這個 session 開了 shell（終端機面板）的話，上方留一條分頁列，其他照舊滿版
      const pureShellPanel = window.__paShellPanel;
      const pureStrip = pureShellPanel?.hasShells(shownAgentId) ? dock.layoutPure({ xterm, stripHeight: pureShellPanel.STRIP_HEIGHT }) : null;
      if (!pureStrip) dock.release(xterm);
      pureShellPanel?.place(pureStrip ? { agentId: shownAgentId, xterm, dir: shellDirOf(shownAgentId), strip: pureStrip } : null);
      const agentDir = shellDirOf(shownAgentId);
      const dir = savedRepoOf(agentDir) ?? agentDir;
      const peek = peeks.get(shownAgentId);
      if (dir) {
        ensureWatching(dir);
        // 有變動就查，但最快 PEEK_MS 一次：agent 連續寫檔時每一批都會通知，按鈕上的小標不必跟那麼緊（每查一次是一個 git 程序）
        const peekGap = peek?.isStale ? PEEK_MS : pollInterval({ dir, polling: PEEK_MS, watched: WATCHED_POLL_MS });
        if (Date.now() - (peek?.lastFetch ?? 0) >= peekGap) peekStatus({ agentId: shownAgentId, dir });
      }
      if (panel) panel.style.display = 'none';
      window.__paPages?.place(null);
      return;
    }
    const isNewAgent = view.agentId !== shownAgentId;
    if (isNewAgent) resetView({ agentId: shownAgentId });
    if (view.dock !== dockView) {
      view.dock = dockView;
      touch();
    }
    if (!view.dir) view.dir = shellDirOf(shownAgentId);
    const shownPanel = panelOf();
    // 先重畫，再依目前頁籤的側欄寬度排版：側欄全高、檢視在右上，終端機縮到右下（pixel-agents 會自己重新計算欄列）
    render();
    // 「檔案」與「變更」的側欄共用寬度：在其中一邊拖過，另一邊也要跟上
    sideWidth.applyChanges?.();
    filesRef.tab?.applyWidth();
    // 終端機面板（shell-panel.js）：終端機上方一排分頁，第一個是 Claude，其他是自己開的 shell；終端機被收起來時不顯示
    const isTerminalHidden = hiddenTerminals.has(shownAgentId);
    // 檢視收合的 CSS 屬性要跟排版同一個地方寫：render() 只有 isDirty 才跑，這裡每次 sync 都會走到，兩邊才不會錯開（錯開會疊在一起）
    // 沒有開著的分頁：檢視收起來，終端機佔滿右邊（收合鈕的狀態不受影響）。終端機也藏起來時不收，不然右邊什麼都沒有
    const isEditorEmpty = view.editor.tabs.length === 0 && !isTerminalHidden;
    const isViewCollapsed = collapsedViews.has(shownAgentId) || isEditorEmpty;
    if (shownPanel.dataset.viewCollapsed !== String(isViewCollapsed)) shownPanel.dataset.viewCollapsed = String(isViewCollapsed);
    const viewToggle = shownPanel.querySelector('.pa-git-viewtoggle');
    const isToggled = collapsedViews.has(shownAgentId);
    if (viewToggle.getAttribute('aria-pressed') !== String(isToggled)) viewToggle.setAttribute('aria-pressed', String(isToggled));
    const shellPanel = window.__paShellPanel;
    const placed = dock.layout({ xterm, panel: shownPanel, sideWidth: sideWidthOf(shownAgentId), isTerminalHidden, isViewCollapsed, stripHeight: shellPanel?.STRIP_HEIGHT ?? 0 });
    shellPanel?.place(placed && !isTerminalHidden ? { agentId: shownAgentId, xterm, dir: view.dir ?? shellDirOf(shownAgentId), strip: placed.strip } : null);
    // 目前分頁是頁面：告訴 page-view.js 檢視區在哪裡，它把頁面蓋上去（排版寫完才讀位置）
    const shownTab = activeTab();
    const slotRect = shownTab?.kind === 'page' && !isViewCollapsed ? shownPanel.querySelector('.pa-git-pageslot').getBoundingClientRect() : null;
    window.__paPages?.place(slotRect && slotRect.width > 0 && slotRect.height > 0 ? { agentId: shownAgentId, path: shownTab.path, rect: slotRect } : null);
    if (Date.now() - view.lastFetch >= pollInterval({ dir: gitDir(), polling: REFRESH_MS, watched: WATCHED_POLL_MS })) refreshNow();
    refreshOtherSections();
    const { graph } = view;
    const graphInterval = pollInterval({ dir: gitDir(), polling: GRAPH_REFRESH_MS, watched: GRAPH_WATCHED_POLL_MS });
    if (activeTab()?.kind === 'graph' && Date.now() - graph.lastFetch >= graphInterval) loadGraph({ mode: graph.commits.length > 0 ? 'reload' : 'more' });
  };

  // ---- 終端機 Ctrl+點檔案路徑（page-links.js）：在專案資料夾裡就開「📁 檔案」面板並選到它 ----

  // 檔案在專案資料夾裡的相對路徑（用 /）；不在裡面回 null。Windows 路徑不分大小寫
  const relativeToProject = ({ dir, path }) => {
    const root = dir.replaceAll('\\', '/').replace(/\/+$/, '');
    const target = path.replaceAll('\\', '/');
    const isWindows = /^[A-Za-z]:/.test(root);
    const prefix = target.slice(0, root.length + 1);
    const isInside = isWindows ? prefix.toLowerCase() === `${root.toLowerCase()}/` : prefix === `${root}/`;
    return isInside ? target.slice(root.length + 1) : null;
  };
  const OPEN_FILE_WAIT_MS = 3000;
  const waitUntil = (check) =>
    new Promise((resolve) => {
      const deadline = Date.now() + OPEN_FILE_WAIT_MS;
      const poll = () => {
        if (check()) return resolve(true);
        if (Date.now() > deadline) return resolve(false);
        setTimeout(poll, 50);
      };
      poll();
    });
  app().openInFiles = async (path) => {
    const agentId = app().terminalState().shownAgentId;
    const dir = shellDirOf(agentId);
    if (!dir) return;
    const relative = relativeToProject({ dir, path });
    // 提示要顯示在面板裡，所以專案外的檔案也先打開檔案面板
    openDock({ agentId, id: 'files' });
    const isReady = await waitUntil(() => view.dir === dir && filesRef.tab?.hasDir());
    if (relative == null) return showToast(`這個檔案不在「${app().folderNameOf?.(dir) ?? dir}」的專案資料夾裡，檔案面板看不到它`);
    if (!isReady) return showToast('檔案面板還沒準備好，再點一次試試');
    await filesRef.tab.openFile(relative);
  };

  // 「在檔案樹中顯示」：左邊換成檔案樹，展開到這個檔案並選起來。目前在看檔案分頁就順便開它（檢視跟著樹走），否則不動檢視區
  const revealInFiles = async (path) => {
    const agentId = app().terminalState().shownAgentId;
    const dir = shellDirOf(agentId);
    if (!dir) return;
    const relative = relativeToProject({ dir, path });
    if (relative == null) return showToast(`這個檔案不在「${app().folderNameOf?.(dir) ?? dir}」的專案資料夾裡，檔案樹看不到它`);
    openDock({ agentId, id: 'files' });
    const isReady = await waitUntil(() => view.dir === dir && filesRef.tab?.hasDir());
    if (!isReady) return showToast('檔案面板還沒準備好，再點一次試試');
    await (activeTab()?.kind === 'file' ? filesRef.tab.openFile(relative) : filesRef.tab.revealFile(relative));
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    // 排版只在切換 agent、開關面板、資料回來（touch）、使用者操作時才變；保底間隔讓定時重讀 Git 狀態照常進行
    window.__paOnUiChange({ task: sync, pollMs: SYNC_MS, idleMs: SYNC_IDLE_MS });
  };

  // 同一個鍵 Ctrl+` 也是「切工作區」（page-view.js）：檔案、Git 開著時，滑鼠最後點在檔案／Git 面板、終端機、切換鈕上就切終端機；
  // 點在其他地方（工作區、辦公室…）才讓給工作區。從沒點過（__paLastClickIn 還沒載入或沒點過）當成在終端機這邊，維持以前的行為
  const TERMINAL_CLICK_AREA = `#${PANEL_ID}, #pa-pages-dock, .xterm, #${PILLS_ID}`;
  const isBackquoteForTerminal = () => {
    const agentId = app().terminalState().shownAgentId;
    if (browse.id || !openDocks.has(agentId)) return false;
    return window.__paLastClickIn?.(TERMINAL_CLICK_AREA) ?? true;
  };
  window.__paBackquoteForTerminal = isBackquoteForTerminal;
  window.__paToggleTerminal = toggleTerminal;
  // 指令面板的「只看 Claude」、示範影片腳本用：這個 session 有沒有開著檔案／Git 面板、把它收起來
  window.__paDock = {
    isOpen: () => openDocks.has(app().terminalState().shownAgentId),
    close: () => closeDock(app().terminalState().shownAgentId),
  };

  // Ctrl+`（Ctrl+~）：檔案、Git 模式下顯示／隱藏終端機。pixel-agents 自己也把這個鍵當成「切換終端機面板」，
  // 所以要在頁面載入的最前面就掛在 window 的 capture 階段（比它早），並用 stopImmediatePropagation 不讓它收到
  const onTerminalKey = (event) => {
    const isToggleKey = event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey && event.code === 'Backquote';
    if (!isToggleKey || !isBackquoteForTerminal()) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    toggleTerminal();
  };
  window.addEventListener('keydown', onTerminalKey, true);
  // 焦點在 iframe（檔案的 HTML 預覽）裡時按鍵不會傳到 window，git-files.js 把這個掛到 iframe 的 document 上
  window.__paOnTerminalKey = onTerminalKey;
  // PDF 檢視器裡的按鍵網頁收不到，由 Rust（terminal_key.rs）攔到後叫這裡
  window.__paPdfTerminalKey = () => {
    if (document.activeElement?.classList.contains('pa-files-pdf') && isBackquoteForTerminal()) toggleTerminal();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
