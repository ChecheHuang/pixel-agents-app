// Git 面板的「檔案」分頁（Rust 端見 src/files）：像 VS Code 的檔案總管，唯讀地瀏覽 agent 的整個工作資料夾。
// - 左邊檔案樹：資料夾點開才讀；.gitignore 忽略的東西不隱藏、用灰色；有 Git 變更的檔案與資料夾上色
//   （新增／未追蹤綠、修改黃、刪除紅），資料夾底下有變更時右邊加小圓點；依副檔名的彩色小圖示；上方搜尋框依檔名過濾
// - 右邊檢視：程式碼（行號＋語法上色，上色由 Rust 的 syntect 算好）、圖片、Markdown（原始碼｜預覽）、二進位檔
// - 鍵盤：↑↓ 移動、← 收合／回上層、→ 展開、Enter 開啟；右鍵複製路徑、在 VS Code 開啟
// 掛在 window.__paGitFiles.create(ctx)，由 git.js 建立並放進面板；這裡不直接碰 git.js 的狀態，需要的都從 ctx 拿。
(() => {
  const OPEN_DELAY_MS = 120;
  const SEARCH_DELAY_MS = 150;
  const INDENT_PX = 14;

  // 資料夾的顏色（跟 VS Code 的資料夾圖示一樣，依名字上色）；沒列到的用預設
  const FOLDER_COLORS = {
    src: '#4fc1a6', source: '#4fc1a6', lib: '#4fc1a6', app: '#4fc1a6',
    dist: '#e06c75', build: '#e06c75', out: '#e06c75', target: '#e06c75', 'dist-windows': '#e06c75',
    node_modules: '#8a9a5b', '.github': '#9aa5b1', '.vscode': '#4a9eff', docs: '#e5c07b', doc: '#e5c07b',
    test: '#c678dd', tests: '#c678dd', examples: '#56b6c2', plugin: '#c678dd', plugins: '#c678dd', scripts: '#98c379',
    icons: '#e5c07b', images: '#e5c07b', assets: '#e5c07b', capabilities: '#4a9eff', permissions: '#98c379', public: '#4a9eff',
  };
  const DEFAULT_FOLDER_COLOR = '#7f9bb5';

  // 副檔名／檔名 → 小圖示的文字與顏色
  const FILE_ICONS = {
    ts: ['TS', '#3178c6'], tsx: ['TX', '#3178c6'], js: ['JS', '#f1e05a', '#1e1e1e'], jsx: ['JX', '#f1e05a', '#1e1e1e'],
    mjs: ['JS', '#f1e05a', '#1e1e1e'], cjs: ['JS', '#f1e05a', '#1e1e1e'], json: ['{}', '#cbcb41', '#1e1e1e'],
    rs: ['RS', '#dea584', '#1e1e1e'], toml: ['TM', '#9c4221'], md: ['MD', '#519aba'], markdown: ['MD', '#519aba'],
    html: ['<>', '#e44d26'], htm: ['<>', '#e44d26'], css: ['#', '#42a5f5'], scss: ['#', '#cd6799'], vue: ['V', '#41b883'],
    py: ['PY', '#4b8bbe'], go: ['GO', '#00add8'], java: ['JV', '#cc3e44'], c: ['C', '#599eff'], cpp: ['C+', '#f34b7d'],
    h: ['H', '#a074c4'], sh: ['$', '#89e051', '#1e1e1e'], ps1: ['PS', '#3b6ea5'], yml: ['YM', '#cb171e'], yaml: ['YM', '#cb171e'],
    lock: ['LK', '#7f8c8d'], png: ['IM', '#a074c4'], jpg: ['IM', '#a074c4'], jpeg: ['IM', '#a074c4'], gif: ['IM', '#a074c4'],
    webp: ['IM', '#a074c4'], svg: ['SV', '#ffb13b', '#1e1e1e'], ico: ['IM', '#a074c4'], txt: ['TX', '#9aa5b1'],
    exe: ['EX', '#7f8c8d'], dll: ['DL', '#7f8c8d'], zip: ['ZP', '#c9a227', '#1e1e1e'], gitignore: ['GI', '#f05033'],
    env: ['EN', '#ecd53f', '#1e1e1e'], xml: ['XM', '#e37933'], sql: ['SQ', '#e38c00'],
  };
  const FILE_NAME_ICONS = {
    'package.json': ['NP', '#cb3837'], 'cargo.toml': ['CG', '#dea584', '#1e1e1e'], 'cargo.lock': ['CG', '#7f8c8d'],
    dockerfile: ['DK', '#2496ed'], makefile: ['MK', '#6d8086'], license: ['LI', '#d0b50e', '#1e1e1e'],
    '.gitignore': ['GI', '#f05033'], 'readme.md': ['MD', '#519aba'], 'tauri.conf.json': ['TA', '#ffc131', '#1e1e1e'],
  };
  const GENERIC_ICON = ['≡', '#8a8f98'];
  const extensionOf = (name) => (name.includes('.') ? name.slice(name.lastIndexOf('.') + 1).toLowerCase() : '');
  // 依檔名做出彩色小圖示；「變更」清單（git.js）也用，所以放在模組層級、由 element 建立函式帶進來
  const fileIconOf = ({ name, element }) => {
    const [label, background, foreground] = FILE_NAME_ICONS[name.toLowerCase()] ?? FILE_ICONS[extensionOf(name)] ?? GENERIC_ICON;
    const icon = element({ tag: 'span', className: 'pa-files-icon pa-files-file', text: label, attributes: { 'aria-hidden': 'true' } });
    icon.style.background = background;
    icon.style.color = foreground ?? '#ffffff';
    return icon;
  };

  // Git 狀態的強弱：資料夾底下有多個變更時取最強的顏色
  const STATUS_RANK = { conflict: 4, modified: 3, deleted: 2, added: 1 };

  const create = (ctx) => {
    const { invoke, element, showToast, copyToClipboard, openInEditor, openFileMenu, menu, splitPath, codePalette, tokenSpans } = ctx;

    const state = {
      agentId: null,
      dir: null,
      listings: new Map(),
      loading: new Set(),
      expanded: new Set(),
      selectedPath: null,
      file: null,
      fileSignature: null,
      filePalette: null,
      fileError: null,
      markdownMode: 'preview',
      query: '',
      results: null,
      isDirty: true,
      // 檢視（檔案內容）也要重畫；只有樹變的時候不必（見 touchTree）
      isViewerDirty: true,
      // 樹上的狀態標記上次是照哪一份 git 狀態畫的
      shownStatus: null,
      isStale: false,
      reveal: false,
      paletteMark: null,
      // 樹與檔案內容目前捲到哪（捲動時記下，見 trackScroll）；切到別的 agent 時跟著存起來
      treeScroll: 0,
      codeScroll: null,
      // 切回這個 agent 後還沒捲回去的位置（見 applyPendingScroll）
      pendingScroll: null,
    };
    // 切到別的 agent 時，把這個 agent 的檔案樹收在這裡（agentId → 展開的資料夾、選取、搜尋、捲動位置），切回來原樣還原。
    // 檔案內容不留（可能是幾千行上好色的程式碼），回來時重讀
    const parked = new Map();
    const parkedOf = ({ dir, listings, expanded, selectedPath, query, results, treeScroll, codeScroll, pendingScroll }) => ({
      dir,
      listings,
      expanded,
      selectedPath,
      query,
      results,
      // 還沒來得及捲回去就又切走：留著上次存的位置
      treeScroll: pendingScroll?.tree ?? treeScroll,
      codeScroll: pendingScroll?.code ?? codeScroll,
    });
    const timers = { open: null, search: null };
    const touch = () => {
      state.isDirty = true;
      state.isViewerDirty = true;
    };
    // 只有檔案樹要重畫。檢視可能是幾千行上好色的程式碼（十幾萬個節點），背景重讀資料夾時不要跟著重建
    const touchTree = () => {
      state.isDirty = true;
    };

    // ---- 格式 ----

    const formatSize = (bytes) => (bytes < 1024 ? `${bytes} B` : bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);
    const parentOf = (path) => (path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '');
    const joinPath = (folder, name) => (folder ? `${folder}/${name}` : name);

    // ---- Git 狀態：把 git status 的清單整理成「檔案 → 狀態」「資料夾 → 底下最強的狀態」 ----

    // 檢視的資料夾可能是 repo 的子資料夾：git 路徑要去掉它們之間的前綴
    const prefixOf = ({ root, dir }) => {
      const normalize = (path) => path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
      const [r, d] = [normalize(root ?? ''), normalize(dir ?? '')];
      return r && d.startsWith(`${r}/`) ? `${d.slice(r.length + 1)}/` : '';
    };
    // Git 面板選的是資料夾底下的另一個 repo（檢視區正在看的那個）：git 路徑前面要補上那個 repo 相對於資料夾的路徑
    const nestedOf = ({ root, dir }) => {
      const trim = (path) => (path ?? '').replace(/\\/g, '/').replace(/\/+$/, '');
      const [r, d] = [trim(root), trim(dir)];
      return d && r.toLowerCase().startsWith(`${d.toLowerCase()}/`) ? `${r.slice(d.length + 1)}/` : '';
    };
    const kindOf = ({ index, worktree }) =>
      index === 'U' || worktree === 'U' || (index === 'A' && worktree === 'A') || (index === 'D' && worktree === 'D')
        ? 'conflict'
        : index === 'D' || worktree === 'D'
          ? 'deleted'
          : index === '?' || index === 'A'
            ? 'added'
            : 'modified';
    const statusMaps = () => {
      const snapshot = ctx.snapshot();
      const prefix = prefixOf({ root: snapshot.status?.root, dir: snapshot.dir });
      const nested = nestedOf({ root: snapshot.status?.root, dir: snapshot.dir });
      const files = new Map();
      const folders = new Map();
      (snapshot.status?.changes ?? []).forEach((change) => {
        if (prefix && !change.path.toLowerCase().startsWith(prefix.toLowerCase())) return;
        const path = nested ? `${nested}${change.path}` : prefix ? change.path.slice(prefix.length) : change.path;
        const kind = kindOf(change);
        files.set(path, kind);
        for (let folder = parentOf(path); folder; folder = parentOf(folder)) {
          if ((STATUS_RANK[folders.get(folder)] ?? 0) < STATUS_RANK[kind]) folders.set(folder, kind);
        }
      });
      return { files, folders };
    };
    const STATUS_LETTERS = { conflict: '!', deleted: 'D', added: 'U', modified: 'M' };

    // 路徑是不是資料夾（從已載入的清單看）；還沒載入的當檔案
    const isFolder = (path) => {
      const entry = state.listings.get(parentOf(path))?.entries.find((candidate) => candidate.name === splitPath(path).name);
      return Boolean(entry?.isDir);
    };

    // ---- 資料載入 ----

    const loadDir = async (path) => {
      const { agentId, dir } = state;
      if (state.loading.has(path) || !dir) return;
      state.loading.add(path);
      touchTree();
      try {
        const result = await invoke('files_list', { dir, path });
        if (state.agentId !== agentId) return;
        state.listings.set(path, result);
      } catch (error) {
        if (state.agentId === agentId) state.listings.set(path, { entries: [], truncated: false, error: String(error) });
      } finally {
        state.loading.delete(path);
        touchTree();
        ctx.requestRender();
      }
    };

    // 檔案內容；sameFile 時帶上次的簽章，檔案沒動 Rust 就只回 unchanged
    const loadFile = async (path) => {
      const { agentId, dir } = state;
      // 同一個檔案、同一套配色才帶簽章：檔案沒動 Rust 就只回 unchanged
      const palette = codePalette();
      const isSameFile = state.file?.path === path && state.filePalette === palette;
      try {
        const file = await invoke('files_read', { dir, path, palette, known: isSameFile ? state.fileSignature : null });
        if (state.agentId !== agentId || state.selectedPath !== path) return;
        if (file.unchanged) return;
        Object.assign(state, { file: { ...file, path }, fileSignature: file.signature, filePalette: palette, fileError: null });
        if (file.highlightPending) highlightFile({ path, signature: file.signature, palette });
      } catch (error) {
        if (state.agentId !== agentId || state.selectedPath !== path) return;
        Object.assign(state, { file: null, fileSignature: null, fileError: String(error) });
      }
      touch();
      ctx.requestRender();
    };

    // 大檔案 files_read 先回沒上色的內容讓畫面馬上出來，這裡再補上顏色。
    // 等的期間換了檔案、配色或檔案被改過就不套用（被改過的會由檔案監看重新讀）
    const highlightFile = async ({ path, signature, palette }) => {
      const { agentId, dir } = state;
      const isStillShown = () => state.agentId === agentId && state.file?.path === path && state.fileSignature === signature && state.filePalette === palette;
      try {
        const result = await invoke('files_highlight', { dir, path, palette, signature });
        if (result.stale || !isStillShown()) return;
        state.file = { ...state.file, lines: result.lines, highlightPending: false };
      } catch (error) {
        // 上色失敗不影響閱讀：維持沒顏色的內容，只提示一下
        if (isStillShown()) showToast(`語法上色失敗：${String(error)}`);
        return;
      }
      touch();
      ctx.requestRender();
    };

    // ---- 選取、開啟 ----

    // 載入要顯示的檔案（不通知 git.js 開分頁）。fromKeyboard：連續按方向鍵時稍等一下再讀，免得每經過一個檔案都讀一次
    const showPath = ({ path, isDir, fromKeyboard = false }) => {
      state.selectedPath = path;
      touch();
      ctx.requestRender();
      if (isDir) return;
      clearTimeout(timers.open);
      state.file = null;
      state.fileError = null;
      const open = () => loadFile(path);
      if (fromKeyboard) timers.open = setTimeout(open, OPEN_DELAY_MS);
      else open();
    };

    // 在樹裡選一個項目：檔案就請 git.js 開成分頁（isPinned：雙擊或 Enter 開成固定分頁，否則是會被取代的預覽分頁）
    const select = ({ path, isDir, fromKeyboard = false, isPinned = false }) => {
      showPath({ path, isDir, fromKeyboard });
      if (!isDir) ctx.onFileOpened({ path, isPinned });
    };

    const toggleDir = (path) => {
      if (!state.expanded.delete(path)) {
        state.expanded.add(path);
        if (!state.listings.has(path)) loadDir(path);
      }
      touch();
      ctx.requestRender();
    };

    // 展開某個檔案的所有上層資料夾（從搜尋結果開啟、或外部要求顯示某個檔案時用）
    const revealPath = async (path) => {
      const folders = path.split('/').slice(0, -1).map((_, index, parts) => parts.slice(0, index + 1).join('/'));
      folders.forEach((folder) => state.expanded.add(folder));
      await Promise.all(folders.filter((folder) => !state.listings.has(folder)).map(loadDir));
      state.reveal = true;
      touch();
      ctx.requestRender();
    };

    const openFromSearch = async (path) => {
      state.query = '';
      state.results = null;
      searchInput.value = '';
      await revealPath(path);
      select({ path, isDir: false });
    };

    // ---- 刪除 ----

    // 移到資源回收筒（Rust 端不會永久刪除）；先跳確認。刪完把底下的展開、選取狀態清掉，再重讀
    const deleteEntry = async ({ path, isDir }) => {
      const { agentId, dir } = state;
      const { name } = splitPath(path);
      const isConfirmed = await window.__paUi.confirm({
        title: `把${isDir ? '資料夾' : '檔案'}「${name}」移到資源回收筒？`,
        lines: [path],
        warning: isDir ? '會連同資料夾裡面所有內容一起移走。' : '',
        okText: '移到資源回收筒',
      });
      if (!isConfirmed || state.agentId !== agentId) return;
      try {
        await invoke('files_delete', { dir, path });
      } catch (error) {
        showToast(`刪除失敗：${String(error)}`);
        return;
      }
      if (state.agentId !== agentId) return;
      const isInside = (candidate) => candidate === path || candidate.startsWith(`${path}/`);
      [...state.listings.keys()].filter(isInside).forEach((key) => state.listings.delete(key));
      [...state.expanded].filter(isInside).forEach((key) => state.expanded.delete(key));
      if (state.selectedPath && isInside(state.selectedPath)) Object.assign(state, { selectedPath: null, file: null, fileSignature: null, fileError: null });
      showToast(`已移到資源回收筒：${name}`);
      touch();
      ctx.requestRender();
      refresh();
    };

    // ---- 搜尋 ----

    const runSearch = async (query) => {
      const { agentId, dir } = state;
      try {
        const results = await invoke('files_search', { dir, query });
        if (state.agentId !== agentId || state.query !== query) return;
        state.results = results;
      } catch (error) {
        if (state.agentId !== agentId || state.query !== query) return;
        state.results = [];
        showToast(`搜尋失敗：${window.__paUi.friendlyError(error)}`);
      }
      touch();
      ctx.requestRender();
    };

    const onSearchInput = (value) => {
      state.query = value.trim();
      clearTimeout(timers.search);
      if (!state.query) {
        state.results = null;
        touch();
        return ctx.requestRender();
      }
      timers.search = setTimeout(() => runSearch(state.query), SEARCH_DELAY_MS);
    };

    // ---- 圖示 ----

    const folderIcon = ({ name, isOpen }) => {
      const color = FOLDER_COLORS[name.toLowerCase()] ?? DEFAULT_FOLDER_COLOR;
      const icon = element({ tag: 'span', className: 'pa-files-icon pa-files-folder', attributes: { 'aria-hidden': 'true' } });
      icon.style.setProperty('--pa-icon-color', color);
      icon.dataset.open = String(isOpen);
      return icon;
    };
    const fileIcon = (name) => fileIconOf({ name, element });

    // ---- 檔案樹 ----

    // 目前畫面上的每一列：{ type: 'node' | 'loading' | 'result', path, name, depth, isDir, isIgnored, isOpen }
    const visibleRows = () => {
      if (state.results) {
        return state.results.map((path) => ({ type: 'result', path, name: splitPath(path).name, dir: splitPath(path).dir, isDir: false, depth: 0 }));
      }
      const walk = (folder, depth) => {
        const listing = state.listings.get(folder);
        if (!listing) return [{ type: 'loading', depth, path: `${folder}/…` }];
        return listing.entries.flatMap((entry) => {
          const path = joinPath(folder, entry.name);
          const isOpen = entry.isDir && state.expanded.has(path);
          return [
            { type: 'node', path, name: entry.name, depth, isDir: entry.isDir, isIgnored: entry.isIgnored, isOpen },
            ...(isOpen ? walk(path, depth + 1) : []),
          ];
        });
      };
      return walk('', 0);
    };

    const renderRow = ({ row, statuses }) => {
      if (row.type === 'loading') {
        const loading = element({ tag: 'div', className: 'pa-files-row pa-files-loading', text: '讀取中…' });
        loading.style.paddingLeft = `${8 + row.depth * INDENT_PX + 20}px`;
        return loading;
      }
      const kind = row.isDir ? statuses.folders.get(row.path) : statuses.files.get(row.path);
      const el = element({
        tag: 'div',
        className: 'pa-files-row',
        attributes: { role: 'option', title: row.path, 'aria-selected': String(state.selectedPath === row.path) },
      });
      el.dataset.ignored = String(Boolean(row.isIgnored));
      if (kind) el.dataset.status = kind;
      el.style.paddingLeft = `${8 + row.depth * INDENT_PX}px`;
      const chevron = element({ tag: 'span', className: 'pa-files-chevron', text: row.isDir ? (row.isOpen ? '▾' : '▸') : '' });
      el.append(chevron, row.isDir ? folderIcon({ name: row.name, isOpen: row.isOpen }) : fileIcon(row.name), element({ tag: 'span', className: 'pa-files-name', text: row.name }));
      if (row.type === 'result') el.append(element({ tag: 'span', className: 'pa-files-dir', text: row.dir }));
      // 右邊：檔案顯示狀態字母，資料夾（底下有變更）顯示小圓點
      el.append(element({ tag: 'span', className: 'pa-files-spacer' }));
      if (kind) el.append(element({ tag: 'span', className: row.isDir ? 'pa-files-dot' : 'pa-files-letter', text: row.isDir ? '' : STATUS_LETTERS[kind] }));
      el.addEventListener('click', () => {
        if (row.type === 'result') return openFromSearch(row.path);
        if (row.isDir) {
          state.selectedPath = row.path;
          return toggleDir(row.path);
        }
        select({ path: row.path, isDir: false });
      });
      if (!row.isDir && row.type !== 'result') el.addEventListener('dblclick', () => ctx.onFileOpened({ path: row.path, isPinned: true }));
      // 拉到終端機放開，貼上路徑（資料夾也可以）
      ctx.attachDrag?.(el, () => ({ relative: row.path, absolute: `${state.dir.replace(/\\/g, '/')}/${row.path}` }));
      el.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        state.selectedPath = row.path;
        touch();
        ctx.requestRender();
        openFileMenu({
          event,
          path: row.path,
          isMissing: false,
          extra: [
            { label: '在資料夾中顯示', onClick: () => invoke('files_reveal', { dir: state.dir, path: row.path }).catch((error) => showToast(`無法開啟資料夾：${error}`)) },
            ...(row.isDir ? [{ label: row.isOpen ? '收合' : '展開', onClick: () => toggleDir(row.path) }, 'separator'] : ['separator']),
            { label: '刪除…', onClick: () => deleteEntry({ path: row.path, isDir: row.isDir }) },
          ],
        });
      });
      return el;
    };

    // ---- 檢視 ----

    const renderCode = (file) => {
      const code = element({ tag: 'div', className: 'pa-files-code' });
      const fragment = document.createDocumentFragment();
      file.lines.forEach((tokens, index) => {
        const line = element({ tag: 'div', className: 'pa-files-line' });
        const text = element({ tag: 'span', className: 'pa-files-text' });
        text.append(...tokenSpans(tokens));
        if (tokens.length === 0 || (tokens.length === 1 && tokens[0][0] === '')) text.textContent = ' ';
        line.append(element({ tag: 'span', className: 'pa-files-no', text: String(index + 1) }), text);
        fragment.append(line);
      });
      code.append(fragment);
      return code;
    };

    // ---- Markdown 預覽 ----

    // 目錄只列到第幾層標題；標題少於幾個就不顯示目錄
    const TOC_MAX_LEVEL = 3;
    const MIN_TOC_HEADINGS = 2;
    const TOC_HEADING_SELECTOR = Array.from({ length: TOC_MAX_LEVEL }, (_, index) => `h${index + 1}[id]`).join(', ');
    // Rust 端替標題加的 id 前綴（markdown.rs 的 HEADING_ID_PREFIX）
    const HEADING_ID_PREFIX = /^md-/;

    // 網址編碼壞掉（例如 #%zz）時直接用原字串，不讓點一下連結就丟例外
    const decodedOrSame = (text) => {
      try {
        return decodeURIComponent(text);
      } catch {
        return text;
      }
    };

    const scrollToAnchor = ({ article, anchor }) => {
      const wanted = decodedOrSame(anchor).toLowerCase();
      const target = [...article.querySelectorAll('[id]')].find((el) => el.id.replace(HEADING_ID_PREFIX, '').toLowerCase() === wanted);
      target?.scrollIntoView({ block: 'start' });
    };

    // Rust 端已把相對連結改成「相對於專案根目錄的路徑」、危險連結去掉，所以這裡只會遇到三種：頁內錨點、網址、專案內的檔案
    const openMarkdownLink = ({ article, href }) => {
      if (href.startsWith('#')) return scrollToAnchor({ article, anchor: href.slice(1) });
      if (/^https?:\/\//i.test(href)) {
        const openInBrowser = window.__paShare?.openInBrowser;
        if (!openInBrowser) return showToast('內建瀏覽器還沒準備好');
        return openInBrowser(href).catch((error) => showToast(`內建瀏覽器開不了網址：${String(error)}`));
      }
      if (/^mailto:/i.test(href)) return showToast(`信件連結不會在這裡開啟：${href}`);
      return openFromSearch(decodedOrSame(href));
    };

    // 每個程式碼區塊右上角放複製鈕（語言標籤是 CSS 從 data-lang 畫的；滑鼠移上去時複製鈕取代標籤）
    const addCopyButtons = (article) => {
      article.querySelectorAll('.pa-md-code').forEach((block) => {
        const button = element({ tag: 'button', className: 'pa-md-copy', text: '複製', attributes: { type: 'button', title: '複製這段程式碼' } });
        button.addEventListener('click', () => copyToClipboard({ text: block.querySelector('pre').textContent, label: '程式碼' }));
        block.prepend(button);
      });
    };

    // ```mermaid 區塊畫成圖。函式庫 3 MB 多，第一次遇到 mermaid 區塊才向 Rust 要（載入失敗會清掉快取，下次再試）；
    // mermaid 同時只能畫一張，所以全部排成一條佇列。主題換了會整份重讀（見 paletteMark），所以每次畫之前依當下的淺色／深色設定即可
    let mermaidLoading = null;
    let mermaidQueue = Promise.resolve();
    let mermaidCounter = 0;
    const loadMermaid = () => {
      mermaidLoading ??= invoke('files_mermaid_source')
        .then((source) => {
          const script = document.createElement('script');
          script.textContent = source;
          document.head.append(script);
          script.remove();
          if (!window.mermaid) throw new Error('mermaid 沒有載入');
          return window.mermaid;
        })
        .catch((error) => {
          mermaidLoading = null;
          throw error;
        });
      return mermaidLoading;
    };
    // 圖 → PNG bytes：用畫面上的尺寸、放大 2 倍；底色照主題補上（透明底貼到別處會看不見字）
    const MERMAID_PNG_SCALE = 2;
    const mermaidPng = async ({ svg, isLight }) => {
      const { width, height } = svg.getBoundingClientRect();
      const copy = svg.cloneNode(true);
      copy.setAttribute('width', width);
      copy.setAttribute('height', height);
      copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
      const image = new Image();
      image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(copy))}`;
      await image.decode();
      const canvas = document.createElement('canvas');
      canvas.width = Math.ceil(width * MERMAID_PNG_SCALE);
      canvas.height = Math.ceil(height * MERMAID_PNG_SCALE);
      const context = canvas.getContext('2d');
      context.fillStyle = isLight ? '#ffffff' : '#1e1e2e';
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
      if (!blob) throw new Error('轉不成圖片');
      return new Uint8Array(await blob.arrayBuffer());
    };
    const copyMermaidImage = async ({ diagram, isLight }) => {
      try {
        // 用原生剪貼簿（跟頁面面板的「複製成圖片」同一個指令），不受網頁焦點限制
        await invoke('copy_image_to_clipboard', await mermaidPng({ svg: diagram.querySelector('svg'), isLight }));
        showToast('已複製圖片');
      } catch (error) {
        showToast(`複製圖片失敗：${error?.message ?? error}`);
      }
    };
    const drawMermaid = async ({ block, source }) => {
      try {
        const mermaid = await loadMermaid();
        // 檢視已經換成別份檔案就不用畫了
        if (!block.isConnected) return;
        const isLight = document.documentElement.dataset.paLight === 'true';
        mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: isLight ? 'default' : 'dark' });
        mermaidCounter += 1;
        const { svg } = await mermaid.render(`pa-mermaid-${mermaidCounter}`, source);
        if (!block.isConnected) return;
        const diagram = element({ tag: 'div', className: 'pa-md-mermaid' });
        // svg 是 mermaid 在 strict 模式下產出的（標籤已用 DOMPurify 清過）
        diagram.innerHTML = svg;
        const toolbar = element({ tag: 'div', className: 'pa-md-mermaid-tools' });
        const copyImage = element({ tag: 'button', className: 'pa-md-copy', text: '複製圖片', attributes: { type: 'button', title: '把這張圖複製成圖片' } });
        copyImage.addEventListener('click', () => copyMermaidImage({ diagram, isLight }));
        const copySource = element({ tag: 'button', className: 'pa-md-copy', text: '複製原始碼', attributes: { type: 'button', title: '複製 mermaid 原始碼' } });
        copySource.addEventListener('click', () => copyToClipboard({ text: source, label: 'mermaid 原始碼' }));
        toolbar.append(copyImage, copySource);
        diagram.prepend(toolbar);
        block.querySelector('pre').hidden = true;
        block.classList.add('pa-has-diagram');
        block.append(diagram);
      } catch (error) {
        // 解析失敗：保留原始文字，補上錯誤訊息；mermaid 失敗時會在 body 留下暫存節點，順手清掉
        document.getElementById(`dpa-mermaid-${mermaidCounter}`)?.remove();
        if (block.isConnected) block.append(element({ tag: 'div', className: 'pa-md-mermaid-error', text: `mermaid 畫不出來：${error?.message ?? error}` }));
      }
    };
    const renderMermaidBlocks = (article) => {
      article.querySelectorAll('.pa-md-code[data-lang="mermaid"]').forEach((block) => {
        const source = block.querySelector('pre').textContent;
        mermaidQueue = mermaidQueue.then(() => drawMermaid({ block, source }));
      });
    };

    // 右側目錄：列出標題，點了捲到該處。標題不到 MIN_TOC_HEADINGS 個回 null；視窗太窄時由 CSS 藏起來（不佔內文的寬度）
    const buildToc = (article) => {
      const headings = [...article.querySelectorAll(TOC_HEADING_SELECTOR)];
      if (headings.length < MIN_TOC_HEADINGS) return null;
      const toc = element({ tag: 'nav', className: 'pa-md-toc', attributes: { 'aria-label': '目錄' } });
      toc.append(element({ tag: 'div', className: 'pa-md-toc-title', text: '目錄' }));
      headings.forEach((heading) => {
        const item = element({ tag: 'button', className: 'pa-md-toc-item', text: heading.textContent, attributes: { type: 'button', title: heading.textContent } });
        item.style.setProperty('--level', heading.tagName.slice(1));
        item.addEventListener('click', () => heading.scrollIntoView({ block: 'start' }));
        toc.append(item);
      });
      return toc;
    };

    // Markdown 與 Word（.docx）共用：兩者的 html 都是 Rust 端轉好的；Word 維持原樣（連結不跳轉、沒有目錄與複製鈕）
    const renderMarkdown = (file) => {
      const isDocx = file.kind === 'docx';
      const article = element({ tag: 'article', className: isDocx ? 'pa-files-markdown pa-files-docx' : 'pa-files-markdown' });
      // html 是 Rust 端清理過的（原始 HTML 已跳脫、危險連結已去掉），所以可以放進頁面
      article.innerHTML = file.html;
      article.addEventListener('click', (event) => {
        const link = event.target instanceof Element ? event.target.closest('a') : null;
        if (!link) return;
        event.preventDefault();
        const href = link.getAttribute('href') ?? '';
        if (isDocx) return showToast(`連結不會在這裡開啟：${href}`);
        openMarkdownLink({ article, href });
      });
      if (isDocx) return article;
      addCopyButtons(article);
      renderMermaidBlocks(article);
      const layout = element({ tag: 'div', className: 'pa-md-layout' });
      layout.append(article);
      const toc = buildToc(article);
      if (toc) layout.append(toc);
      return layout;
    };

    // HTML 檔：直接顯示成網頁的樣子。iframe 只開 allow-same-origin、沒開 allow-scripts，檔案裡的 script 不會執行（唯讀檢視，不跑別人的程式）；
    // 相對路徑的圖片、樣式表讀不到（srcdoc 沒有檔案位置），只顯示檔案本身的內容。檔案一改（重讀發現簽章變了）就即時重畫
    const isHtmlFile = (file) => file.kind === 'text' && /\.x?html?$/i.test(file.path);
    const sourceOf = (file) => file.lines.map((tokens) => tokens.map(([content]) => content).join('')).join('\n');
    const renderHtmlPreview = (file) => {
      const html = sourceOf(file);
      const kept = [...viewer.querySelectorAll('.pa-files-htmlframe')].find((frame) => frame.title === file.path && frame.srcdoc === html);
      if (kept) return kept;
      const scroll = state.htmlScroll?.path === file.path ? state.htmlScroll : null;
      const frame = element({ tag: 'iframe', className: 'pa-files-htmlframe', attributes: { sandbox: 'allow-same-origin', title: file.path } });
      frame.addEventListener('load', () => {
        // 每次載入都是新的 document（重新插入 iframe 也會重載），Ctrl+` 要重掛
        frame.contentDocument?.addEventListener('keydown', window.__paOnTerminalKey, true);
        // 重畫後回到原本捲動的位置
        if (scroll) frame.contentWindow?.scrollTo(scroll.x, scroll.y);
      });
      frame.srcdoc = html;
      return frame;
    };

    // Excel：上方是工作表分頁（只有一張就不顯示），下面是 Rust 轉好的表格（html 已清理過）。其他張工作表切換時才向 Rust 要
    const selectSheet = async (index) => {
      const { agentId, dir, file } = state;
      if (!file || file.sheetIndex === index) return;
      try {
        const sheet = await invoke('files_sheet', { dir, path: file.path, index });
        if (state.agentId !== agentId || state.file?.path !== file.path) return;
        state.file = { ...state.file, ...sheet, sheetIndex: index };
      } catch (error) {
        showToast(`讀取工作表失敗：${String(error)}`);
        return;
      }
      touch();
      ctx.requestRender();
    };
    const renderSheet = (file) => {
      const parts = [];
      if (file.sheets.length > 1) {
        const tabs = element({ tag: 'div', className: 'pa-files-sheets' });
        file.sheets.forEach((sheetName, index) => {
          const button = element({ tag: 'button', className: 'pa-git-link', text: sheetName, attributes: { type: 'button', 'aria-pressed': String(index === file.sheetIndex) } });
          button.addEventListener('click', () => selectSheet(index));
          tabs.append(button);
        });
        parts.push(tabs);
      }
      if (file.isTruncated) parts.push(notice(`這張工作表有 ${file.rowCount} 列 × ${file.columnCount} 欄，只顯示前 ${file.maxRows} 列、${file.maxColumns} 欄。完整內容請用 Excel 開啟。`));
      if (!file.html) return [...parts, notice('這張工作表是空的')];
      const sheet = element({ tag: 'div', className: 'pa-files-sheet' });
      sheet.innerHTML = file.html;
      return [...parts, sheet];
    };

    const notice = (text) => element({ tag: 'div', className: 'pa-files-notice', text });

    const renderViewer = (viewer) => {
      const head = viewer.querySelector('.pa-files-head');
      const body = viewer.querySelector('.pa-files-body');
      const { file } = state;
      // 畫完不是程式碼（圖片、預覽、沒開檔案）：IDE 提示收起來（下面有好幾個提早 return，畫完再看）
      queueMicrotask(() => {
        if (!viewer.querySelector('.pa-files-code')) showIdeHint(null);
      });
      // 記下 HTML 預覽捲到哪裡，重畫後接回去
      const oldFrame = body.querySelector('.pa-files-htmlframe');
      if (oldFrame?.contentWindow) state.htmlScroll = { path: oldFrame.title, x: oldFrame.contentWindow.scrollX, y: oldFrame.contentWindow.scrollY };
      if (state.fileError) {
        head.hidden = true;
        return body.replaceChildren(element({ tag: 'div', className: 'pa-git-error', text: state.fileError }));
      }
      if (!state.selectedPath || (state.selectedPath && isFolder(state.selectedPath))) {
        head.hidden = true;
        return body.replaceChildren(element({ tag: 'div', className: 'pa-git-empty', text: '左邊選一個檔案，就會顯示它的內容（唯讀）' }));
      }
      if (!file) {
        head.hidden = true;
        return body.replaceChildren(ctx.loadingBlock('讀取中…'));
      }
      head.hidden = false;
      const { name, dir } = splitPath(file.path);
      const meta = [file.kind === 'text' ? `${file.language} · ${file.lineCount} 行` : file.kind === 'image' ? '圖片' : file.kind === 'pdf' ? (file.viaOffice ? 'Office 文件（轉成 PDF 顯示）' : 'PDF') : file.kind === 'docx' ? 'Word 文件' : file.kind === 'xlsx' ? `Excel · ${file.sheets.length} 張工作表` : '二進位檔', formatSize(file.size)].join(' · ');
      const hasPreview = file.kind === 'text' && (file.html || isHtmlFile(file));
      const toggle = element({ tag: 'span', className: 'pa-files-toggle' });
      if (hasPreview) {
        ['preview', 'source'].forEach((mode) => {
          const button = element({ tag: 'button', className: 'pa-git-link', text: mode === 'preview' ? '預覽' : '原始碼', attributes: { type: 'button', 'aria-pressed': String(state.markdownMode === mode) } });
          button.addEventListener('click', () => {
            state.markdownMode = mode;
            touch();
            ctx.requestRender();
          });
          toggle.append(button);
        });
      }
      const open = element({ tag: 'button', className: 'pa-git-link', text: '在 VS Code 開啟', attributes: { type: 'button' } });
      open.addEventListener('click', () => openInEditor({ path: file.path, editor: 'vscode' }));
      head.replaceChildren(
        element({ tag: 'span', className: 'pa-git-name', text: name, attributes: { title: file.path } }),
        element({ tag: 'span', className: 'pa-git-dir', text: dir }),
        element({ tag: 'span', className: 'pa-git-meta', text: meta }),
        toggle,
        open,
      );
      if (file.kind === 'image') {
        const image = element({ tag: 'img', className: 'pa-files-image', attributes: { alt: name, src: `data:${file.mime};base64,${file.data}` } });
        const box = element({ tag: 'div', className: 'pa-files-imagebox' });
        box.append(image);
        return body.replaceChildren(box);
      }
      // PDF 交給 WebView2 內建的檢視器（翻頁、縮放、搜尋），檔案由 pa-pdf 協定提供（files/pdf.rs）
      if (file.kind === 'pdf') {
        const base = /Windows/.test(navigator.userAgent) ? 'http://pa-pdf.localhost' : 'pa-pdf://localhost';
        return body.replaceChildren(element({ tag: 'iframe', className: 'pa-files-pdf', attributes: { src: `${base}/${file.token}.pdf`, title: name } }));
      }
      if (file.kind === 'docx') return body.replaceChildren(renderMarkdown(file));
      if (file.kind === 'xlsx') return body.replaceChildren(...renderSheet(file));
      if (file.kind === 'binary') {
        return body.replaceChildren(notice(`${file.note ?? '二進位檔，無法顯示內容'}（${file.extension ? `.${file.extension} ` : ''}${formatSize(file.size)}）。可以用上方的「在 VS Code 開啟」。`));
      }
      const parts = [];
      if (file.truncated) parts.push(notice(`檔案很大（${formatSize(file.size)}），只顯示前 1 MB。`));
      const isPreview = hasPreview && state.markdownMode === 'preview';
      parts.push(isPreview ? (isHtmlFile(file) ? renderHtmlPreview(file) : renderMarkdown(file)) : renderCode(file));
      body.replaceChildren(...parts);
      // 打開了程式碼：讓 Claude 知道在看哪個檔案（還沒選取就是游標在第一行）
      if (!isPreview) scheduleSelectionReport();
    };

    // ---- 讓下面的 Claude 知道選了哪幾行（Rust 端見 ide.rs，像 VS Code 的「⧉ 已選 N 行」）----

    const SELECTION_REPORT_MS = 250;
    const selectionReport = { timer: null, key: null };

    // DOM 裡的位置 → { line, character }（都從 0 起算）：行是第幾個 .pa-files-line，字元是在那行文字前面有幾個字
    const positionOf = ({ code, node, offset, sourceLines }) => {
      const lineEl = (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.closest('.pa-files-line');
      if (!lineEl || !code.contains(lineEl)) return null;
      const line = Number(lineEl.querySelector('.pa-files-no').textContent) - 1;
      const text = lineEl.querySelector('.pa-files-text');
      // 點在行號上（行號不能選）當作那行開頭
      if (!text.contains(node)) return { line, character: 0 };
      const range = document.createRange();
      range.setStart(text, 0);
      range.setEnd(node, offset);
      // 空行顯示成一個空白，不能算進字數
      return { line, character: Math.min(range.toString().length, sourceLines[line]?.length ?? 0) };
    };

    // 選取範圍的原文：從 Rust 給的內容切，不從畫面抓（畫面上的行號、空行的佔位空白不算）
    const textBetween = ({ sourceLines, start, end }) =>
      sourceLines
        .slice(start.line, end.line + 1)
        .map((line, index) => {
          const from = index === 0 ? start.character : 0;
          const to = start.line + index === end.line ? end.character : line.length;
          return line.slice(from, to);
        })
        .join('\n');

    // Windows 的工作資料夾給的是 C:\... 或 C:/...：Claude 要跟它自己一樣的路徑格式
    const absolutePathOf = (path) => {
      const root = state.dir.replace(/[\\/]+$/, '');
      const joined = `${root}/${path}`;
      return /^[A-Za-z]:/.test(root) ? joined.replaceAll('/', '\\') : joined;
    };

    // ---- Claude 看不到選取時，在檢視上方說原因（Rust 端 ide_status）----

    const IDE_STATUS_MS = 3000;
    const IDE_HINTS = {
      missing: '💡 這個 agent 還沒連到工坊，在這裡選的程式碼 Claude 看不到。剛開的等幾秒；之前就開著的要重開 agent。',
      ambiguous: '💡 這個資料夾開了好幾個 agent：先跟這個 Claude 說一句話，選取才知道要送給誰。',
    };
    const ideStatus = { lastAt: 0, isRunning: false, dismissed: new Set() };
    const ideHint = element({ tag: 'div', className: 'pa-files-ide-hint', attributes: { hidden: '' } });
    const ideHintText = element({ tag: 'span' });
    const ideHintClose = element({ tag: 'button', className: 'pa-git-link', text: '✕', attributes: { type: 'button', title: '這個 agent 不再提示', 'aria-label': '關閉提示' } });
    ideHint.append(ideHintText, ideHintClose);
    ideHintClose.addEventListener('click', () => {
      ideStatus.dismissed.add(state.agentId);
      ideHint.hidden = true;
    });
    const showIdeHint = (status) => {
      const text = ideStatus.dismissed.has(state.agentId) ? null : IDE_HINTS[status];
      if (ideHintText.textContent !== (text ?? '')) ideHintText.textContent = text ?? '';
      if (ideHint.hidden !== !text) ideHint.hidden = !text;
    };
    // 節流＋同時只查一次；外部 agent（VS Code 開的）本來就連不到，不提示
    const checkIdeStatus = ({ session }) => {
      const now = Date.now();
      if (ideStatus.isRunning || now - ideStatus.lastAt < IDE_STATUS_MS) return;
      if (window.__pixelAgentsApp.isExternalAgent?.(state.agentId)) return showIdeHint(null);
      ideStatus.isRunning = true;
      ideStatus.lastAt = now;
      invoke('ide_status', { session, dir: state.dir })
        .then(showIdeHint, () => showIdeHint(null))
        .finally(() => {
          ideStatus.isRunning = false;
        });
    };

    // ---- Blame：游標所在那一行的最後尾，淡淡顯示誰、多久前、哪個 commit 改的（像 VS Code／GitLens）----

    // 一個檔案（含它目前的內容簽章）只問一次；問不到（沒追蹤、不是 git 專案）也記住，不重試
    const blame = { key: null, data: null, isLoading: false, isFailed: false };
    // 點到哪一行就框起來（像 VS Code 的目前行），blame 接在那行最後
    const showBlame = ({ code, range }) => {
      const lineEl = range && code.contains(range.startContainer) ? (range.startContainer.nodeType === Node.ELEMENT_NODE ? range.startContainer : range.startContainer.parentElement)?.closest('.pa-files-line') : null;
      const current = code.querySelector('.pa-files-line.is-current');
      // 選取移到別處（終端機、清單）時框留著，才看得出剛剛點在哪
      if (lineEl && current !== lineEl) {
        current?.classList.remove('is-current');
        lineEl?.classList.add('is-current');
      }
      const old = code.querySelector('.pa-files-blame');
      if (old && old.parentElement !== lineEl) old.remove();
      if (!lineEl || !state.file || old?.parentElement === lineEl) return;
      const key = `${state.dir}|${state.file.path}|${state.fileSignature}`;
      if (blame.key !== key) Object.assign(blame, { key, data: null, isLoading: false, isFailed: false });
      if (blame.isFailed) return;
      if (!blame.data) {
        if (blame.isLoading) return;
        blame.isLoading = true;
        invoke('git_blame', { dir: state.dir, path: state.file.path })
          .then((data) => {
            if (blame.key === key) blame.data = data;
          })
          .catch(() => {
            if (blame.key === key) blame.isFailed = true;
          })
          .finally(() => {
            if (blame.key !== key) return;
            blame.isLoading = false;
            scheduleSelectionReport();
          });
        return;
      }
      const index = Number(lineEl.querySelector('.pa-files-no')?.textContent) - 1;
      const entry = blame.data.commits[blame.data.lines[index]];
      if (!entry) return;
      const { text, title } = window.__paGitCalc.blameLabel({ entry, now: Math.floor(Date.now() / 1000) });
      lineEl.append(element({ tag: 'span', className: 'pa-files-blame', text, attributes: { title } }));
    };

    const reportSelection = () => {
      selectionReport.timer = null;
      const code = viewer.querySelector('.pa-files-code');
      const { file } = state;
      if (code) {
        const current = document.getSelection();
        showBlame({ code, range: current?.rangeCount ? current.getRangeAt(0) : null });
      }
      // 對話 ID：新開的 agent 第一次對話前還沒有，Rust 會改用工作資料夾找
      const session = window.__pixelAgentsApp.sessionOf?.(state.agentId) ?? null;
      // 瀏覽模式（agentId 不是數字）沒有對應的 Claude：不回報選取，免得送給同資料夾的別人
      if (typeof state.agentId !== 'number' || !code || !file?.lines || !state.dir || !code.isConnected) return showIdeHint(null);
      checkIdeStatus({ session });
      const sourceLines = file.lines.map((tokens) => tokens.map(([content]) => content).join(''));
      const selection = document.getSelection();
      const range = selection?.rangeCount ? selection.getRangeAt(0) : null;
      const isInCode = range && code.contains(range.startContainer) && code.contains(range.endContainer);
      // 選取在別的地方（終端機、清單）：Claude 那邊維持上一次的；但換了檔案要至少告訴它在看哪個檔案
      const start = isInCode ? positionOf({ code, node: range.startContainer, offset: range.startOffset, sourceLines }) : { line: 0, character: 0 };
      const end = isInCode ? positionOf({ code, node: range.endContainer, offset: range.endOffset, sourceLines }) : start;
      if (!start || !end) return;
      const filePath = absolutePathOf(file.path);
      const isSameFile = selectionReport.key?.startsWith(`${session}|${filePath}|`);
      if (!isInCode && isSameFile) return;
      const key = `${session}|${filePath}|${start.line}:${start.character}-${end.line}:${end.character}`;
      if (key === selectionReport.key) return;
      selectionReport.key = key;
      invoke('ide_selection', {
        session,
        dir: state.dir,
        selection: { filePath, text: textBetween({ sourceLines, start, end }), startLine: start.line, startCharacter: start.character, endLine: end.line, endCharacter: end.character },
      }).catch(() => {});
    };
    // selectionchange 拖曳時一直觸發：停下來才回報
    const scheduleSelectionReport = () => {
      clearTimeout(selectionReport.timer);
      selectionReport.timer = setTimeout(reportSelection, SELECTION_REPORT_MS);
    };
    document.addEventListener('selectionchange', () => {
      if (viewer.isConnected && viewer.querySelector('.pa-files-code')) scheduleSelectionReport();
    });

    // ---- 畫面骨架 ----

    const searchInput = element({ tag: 'input', className: 'pa-files-search', attributes: { type: 'search', placeholder: '依檔名搜尋…', spellcheck: 'false', 'aria-label': '依檔名搜尋' } });
    const tree = element({ tag: 'div', className: 'pa-files-tree', attributes: { tabindex: '0', role: 'listbox' } });
    const viewer = element({ tag: 'div', className: 'pa-files-viewer' });
    viewer.append(element({ tag: 'div', className: 'pa-git-diffhead pa-files-head', attributes: { hidden: '' } }), ideHint, element({ tag: 'div', className: 'pa-files-body pa-git-diff', attributes: { tabindex: '0' } }));
    const left = element({ tag: 'div', className: 'pa-git-left pa-files-left' });
    left.append(element({ tag: 'div', className: 'pa-files-searchbox' }), tree);
    left.firstChild.append(searchInput);
    // 記下捲到哪：切 agent 時元素可能已經被藏起來（讀到 0），所以捲動當下就記
    const trackScroll = () => {
      const body = viewer.querySelector('.pa-files-body');
      tree.addEventListener('scroll', () => (state.treeScroll = tree.scrollTop), { passive: true });
      body.addEventListener(
        'scroll',
        () => {
          if (state.file) state.codeScroll = { path: state.file.path, top: body.scrollTop, left: body.scrollLeft };
        },
        { passive: true },
      );
    };
    trackScroll();
    // 側欄寬度跟「變更」的側欄共用同一個（sizes.listWidth）：在哪一邊拖，另一邊也跟著
    const applyWidth = () => {
      const width = `${ctx.sizes.listWidth}px`;
      if (left.style.width !== width) left.style.width = width;
    };
    applyWidth();

    // ---- 鍵盤 ----

    const rowsForKeys = () => visibleRows().filter((row) => row.type !== 'loading');
    const onTreeKey = (event) => {
      const rows = rowsForKeys();
      if (rows.length === 0) return;
      const current = rows.findIndex((row) => row.path === state.selectedPath);
      const row = rows[current];
      const consume = () => {
        event.preventDefault();
        event.stopPropagation();
      };
      const moveTo = (index) => {
        const target = rows[Math.max(0, Math.min(rows.length - 1, index))];
        state.reveal = true;
        select({ path: target.path, isDir: target.isDir, fromKeyboard: true });
      };
      const steps = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 };
      if (event.key in steps) {
        consume();
        return moveTo(current < 0 ? (steps[event.key] > 0 ? 0 : rows.length - 1) : current + steps[event.key]);
      }
      if (event.key === 'Home' || event.key === 'End') {
        consume();
        return moveTo(event.key === 'Home' ? 0 : rows.length - 1);
      }
      if (!row) return;
      if (event.key === 'ArrowRight' && row.isDir) {
        consume();
        return row.isOpen ? moveTo(current + 1) : toggleDir(row.path);
      }
      if (event.key === 'ArrowLeft') {
        consume();
        if (row.isDir && row.isOpen) return toggleDir(row.path);
        const parent = parentOf(row.path);
        const parentIndex = rows.findIndex((candidate) => candidate.path === parent);
        return parentIndex >= 0 ? moveTo(parentIndex) : undefined;
      }
      if (event.key === 'Enter') {
        consume();
        if (row.type === 'result') return openFromSearch(row.path);
        if (row.isDir) return toggleDir(row.path);
        select({ path: row.path, isDir: false, isPinned: true });
        viewer.querySelector('.pa-files-body')?.focus();
      }
    };
    tree.addEventListener('keydown', onTreeKey);

    searchInput.addEventListener('input', () => onSearchInput(searchInput.value));
    // 輸入框裡的按鍵不要傳給底下的終端機或 app 的快捷鍵
    searchInput.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') {
        searchInput.value = '';
        return onSearchInput('');
      }
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        tree.focus();
      }
      if (event.key === 'Enter' && !event.isComposing && state.results?.length) openFromSearch(state.results[0]);
    });

    // ---- 監看資料夾變動 ----
    // Rust 端監看根目錄與已展開的資料夾（不用是 git 專案），外部新增、刪除、改名就發 files-changed，收到就重讀。
    // 監看登記失敗才退回慢輪詢（看得到這個分頁時才跑）
    const FILES_CHANGED_EVENT = 'files-changed';
    const FALLBACK_POLL_MS = 5000;
    const watch = { key: null, isBusy: false, isFailed: false, listening: null };

    const watchRequest = () => {
      if (!state.dir) return null;
      const paths = ['', ...state.expanded].sort();
      return { dir: state.dir, paths, key: `${state.dir}\n${paths.join('\n')}` };
    };

    // 同時只送一個登記；送的時候展開的資料夾又變了，就再送一次，確保 Rust 端最後是最新的
    const syncWatch = async () => {
      if (watch.isBusy || watch.isFailed) return;
      watch.isBusy = true;
      try {
        watch.listening ??= invoke('plugin:event|listen', {
          event: FILES_CHANGED_EVENT,
          target: { kind: 'Any' },
          handler: window.__TAURI_INTERNALS__.transformCallback((event) => {
            if (event.payload === state.dir) refresh();
          }),
        });
        await watch.listening;
        for (let wanted = watchRequest(); wanted && wanted.key !== watch.key; wanted = watchRequest()) {
          watch.key = wanted.key;
          await invoke('files_watch', { dir: wanted.dir, paths: wanted.paths });
        }
      } catch (error) {
        watch.isFailed = true;
        console.warn('檔案樹監看無法使用，改用慢輪詢：', error);
      } finally {
        watch.isBusy = false;
      }
    };
    // 保底：監看失敗時才會動；分頁看不到（沒有版面）時不跑。重讀有簽章，沒變不傳資料
    window.__paEvery(() => {
      if (watch.isFailed && state.dir && left.offsetParent !== null) refresh();
    }, FALLBACK_POLL_MS);

    // ---- 重畫 ----

    const update = () => {
      // 換主題（程式碼配色變了）：重新向 Rust 要上色結果
      const paletteMark = codePalette();
      if (state.paletteMark !== null && state.paletteMark !== paletteMark && state.selectedPath && !isFolder(state.selectedPath)) loadFile(state.selectedPath);
      state.paletteMark = paletteMark;
      // git 狀態換了一份（git.js 重讀到新的）：樹上的狀態標記要跟著變
      const { status } = ctx.snapshot();
      if (state.shownStatus !== status) {
        state.shownStatus = status;
        touchTree();
      }
      if (!state.isDirty) return applyPendingScroll();
      const { isViewerDirty } = state;
      Object.assign(state, { isDirty: false, isViewerDirty: false });
      syncWatch();
      const statuses = statusMaps();
      const scroll = { tree: tree.scrollTop, code: viewer.querySelector('.pa-files-body').scrollTop, left: viewer.querySelector('.pa-files-body').scrollLeft };
      const rows = visibleRows();
      tree.replaceChildren(
        ...(rows.length > 0 ? rows.map((row) => renderRow({ row, statuses })) : [element({ tag: 'div', className: 'pa-git-empty', text: state.results ? '沒有符合的檔案' : '空的資料夾' })]),
      );
      tree.scrollTop = scroll.tree;
      if (isViewerDirty) {
        renderViewer(viewer);
        viewer.querySelector('.pa-files-body').scrollTop = scroll.code;
        viewer.querySelector('.pa-files-body').scrollLeft = scroll.left;
      }
      if (state.reveal) {
        state.reveal = false;
        tree.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
      }
      applyPendingScroll();
    };

    // 切回這個 agent：樹與檔案內容捲回離開時的位置。要等畫面上真的有東西才捲得動（側欄可能收著、檔案內容還在讀），沒捲到的留到下一次
    const applyPendingScroll = () => {
      const pending = state.pendingScroll;
      if (!pending) return;
      const body = viewer.querySelector('.pa-files-body');
      const isTreeReady = pending.tree != null && tree.offsetParent !== null;
      if (isTreeReady) tree.scrollTop = pending.tree;
      // 回來後看的是別的檔案：原本的位置不適用
      const isCodeOutdated = pending.code != null && state.file != null && state.file.path !== pending.code.path;
      const isCodeReady = pending.code != null && state.file?.path === pending.code.path && body.offsetParent !== null;
      if (isCodeReady) Object.assign(body, { scrollTop: pending.code.top, scrollLeft: pending.code.left });
      const remaining = { tree: isTreeReady ? null : pending.tree, code: isCodeReady || isCodeOutdated ? null : pending.code };
      state.pendingScroll = remaining.tree == null && remaining.code == null ? null : remaining;
    };

    // ---- 給 git.js 呼叫的 ----

    // 換 agent（或資料夾）：原本那個 agent 的樹收起來（見 parked），換上這個 agent 上次的；沒看過、或它換了資料夾就從最上層讀起
    const reset = ({ agentId, dir }) => {
      clearTimeout(timers.open);
      clearTimeout(timers.search);
      if (state.agentId != null) parked.set(state.agentId, parkedOf(state));
      const kept = parked.get(agentId);
      const restored = kept?.dir === dir ? kept : null;
      parked.delete(agentId);
      // 已經關掉的 agent 不必留
      const liveAgentIds = window.__pixelAgentsApp.terminalState?.().agentIds ?? [];
      [...parked.keys()].filter((id) => !liveAgentIds.includes(id)).forEach((id) => parked.delete(id));
      Object.assign(state, {
        agentId,
        dir,
        listings: restored?.listings ?? new Map(),
        loading: new Set(),
        expanded: restored?.expanded ?? new Set(),
        selectedPath: restored?.selectedPath ?? null,
        file: null,
        fileSignature: null,
        filePalette: null,
        fileError: null,
        query: restored?.query ?? '',
        results: restored?.results ?? null,
        isStale: false,
        treeScroll: 0,
        codeScroll: null,
        // 沒看過的從最上面開始（不然會沿用上一個 agent 的樹捲到的位置）
        pendingScroll: { tree: restored?.treeScroll ?? 0, code: restored?.codeScroll ?? null },
      });
      searchInput.value = state.query;
      touch();
      if (!dir) return;
      if (!state.listings.has('')) loadDir('');
      // 離開期間檔案可能變了：留著的清單帶簽章重讀（沒變很便宜）；離開時還沒讀完的資料夾、還沒回來的搜尋補做
      reloadListings();
      [...state.expanded].filter((path) => !state.listings.has(path)).forEach(loadDir);
      if (state.query && !state.results) runSearch(state.query);
    };

    // 檔案有變動（監看事件、git 狀態變了）：已展開的資料夾與正在看的檔案重新讀。
    // 資料夾一次問完（files_list_many）：帶上次的簽章，沒變的不回內容；舊清單留在畫面上直到新的回來，不會閃一下
    const reloadListings = async () => {
      const { agentId, dir } = state;
      const paths = [...state.listings.keys()];
      if (paths.length === 0) return;
      const known = Object.fromEntries(paths.map((path) => [path, state.listings.get(path)?.signature]).filter(([, signature]) => signature));
      const result = await invoke('files_list_many', { dir, paths, known }).catch(() => null);
      if (state.agentId !== agentId || state.dir !== dir) return;
      // 批次讀失敗就退回一層一層讀
      if (!result) return paths.forEach((path) => loadDir(path));
      const changed = Object.entries(result.listings).filter(([, listing]) => !listing.unchanged);
      changed.forEach(([path, listing]) => state.listings.set(path, listing));
      if (changed.length === 0) return;
      touchTree();
      ctx.requestRender();
    };
    // 重讀回來有變才重畫（資料夾清單見 reloadListings、檔案內容見 loadFile、git 狀態見 update）：
    // agent 寫檔時這裡每秒被叫好幾次，大多數時候畫面上的東西都沒變
    const refresh = () => {
      if (!state.dir) return;
      state.isStale = false;
      reloadListings();
      if (state.selectedPath && !isFolder(state.selectedPath)) loadFile(state.selectedPath);
    };
    const markStale = () => {
      state.isStale = true;
    };

    // 只重讀正在看的檔案（有簽章，沒變很便宜）；每次 git 狀態刷新時呼叫，讓內容跟著檔案變動
    const refreshFile = () => {
      if (state.selectedPath && state.file && !isFolder(state.selectedPath)) loadFile(state.selectedPath);
    };

    // openFile：展開上層資料夾並選到這個檔案（相對於專案資料夾、用 /），給終端機 Ctrl+點路徑用
    // revealFile：在樹裡展開並選到這個檔案，不開分頁（「在檔案樹中顯示」）
    const revealFile = async (path) => {
      state.query = '';
      state.results = null;
      searchInput.value = '';
      await revealPath(path);
      showPath({ path, isDir: false });
    };
    // showFile：切到某個檔案分頁時，檢視改顯示那個檔案（不再通知開分頁）
    const showFile = (path) => {
      if (state.selectedPath === path && (state.file || state.fileError)) return;
      showPath({ path, isDir: false });
    };
    // 瀏覽模式開了 agent：把現在的樹（展開、選取、捲動位置）記成它的，reset 換過去時就原樣還原
    const handOver = ({ agentId, dir }) => parked.set(agentId, { ...parkedOf(state), dir });
    return {
      handOver,
      left,
      viewer,
      applyWidth,
      update,
      reset,
      refresh,
      refreshFile,
      markStale,
      showFile,
      revealFile,
      isStale: () => state.isStale,
      hasDir: () => Boolean(state.dir),
      focusSearch: () => searchInput.focus(),
      openFile: openFromSearch,
    };
  };

  window.__paGitFiles = { create, fileIconOf };
})();
