// 終端機的檔案輸入：
// 1. 拖檔案到終端機：把路徑貼進去（多個用空白隔開、有空白的加雙引號）。
//    作業系統的檔案拖放由 Rust 端（file_drop.rs）取得真實路徑，再呼叫 window.__paFileDrop；
//    同時也聽網頁自己的 dragover／drop，處理 VS Code 這類只給文字或 file:// 網址的來源（需關掉視窗的拖放攔截才收得到，見 file_drop.rs）。
//    拖資料夾到終端機以外的地方：加進「+」的資料夾清單（已經在清單裡就沿用），並在那裡啟動一個 Claude。
// 2. 終端機裡貼上剪貼簿的截圖（沒有文字、只有圖片）：存成暫存 PNG，把路徑貼進去。有文字時完全不碰，照 xterm 原本行為。
// xterm Terminal 實例沒有對外公開：沿 React fiber 在 useRef 裡找（做法同 terminal.js）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const OVERLAY_ID = 'pa-file-drop-overlay';
  const NOTICE_ID = 'pa-file-drop-notice';
  const STYLE_ID = 'pa-file-drop-style';
  const DROP_HINT = '放開以貼上路徑';
  // VS Code 編輯器分頁拖到外面、沒按 Alt 時，VS Code 會把分頁搬成新視窗並卡住；這種拖放先擋下，提示改按 Alt
  const TAB_DRAG_HINT = '按住 Alt 再放開（VS Code 分頁不按 Alt 會卡住）';
  const NOTICE_MS = 4000;
  const FOLDER_HINT = '放開資料夾：加入清單並啟動 agent';
  // 等 server 回覆 saveDirectory
  const SAVE_WAIT_MS = 5000;
  // 終端機以外的地方只收「明確是檔案」的拖曳；純文字（例如把字拖進輸入框）不攔
  const FOLDER_DRAG_TYPES = ['Files', 'text/uri-list', 'application/vnd.code.uri-list', 'codeeditors'];
  const MAX_FIBER_DEPTH = 8;
  // Windows 的 Ctrl+V 會同時走 keydown 備援與 paste 事件，同一次貼上只處理一次
  const PASTE_DEDUPE_MS = 1000;
  const SAVE_COMMAND = 'save_clipboard_image';
  const PNG_TYPE = 'image/png';
  // 能當「路徑來源」的拖曳資料型別；dragover 時只看得到型別，看不到內容
  const DRAG_TYPES = ['Files', 'ResourceURLs', 'text/uri-list', 'application/vnd.code.uri-list', 'text/plain'];
  const ABSOLUTE_PATH = /^(?:[A-Za-z]:[\\/]|\\\\|\/)/;

  const isMac = /Mac|iPhone|iPad|iPod/.test(navigator.platform);

  const css = `
    #${OVERLAY_ID} {
      position: fixed; z-index: 1000; pointer-events: none; box-sizing: border-box; display: none;
      align-items: center; justify-content: center;
      border: 3px dashed var(--color-accent, #5a8cff); background: rgba(90, 140, 255, 0.16);
      color: var(--color-text, #ffffffe6); font-size: 20px; text-shadow: 0 1px 3px #000a;
    }
    #${NOTICE_ID} {
      position: fixed; z-index: 1001; pointer-events: none; box-sizing: border-box; max-width: 80vw; padding: 6px 12px;
      background: var(--color-bg, #1e1e2e); color: var(--color-status-error, #ff6b6b);
      border: 2px solid var(--color-status-error, #ff6b6b); box-shadow: 4px 4px 0 var(--color-shadow, #0008); font-size: 14px;
    }
  `;

  const ensureStyle = () => {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement('style');
    style.id = STYLE_ID;
    style.textContent = css;
    (document.head ?? document.documentElement).appendChild(style);
  };

  // ---- 找終端機 ----

  const fiberOf = (el) => {
    const key = Object.keys(el).find((k) => k.startsWith('__reactFiber$'));
    return key ? el[key] : null;
  };

  const refValuesOf = (fiber) => {
    const values = [];
    for (let hook = fiber.memoizedState; hook && typeof hook === 'object'; hook = hook.next) {
      const state = hook.memoizedState;
      if (state && typeof state === 'object' && 'current' in state && state.current) values.push(state.current);
    }
    return values;
  };

  const isTerminal = (v) => typeof v.loadAddon === 'function' && v.options && 'fontSize' in v.options;

  // terminal.js 排在本檔前面載入，有接口時由它處理；它不在時才用下面自己的 fiber 寫法
  const findTerminal = (xtermEl) => {
    if (window.__pixelAgents && window.__pixelAgentsApp?.terminalOf) return window.__pixelAgentsApp.terminalOf(xtermEl);
    let fiber = fiberOf(xtermEl.parentElement ?? xtermEl);
    for (let depth = 0; fiber && depth < MAX_FIBER_DEPTH; depth++, fiber = fiber.return) {
      const terminal = refValuesOf(fiber).find(isTerminal);
      if (terminal) return terminal;
    }
    return null;
  };

  // 沒顯示的終端機寬度是 0
  const shownXterms = () => [...document.querySelectorAll('.xterm')].filter((el) => el.getBoundingClientRect().width > 0);

  const xtermAt = ({ x, y }) =>
    shownXterms().find((el) => {
      const rect = el.getBoundingClientRect();
      return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
    }) ?? null;

  const xtermOf = (target) => (target instanceof Element ? target.closest('.xterm') : null);

  // ---- 提示（放開提示、錯誤）----

  const elementOf = (id) => {
    const existing = document.getElementById(id);
    if (existing) return existing;
    ensureStyle();
    const el = document.createElement('div');
    el.id = id;
    document.body.appendChild(el);
    return el;
  };

  const placeOver = ({ el, xtermEl }) => {
    // 沒有終端機＝整個視窗（拖資料夾）
    const rect = (xtermEl ?? document.documentElement).getBoundingClientRect();
    Object.assign(el.style, {
      left: `${rect.left}px`,
      top: `${rect.top}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    });
  };

  const showOverlay = ({ xtermEl, hint = DROP_HINT }) => {
    const overlay = elementOf(OVERLAY_ID);
    overlay.textContent = hint;
    placeOver({ el: overlay, xtermEl });
    overlay.style.display = 'flex';
  };

  const hideOverlay = () => {
    const overlay = document.getElementById(OVERLAY_ID);
    if (overlay) overlay.style.display = 'none';
  };

  const noticeTimer = { id: null };
  const showNotice = ({ xtermEl, message }) => {
    const notice = elementOf(NOTICE_ID);
    notice.textContent = message;
    const rect = (xtermEl ?? document.documentElement).getBoundingClientRect();
    Object.assign(notice.style, { left: `${rect.left + 8}px`, top: `${rect.top + 8}px`, display: 'block' });
    clearTimeout(noticeTimer.id);
    noticeTimer.id = setTimeout(() => {
      notice.style.display = 'none';
    }, NOTICE_MS);
  };

  // ---- 貼進終端機 ----

  const formatPaths = (paths) => `${paths.map((path) => (/\s/.test(path) ? `"${path}"` : path)).join(' ')} `;

  // paste 會走 xterm 的 onData 送進 PTY，並依終端機的 bracketed paste 模式包裝
  const pasteInto = ({ xtermEl, text }) => {
    const terminal = findTerminal(xtermEl);
    if (!terminal) return showNotice({ xtermEl, message: '找不到終端機，無法貼上路徑' });
    terminal.paste(text);
    terminal.focus();
  };

  // ---- 拖檔案：路徑解析 ----

  // file:///c%3A/dir/a.txt（VS Code）→ C:\dir\a.txt；file://host/share/a → \\host\share\a；其餘（Mac／Linux）維持 /path
  const pathOfFileUri = (uri) => {
    const url = (() => {
      try {
        return new URL(uri);
      } catch {
        return null;
      }
    })();
    if (url?.protocol !== 'file:') return null;
    const pathname = decodeURIComponent(url.pathname);
    if (url.host) return `\\\\${url.host}${pathname.replaceAll('/', '\\')}`;
    const drive = /^\/([A-Za-z]):(.*)$/.exec(pathname);
    return drive ? `${drive[1].toUpperCase()}:${drive[2].replaceAll('/', '\\')}` : pathname;
  };

  const linesOf = (text) =>
    text
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith('#'));

  const pathsOfUriList = (text) => linesOf(text).map(pathOfFileUri).filter(Boolean);

  // VS Code 檔案總管拖出來的 ResourceURLs 是 JSON 字串陣列（只含檔案，不含資料夾）
  const pathsOfResourceUrls = (text) => {
    try {
      const uris = JSON.parse(text);
      return Array.isArray(uris) ? uris.map(pathOfFileUri).filter(Boolean) : [];
    } catch {
      return [];
    }
  };

  // 整段文字每一行都是絕對路徑才算（VS Code 拖資料夾時只有 text/plain）
  const pathsOfPlainText = (text) => {
    const lines = linesOf(text);
    return lines.length > 0 && lines.every((line) => ABSOLUTE_PATH.test(line)) ? lines : [];
  };

  const pathsOfTransfer = (dataTransfer) =>
    [
      () => pathsOfResourceUrls(dataTransfer.getData('ResourceURLs')),
      () => pathsOfUriList(dataTransfer.getData('text/uri-list')),
      () => pathsOfUriList(dataTransfer.getData('application/vnd.code.uri-list')),
      () => pathsOfPlainText(dataTransfer.getData('text/plain')),
    ]
      .map((read) => read())
      .find((paths) => paths.length > 0) ?? [];

  // 編輯器分頁帶 codeeditors、但沒有檔案總管才有的 text/plain
  const isUnsafeTabDrag = (event) => {
    const types = event.dataTransfer?.types ?? [];
    return types.includes('codeeditors') && !types.includes('text/plain') && !event.altKey;
  };

  const isPathCandidate = (dataTransfer) => DRAG_TYPES.some((type) => dataTransfer?.types?.includes(type));

  // ---- 拖檔案：Rust 通知（作業系統的檔案拖放）----

  // Rust 給的是視窗內的實體像素座標；整頁縮放會一起改 devicePixelRatio
  const cssPointOf = ({ x, y }) => ({ x: x / window.devicePixelRatio, y: y / window.devicePixelRatio });

  const onNativeDrag = ({ type, paths = [], x = 0, y = 0 }) => {
    if (type === 'leave') return hideOverlay();
    const xtermEl = xtermAt(cssPointOf({ x, y }));
    if (type !== 'drop') return showOverlay(xtermEl ? { xtermEl } : { xtermEl: null, hint: FOLDER_HINT });
    hideOverlay();
    if (paths.length === 0) return;
    if (xtermEl) return pasteInto({ xtermEl, text: formatPaths(paths) });
    launchFolders(paths);
  };

  window.__paFileDrop = onNativeDrag;

  // ---- 拖檔案：網頁自己的拖放事件 ----

  document.addEventListener(
    'dragover',
    (event) => {
      const xtermEl = isPathCandidate(event.dataTransfer) ? xtermAt({ x: event.clientX, y: event.clientY }) : null;
      if (!xtermEl && isFolderDrag(event)) {
        event.preventDefault();
        event.dataTransfer.dropEffect = 'copy';
        return showOverlay({ xtermEl: null, hint: FOLDER_HINT });
      }
      if (!xtermEl) return hideOverlay();
      // 不 preventDefault＝不接受放下（游標顯示禁止）
      if (isUnsafeTabDrag(event)) return showOverlay({ xtermEl, hint: TAB_DRAG_HINT });
      event.preventDefault();
      event.dataTransfer.dropEffect = 'copy';
      showOverlay({ xtermEl });
    },
    true,
  );

  // 離開視窗時 relatedTarget 是 null；在元素之間移動不處理，由 dragover 持續更新
  document.addEventListener('dragleave', (event) => event.relatedTarget === null && hideOverlay(), true);
  document.addEventListener('dragend', hideOverlay, true);

  document.addEventListener(
    'drop',
    (event) => {
      hideOverlay();
      const xtermEl = isPathCandidate(event.dataTransfer) ? xtermAt({ x: event.clientX, y: event.clientY }) : null;
      if (!xtermEl && isFolderDrag(event)) {
        event.preventDefault();
        return dropFolders(event.dataTransfer);
      }
      if (!xtermEl || isUnsafeTabDrag(event)) return;
      // 不擋掉的話 WebView 會把檔案當成網址開起來
      event.preventDefault();
      const paths = pathsOfTransfer(event.dataTransfer);
      if (paths.length > 0) return pasteInto({ xtermEl, text: formatPaths(paths) });
      const files = [...(event.dataTransfer?.files ?? [])];
      if (files.length > 0 && canResolveFiles()) return pasteResolvedFiles({ xtermEl, files });
      showNotice({ xtermEl, message: '拖進來的內容不是檔案路徑' });
    },
    true,
  );

  // 檔案總管拖進來的是檔案物件，網頁拿不到路徑；Windows 的 WebView2 可以把它交給 Rust 換回真實路徑
  // （file_drop.rs 的 listen_dropped_file_paths），Rust 再呼叫 __paDroppedPaths 回傳
  const RESOLVE_TIMEOUT_MS = 3000;
  const pendingResolves = new Map();
  const canResolveFiles = () => typeof window.chrome?.webview?.postMessageWithAdditionalObjects === 'function';

  window.__paDroppedPaths = ({ id, paths }) => {
    pendingResolves.get(id)?.(paths);
    pendingResolves.delete(id);
  };

  const resolveFilePaths = (files) =>
    new Promise((resolve, reject) => {
      const id = `${Date.now()}-${Math.random()}`;
      const timer = setTimeout(() => {
        pendingResolves.delete(id);
        reject(new Error('取得檔案路徑逾時'));
      }, RESOLVE_TIMEOUT_MS);
      pendingResolves.set(id, (paths) => {
        clearTimeout(timer);
        resolve(paths);
      });
      window.chrome.webview.postMessageWithAdditionalObjects(JSON.stringify({ type: 'pa-dropped-files', id }), files);
    });

  const pasteResolvedFiles = async ({ xtermEl, files }) => {
    try {
      const paths = await resolveFilePaths(files);
      if (paths.length === 0) return showNotice({ xtermEl, message: '拖進來的內容不是檔案路徑' });
      pasteInto({ xtermEl, text: formatPaths(paths) });
    } catch (error) {
      showNotice({ xtermEl, message: `拖放失敗：${window.__paUi.friendlyError(error)}` });
    }
  };

  // ---- 拖資料夾到終端機以外的地方：加進清單並啟動 Claude ----

  const app = () => window.__pixelAgentsApp;
  const isEditable = (el) => el instanceof Element && Boolean(el.closest('input, textarea, [contenteditable="true"]'));
  const isFolderDrag = (event) =>
    !isEditable(event.target) && !isUnsafeTabDrag(event) && FOLDER_DRAG_TYPES.some((type) => event.dataTransfer?.types?.includes(type));

  // 比對路徑：斜線方向、結尾斜線不算；Windows 不分大小寫
  const normalizePath = (path) => {
    const trimmed = String(path).replaceAll('\\', '/').replace(/\/+$/, '');
    return isMac ? trimmed : trimmed.toLowerCase();
  };

  // 送 saveDirectory，等 server 回覆；被拒絕（例如名稱重複）就 throw 它給的理由
  const saveDirectory = ({ name, path }) =>
    new Promise((resolve, reject) => {
      const finish = (settle) => {
        clearTimeout(timer);
        stop();
        settle();
      };
      const timer = setTimeout(() => finish(() => reject(new Error('server 沒有回應'))), SAVE_WAIT_MS);
      const stop = app().onServerMessage((message) => {
        if (message.type === 'directorySaved') finish(() => resolve(message.directory ?? { name, path }));
        if (message.type === 'directoryRejected' && message.path === path) finish(() => reject(new Error(message.reason ?? '被拒絕')));
      });
      try {
        app().sendToServer({ type: 'saveDirectory', name, path });
      } catch (error) {
        finish(() => reject(error));
      }
    });

  // 清單裡已經有就沿用；加不進清單也照樣啟動（不在清單裡的資料夾一樣能開 Claude）
  const directoryFor = async ({ path, name = app().folderNameOf?.(path) ?? path }) => {
    const listed = (app().launchDirectories?.() ?? []).find((directory) => normalizePath(directory.path) === normalizePath(path));
    if (listed) return listed;
    return saveDirectory({ name, path }).catch((error) => {
      showNotice({ xtermEl: null, message: `「${name}」沒加進清單（${error.message}），直接啟動` });
      return { name, path };
    });
  };
  // 給 chat-tools.js：對話搬到清單外的資料夾時也加進清單
  window.__paEnsureDirectoryListed = directoryFor;

  const launchFolder = async (path) => {
    try {
      const directory = await directoryFor({ path });
      await app().launchClaude({ directory, name: directory.name });
    } catch (error) {
      showNotice({ xtermEl: null, message: `無法在「${path}」啟動 agent：${error?.message ?? error}` });
    }
  };

  // 一次拖好幾個資料夾就一個一個開：launchClaude 靠「多出來的 agent」認新開的那個，同時開會認錯
  const launchFolders = async (paths) => {
    const folders = await invoke('existing_directories', { paths }).catch(() => []);
    if (folders.length === 0) return showNotice({ xtermEl: null, message: '拖進來的不是資料夾（拖資料夾進來可以加入清單並啟動 agent）' });
    await folders.reduce((previous, path) => previous.then(() => launchFolder(path)), Promise.resolve());
  };

  const dropFolders = async (dataTransfer) => {
    const paths = pathsOfTransfer(dataTransfer);
    if (paths.length > 0) return launchFolders(paths);
    const files = [...(dataTransfer?.files ?? [])];
    if (files.length === 0 || !canResolveFiles()) return showNotice({ xtermEl: null, message: '拖進來的內容不是資料夾' });
    try {
      launchFolders(await resolveFilePaths(files));
    } catch (error) {
      showNotice({ xtermEl: null, message: `拖放失敗：${window.__paUi.friendlyError(error)}` });
    }
  };

  // ---- 貼上截圖 ----

  const toPngBytes = async (blob) => {
    if (blob.type === PNG_TYPE) return new Uint8Array(await blob.arrayBuffer());
    const bitmap = await createImageBitmap(blob);
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    canvas.getContext('2d').drawImage(bitmap, 0, 0);
    const png = await new Promise((resolve) => canvas.toBlob(resolve, PNG_TYPE));
    if (!png) throw new Error('圖片轉成 PNG 失敗');
    return new Uint8Array(await png.arrayBuffer());
  };

  const pasteImage = async ({ xtermEl, blob }) => {
    try {
      const path = await invoke(SAVE_COMMAND, await toPngBytes(blob));
      pasteInto({ xtermEl, text: formatPaths([path]) });
    } catch (error) {
      showNotice({ xtermEl, message: `貼上截圖失敗：${error?.message ?? error}` });
    }
  };

  // 兩條路徑（paste 事件、Ctrl+V 備援）搶同一次貼上時，只讓先到的處理
  let lastPasteAt = 0;
  const claimPaste = () => {
    const now = Date.now();
    if (now - lastPasteAt < PASTE_DEDUPE_MS) return false;
    lastPasteAt = now;
    return true;
  };

  const imageOf = (dataTransfer) =>
    [...(dataTransfer?.items ?? [])]
      .filter((item) => item.kind === 'file' && item.type.startsWith('image/'))
      .map((item) => item.getAsFile())
      .find(Boolean) ?? null;

  // 主要路徑：瀏覽器的 paste 事件。要在 xterm 之前（capture）攔，不然它會把「沒有文字」當成空貼上
  document.addEventListener(
    'paste',
    (event) => {
      const xtermEl = xtermOf(event.target);
      const blob = xtermEl && event.clipboardData?.getData('text/plain') === '' ? imageOf(event.clipboardData) : null;
      if (!blob) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (claimPaste()) pasteImage({ xtermEl, blob });
    },
    true,
  );

  // Claude Code 在 Windows 要按 Alt+V 才會讀剪貼簿的圖片；這裡讓 Ctrl+V 也能貼：剪貼簿只有圖片（沒有文字）時，
  // 對 Claude 的終端機送出 Alt+V（它自己讀圖、顯示成圖片附件），普通終端機（沒有 Alt+V）改貼存好的圖片路徑。
  // 用原生剪貼簿判斷（網頁的剪貼簿 API 要權限、常常讀不到）
  const ALT_V = '\x1bv';
  const isShellAgent = () => /^(終端機|瀏覽器)( \d+)?$/.test(window.__pixelAgentsApp?.agentNameOf?.(window.__pixelAgentsApp?.terminalState().shownAgentId) ?? '');
  const pasteClipboardImage = async (xtermEl) => {
    if (!(await invoke('clipboard_has_only_image').catch(() => false)) || !claimPaste()) return;
    const terminal = findTerminal(xtermEl);
    if (!terminal) return showNotice({ xtermEl, message: '找不到終端機，無法貼上截圖' });
    if (!isShellAgent()) {
      terminal.input(ALT_V);
      return;
    }
    const path = await invoke('clipboard_image_to_file').catch(() => null);
    if (path) pasteInto({ xtermEl, text: formatPaths([path]) });
  };

  document.addEventListener(
    'keydown',
    (event) => {
      const isCtrlV = event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 'v';
      const xtermEl = !isMac && isCtrlV ? xtermOf(event.target) : null;
      // 文字貼上交給 pixel-agents／xterm 照舊處理（這裡不攔）；只有「剪貼簿只有圖片」才由我們補上
      if (xtermEl) pasteClipboardImage(xtermEl);
    },
    true,
  );
})();
