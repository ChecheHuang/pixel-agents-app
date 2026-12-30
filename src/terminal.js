// 內嵌終端機的加強：
// 1. 字級與字型：pixel-agents 把 xterm 寫死 13px、字型清單在 Windows 落到 Consolas，Claude Code 的字太小。
//    改成 16px＋Windows Terminal 預設的 Cascadia Mono；Mac 沒裝它，會沿用原清單的 ui-monospace（SF Mono）。
// 2. Claude 啟動畫面左上角的吉祥物換成這個 agent 在辦公室裡的角色頭像（蓋一層圖，Claude 的輸出不動）。
// 3. 終端機裡按右鍵不要有反應：xterm 會把輸入框移到滑鼠下（Mac 還會選字），接著跳出 WebView 內建的右鍵選單。
// xterm Terminal 實例沒有對外公開：從 .xterm 元素沿 React fiber 往上找終端機元件，在它的 useRef 裡拿。
// 官方改版、找不到實例或元素時什麼都不做，只會維持原樣。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const FONT_SIZE_PX = 16;
  // 比一個字寬（16px 等寬字約 9～10px）多一點，保證欄數少一欄
  const ONE_COLUMN_NUDGE_PX = 12;
  const PREFERRED_FONT = '"Cascadia Mono"';
  const MIN_FIT_WIDTH_PX = 300;

  // Claude Code 的吉祥物：「Claude Code vX」那一行起算 3 行、左邊 10 欄
  const LOGO_MARKER = 'Claude Code v';
  const LOGO_ROWS = 3;
  const LOGO_COLS = 10;
  // 定時檢查：位置跟上、卡片晚畫好時補畫（畫好後不再跟著卡片動畫重畫）
  const AVATAR_REDRAW_MS = 500;
  const AVATAR_CLASS = 'pa-terminal-avatar';
  const SELECTED_CARD = '.border-accent canvas';

  const fontPatched = new WeakSet();

  // 這個 .xterm 元素是哪個 agent 的終端機：拿每個 agent 的終端機實例比對它的元素
  const findTerminal = (xtermEl) => {
    const api = window.__pixelAgents;
    const isOwn = (terminal) => {
      const el = terminal?.element;
      return Boolean(el && (el === xtermEl || el.contains(xtermEl) || xtermEl.contains(el)));
    };
    return (api?.getState()?.terminalAgentIds ?? []).map((agentId) => api.getTerminal(agentId)).find(isOwn) ?? null;
  };
  window.__pixelAgentsApp.terminalOf = findTerminal;

  // pixel-agents 只在終端機容器的 ResizeObserver 觸發時才 fit 並把欄列數送給 pty；
  // 直接呼叫 fit() 只改畫面，Claude 會照舊欄寬畫而亂掉。讓容器寬度暫時差 1px，走它自己的流程。
  // pixel-agents 收到 ResizeObserver 後等 100ms 才送尺寸，縮窄要撐過這段才會真的送出
  const RESIZE_NUDGE_MS = 250;
  const LATE_RESYNC_DELAYS_MS = [1500, 4000];
  // 尺寸跟 pty 現有的一樣時 pty 不會通知 Claude，所以先少一欄再恢復，讓它收到兩次真的變化
  const resyncPtySize = (container) => {
    // 延後的那幾次同步輪到時終端機可能已經關掉（開了馬上關）：元素已經離開畫面，沒有容器可以動
    if (!container) return;
    container.style.paddingRight = `${ONE_COLUMN_NUDGE_PX}px`;
    setTimeout(() => {
      container.style.paddingRight = '';
    }, RESIZE_NUDGE_MS);
  };

  // 收起或展開動畫中的終端機寬度極窄；這時 fit 會把 pty 欄寬一起縮掉
  const isShownWide = (xtermEl) => xtermEl.getBoundingClientRect().width >= MIN_FIT_WIDTH_PX;

  const enlargeFont = (xtermEl) => {
    if (fontPatched.has(xtermEl) || !isShownWide(xtermEl)) return;
    const terminal = findTerminal(xtermEl);
    if (!terminal) return;
    fontPatched.add(xtermEl);
    const fontFamily = terminal.options.fontFamily.startsWith(PREFERRED_FONT)
      ? terminal.options.fontFamily
      : `${PREFERRED_FONT}, ${terminal.options.fontFamily}`;
    // 字型還沒載入就量字寬，欄數會算錯；載入失敗（Mac 沒裝）也照樣套用，交給後備字型
    const fontLoaded = document.fonts.load(`${FONT_SIZE_PX}px ${PREFERRED_FONT}`).catch(() => []);
    fontLoaded.then(() => {
      terminal.options.fontFamily = fontFamily;
      terminal.options.fontSize = FONT_SIZE_PX;
      resyncPtySize(xtermEl.parentElement);
      // Claude 啟動中有一段時間不理會尺寸變化：先讀到舊欄寬、又漏掉新的，就會照舊欄寬畫到亂掉。
      // 收到第一段輸出（Claude 已在啟動）後隔幾秒再同步，確保它跑起來後拿到正確尺寸
      const firstOutput = terminal.onWriteParsed(() => {
        firstOutput.dispose();
        LATE_RESYNC_DELAYS_MS.forEach((delay) => setTimeout(() => resyncPtySize(xtermEl.parentElement), delay));
      });
    });
  };

  // 吉祥物所在的列（只看畫面上的列；捲出畫面就是 -1）
  const logoRowIndex = (rows) => rows.findIndex((row) => row.textContent.includes(LOGO_MARKER));

  const avatarCanvasOf = (screen) => {
    const existing = screen.querySelector(`.${AVATAR_CLASS}`);
    if (existing) return existing;
    const canvas = document.createElement('canvas');
    canvas.className = AVATAR_CLASS;
    Object.assign(canvas.style, {
      position: 'absolute',
      left: '0',
      zIndex: '5',
      pointerEvents: 'none',
      imageRendering: 'pixelated',
    });
    screen.appendChild(canvas);
    return canvas;
  };

  const removeAvatar = (screen) => {
    screen.querySelector(`.${AVATAR_CLASS}`)?.remove();
    window.__paAvatarMood?.removeFromAvatar(screen);
  };

  // 透明底：終端機可能有背景圖，實心底色會變成一個色塊；吉祥物的字另外藏起來
  const drawAvatar = ({ canvas, source }) => {
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    const size = canvas.height;
    ctx.drawImage(source, Math.round((canvas.width - size) / 2), 0, size, size);
  };
  const hasPixels = (canvas) =>
    canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data.some((value, i) => i % 4 === 3 && value > 0);

  // 卡片上的人物有動畫（眨眼、表情）。終端機輸出、滑鼠移動都會觸發更新，每次都重畫就會把動畫一格格搬過來，看起來在閃。
  // 所以只在來源卡片換了、尺寸變了、或上次還沒畫出東西（卡片還沒畫好）時才重畫，畫好就定住
  const drawnSources = new WeakMap();
  const refreshAvatar = ({ canvas, source, isResized }) => {
    if (!isResized && drawnSources.get(canvas) === source) return;
    drawAvatar({ canvas, source });
    if (hasPixels(canvas)) drawnSources.set(canvas, source);
    else drawnSources.delete(canvas);
  };

  // 終端機正在顯示的 agent 的卡片；點了外部 agent 的頭像時選取框會移走，不能只看選取中的卡片
  const avatarSource = () => {
    const shownAgentId = window.__pixelAgentsApp?.terminalState().shownAgentId;
    return (shownAgentId != null && window.__pixelAgentsApp.cardCanvasOf(shownAgentId)) || document.querySelector(SELECTED_CARD);
  };

  // ---- GPU 繪製的終端機（前端的 TerminalPane 用 xterm 的 WebGL renderer）----
  // 這時整個終端機是一張畫布，沒有一列一列的元素：吉祥物的字藏不掉，改成在畫布上挖一個洞（clip-path），
  // 頭像放在洞的位置，洞後面照樣看得到終端機的背景。列的位置從終端機的緩衝區算，不讀 DOM。
  const gridCanvasesOf = (screen) => [...screen.querySelectorAll('canvas')].filter((canvas) => !canvas.classList.contains(AVATAR_CLASS));
  const lineHasLogo = ({ terminal, line }) => terminal.buffer.active.getLine(line)?.translateToString(true).includes(LOGO_MARKER) ?? false;
  // 找到吉祥物那一列後用 xterm 的 marker 記住：之後它跟著捲動，每格畫面只要確認那一列，不必重掃整個畫面
  const logoMarkers = new WeakMap();
  const lastLogoScans = new WeakMap();
  const LOGO_SCAN_MS = 100;
  // 終端機內容的版本：有新輸出、改了大小就加一（每個終端機只掛一次）
  const contentVersions = new WeakMap();
  const contentVersionOf = (terminal) => {
    if (!contentVersions.has(terminal)) {
      contentVersions.set(terminal, 0);
      const bump = () => contentVersions.set(terminal, contentVersions.get(terminal) + 1);
      terminal.onWriteParsed(bump);
      terminal.onResize(bump);
    }
    return contentVersions.get(terminal);
  };
  // 上次掃過、沒找到吉祥物時的畫面（內容版本＋哪個緩衝區＋捲到哪裡＋幾列）：畫面沒變就不必重掃。
  // 普通終端機、吉祥物早就捲走的 Claude 都是這種，以前每半秒（輸出中每 100ms）整個畫面重掃一次
  const logoMisses = new WeakMap();
  const screenKeyOf = (terminal) => `${contentVersionOf(terminal)}:${terminal.buffer.active.type}:${terminal.buffer.active.viewportY}:${terminal.rows}`;
  const scanLogoLine = (terminal) => {
    const buffer = terminal.buffer.active;
    const index = Array.from({ length: terminal.rows }, (_, y) => buffer.viewportY + y).find((line) => lineHasLogo({ terminal, line }));
    if (index === undefined) return -1;
    logoMarkers.get(terminal)?.dispose();
    const marker = terminal.registerMarker(index - (buffer.baseY + buffer.cursorY));
    if (marker) logoMarkers.set(terminal, marker);
    return index;
  };
  // 吉祥物在緩衝區的第幾列；不在畫面上是 -1。沒記住位置時才掃畫面，而且隔一小段時間才掃一次（輸出中每格畫面都會問）
  const logoLineOf = (terminal) => {
    const marker = logoMarkers.get(terminal);
    if (marker && !marker.isDisposed && lineHasLogo({ terminal, line: marker.line })) return marker.line;
    const screenKey = screenKeyOf(terminal);
    if (logoMisses.get(terminal) === screenKey) return -1;
    const now = performance.now();
    if (now - (lastLogoScans.get(terminal) ?? -LOGO_SCAN_MS) < LOGO_SCAN_MS) return -1;
    lastLogoScans.set(terminal, now);
    const index = scanLogoLine(terminal);
    if (index < 0) logoMisses.set(terminal, screenKey);
    else logoMisses.delete(terminal);
    return index;
  };
  const setClip = ({ canvases, clip }) => canvases.filter((canvas) => canvas.style.clipPath !== clip).forEach((canvas) => (canvas.style.clipPath = clip));
  // 畫面上可能留著頭像（或畫布上的洞）的終端機：不在這裡面、又沒有吉祥物的，每格畫面都不必查 DOM（見 watchRenders）
  const avatarPlaced = new WeakSet();
  const placeAvatarOnCanvas = ({ xtermEl, screen, canvases, terminal }) => {
    const buffer = terminal.buffer.active;
    // 先看有沒有吉祥物（只讀緩衝區）；有才去找卡片、量寬度（量寬度會逼瀏覽器先排版）
    const line = logoLineOf(terminal);
    const source = line < 0 ? null : avatarSource();
    const index = source && isShownWide(xtermEl) ? line - buffer.viewportY : -1;
    if (index < 0 || index >= terminal.rows) {
      removeAvatar(screen);
      avatarPlaced.delete(terminal);
      return setClip({ canvases, clip: '' });
    }
    avatarPlaced.add(terminal);
    const cellHeight = screen.clientHeight / terminal.rows;
    const cellWidth = screen.clientWidth / terminal.cols;
    const canvas = avatarCanvasOf(screen);
    const width = Math.round(cellWidth * LOGO_COLS);
    const height = Math.round(cellHeight * LOGO_ROWS);
    const isResized = canvas.width !== width || canvas.height !== height;
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const top = Math.round(index * cellHeight);
    if (canvas.style.top !== `${top}px`) canvas.style.top = `${top}px`;
    refreshAvatar({ canvas, source, isResized });
    window.__paAvatarMood?.placeOnAvatar({ terminal, screen, avatar: canvas, top });
    // 整張畫布扣掉吉祥物那一塊（evenodd：外框與內框之間才畫）
    setClip({ canvases, clip: `path(evenodd, "M0 0H${screen.clientWidth}V${screen.clientHeight}H0Z M0 ${top}H${width}V${top + height}H0Z")` });
  };
  // 畫布不會觸發 DOM 變動，捲動時靠 xterm 每畫完一格的通知讓洞與頭像跟上；每個終端機只掛一次
  const renderWatched = new WeakSet();
  const watchRenders = (terminal) => {
    if (renderWatched.has(terminal)) return;
    renderWatched.add(terminal);
    terminal.onRender(() => {
      // 過去各輪的表情（avatar-mood.js）跟頭像在不在畫面上無關
      window.__paAvatarMood?.onRender({ terminal, screenKey: screenKeyOf(terminal) });
      // 輸出中每格畫面都會到這裡：沒有吉祥物、畫面上也沒留著頭像的（普通終端機、吉祥物捲走的 Claude）什麼都不必做
      if (!avatarPlaced.has(terminal) && logoLineOf(terminal) < 0) return;
      const xtermEl = terminal.element;
      const screen = xtermEl?.querySelector('.xterm-screen');
      const canvases = screen ? gridCanvasesOf(screen) : [];
      if (canvases.length) placeAvatarOnCanvas({ xtermEl, screen, canvases, terminal });
    });
  };

  const placeAvatar = (xtermEl) => {
    const screen = xtermEl.querySelector('.xterm-screen');
    const canvases = screen ? gridCanvasesOf(screen) : [];
    if (canvases.length) {
      // 檔案／Git 面板自己開的終端機（shell-panel.js）不在接口裡，實例掛在它的容器上
      const terminal = findTerminal(xtermEl) ?? xtermEl.closest('.pa-shell-host')?.__paTerminal;
      if (!terminal) return;
      watchRenders(terminal);
      window.__paAvatarMood?.tick(terminal);
      return placeAvatarOnCanvas({ xtermEl, screen, canvases, terminal });
    }
    const rowsEl = xtermEl.querySelector('.xterm-rows');
    const source = avatarSource();
    if (!screen || !rowsEl) return;
    const rows = [...rowsEl.children];
    const index = logoRowIndex(rows);
    const terminal = findTerminal(xtermEl);
    if (index < 0 || !source || !terminal || !isShownWide(xtermEl)) {
      removeAvatar(screen);
      if (terminal) avatarPlaced.delete(terminal);
      return;
    }
    window.__paAvatarMood?.tick(terminal);
    // 之後這個終端機改用畫布繪製時，留下來的頭像要靠這個記號才會被收掉
    avatarPlaced.add(terminal);
    const cellHeight = rows[index].getBoundingClientRect().height;
    const cellWidth = screen.getBoundingClientRect().width / terminal.cols;
    const canvas = avatarCanvasOf(screen);
    const width = Math.round(cellWidth * LOGO_COLS);
    const height = Math.round(cellHeight * LOGO_ROWS);
    const isResized = canvas.width !== width || canvas.height !== height;
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    // 改 style 會觸發自己的 MutationObserver，值沒變就別寫
    const top = `${rowsEl.offsetTop + rows[index].offsetTop}px`;
    if (canvas.style.top !== top) canvas.style.top = top;
    refreshAvatar({ canvas, source, isResized });
    window.__paAvatarMood?.placeOnAvatar({ terminal, screen, avatar: canvas, top: parseFloat(top) });
    hideMascotGlyphs(rows.slice(index, index + LOGO_ROWS));
  };

  // 吉祥物是前 LOGO_COLS 格有顏色的字（span）；空白是純文字節點，本來就看不到。
  // 用字數推算欄位，不量版面；可見字元都落在前 LOGO_COLS 格內的 span 才藏，避免藏到後面的版本文字
  const hideMascotGlyphs = (logoRows) =>
    logoRows.forEach((row) =>
      [...row.childNodes].reduce((col, node) => {
        const end = col + node.textContent.length;
        // 吉祥物的 span 尾端可能帶空白（「█▀  」），只看到最後一個可見字元
        const visibleEnd = col + node.textContent.trimEnd().length;
        const isMascot = node.nodeType === Node.ELEMENT_NODE && visibleEnd <= LOGO_COLS;
        if (isMascot && node.style.visibility !== 'hidden') node.style.visibility = 'hidden';
        return end;
      }, 0),
    );

  // xterm 重畫列時吉祥物會重新出現；在同一輪 microtask 就藏掉，不等下一個 frame，避免閃一下
  // 有角色圖的才處理（placeAvatar 已經判斷過顯示中、夠寬），這裡不量版面
  const hideMascotNow = (xtermEl) => {
    if (!xtermEl.querySelector(`.${AVATAR_CLASS}`)) return;
    const rows = [...(xtermEl.querySelector('.xterm-rows')?.children ?? [])];
    const index = logoRowIndex(rows);
    if (index >= 0) hideMascotGlyphs(rows.slice(index, index + LOGO_ROWS));
  };

  // 只有顯示中的終端機需要頭像；其他的藏在後面，切過去時會重新觸發
  const shownTerminals = () => [...document.querySelectorAll('.xterm')].filter(isShownWide);

  // 在終端機按右鍵＝貼上剪貼簿文字（跟 Windows Terminal 一樣）。
  // window 的 capture 比 xterm 掛在 .xterm 上的監聽早跑，擋掉後 xterm 收不到、也不會跳出內建選單。
  // 貼上走 xterm 自己的 paste 事件（textarea），Claude 與 shell 的終端機、括號貼上模式都一體適用
  // 這個終端機裡的程式有沒有開滑鼠回報（開了的話滑鼠按鍵會送給程式）。終端機面板的 shell 不在接口的清單裡，實例掛在它的容器上
  const isMouseOwnedByProgram = (xterm) => {
    const terminal = findTerminal(xterm) ?? xterm.closest('.pa-shell-host')?.__paTerminal;
    const mode = terminal?.modes?.mouseTrackingMode ?? 'none';
    return mode !== 'none';
  };
  const pasteTerminalRightClick = (event) => {
    const xterm = event.target instanceof Element ? event.target.closest('.xterm') : null;
    if (!xterm) return;
    event.preventDefault();
    event.stopPropagation();
    // 裡面的程式自己在收滑鼠（Claude Code 的全螢幕模式、vim 之類）：右鍵已經送給它了，由它決定要不要貼上。
    // Claude Code 全螢幕模式自己會在右鍵放開時貼上，這裡再貼就變成兩次（跟 Windows Terminal 一樣：收滑鼠時右鍵歸程式）
    if (isMouseOwnedByProgram(xterm)) return;
    const textarea = xterm.querySelector('textarea');
    window.__TAURI_INTERNALS__?.invoke('clipboard_text').then(
      (text) => {
        if (!text || !textarea) return;
        const clipboardData = new DataTransfer();
        clipboardData.setData('text/plain', text);
        textarea.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
      },
      () => {},
    );
  };

  const start = () => {
    window.addEventListener('contextmenu', pasteTerminalRightClick, true);
    let isFontScheduled = false;
    let isAvatarScheduled = false;
    // 還有沒換字型的終端機（太窄、還拿不到實例）：有的話任何變動都再試一次
    let hasUnpatchedFont = true;
    const scheduleAvatars = () => {
      if (isAvatarScheduled) return;
      isAvatarScheduled = true;
      // 捲動時頭像要跟上，下一個 frame 就重新定位
      requestAnimationFrame(() => {
        isAvatarScheduled = false;
        shownTerminals().forEach(placeAvatar);
      });
    };
    const scheduleFonts = () => {
      if (isFontScheduled) return;
      isFontScheduled = true;
      // 越早換字型，Claude 啟動時讀到的欄寬越可能就是對的；展開動畫中太窄的會在下次變動再試
      requestAnimationFrame(() => {
        isFontScheduled = false;
        const xterms = [...document.querySelectorAll('.xterm')];
        xterms.forEach(enlargeFont);
        hasUnpatchedFont = xterms.some((xtermEl) => !fontPatched.has(xtermEl));
      });
    };
    // 介面變了（面板開關、切換 agent、改視窗大小）：可能多了終端機、位置也可能變了
    const scheduleUpdate = () => {
      hasUnpatchedFont = true;
      scheduleAvatars();
      scheduleFonts();
    };
    // 這個節點在哪個終端機裡、是不是在它的列裡（不在任何終端機裡：xtermEl 是 null）。查過就記著：節點不會搬進別的終端機，
    // 而輸出中同一批節點（列、xterm 量字寬用的元素）每秒被改上萬次，每次都沿著上層找一遍就是最大的一筆開銷
    const OUTSIDE = { xtermEl: null, isRow: false };
    const places = new WeakMap();
    const placeOf = (node) => {
      const known = places.get(node);
      if (known) return known;
      const element = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
      const xtermEl = element?.closest('.xterm') ?? null;
      const place = xtermEl ? { xtermEl, isRow: Boolean(element.closest('.xterm-rows')) } : OUTSIDE;
      places.set(node, place);
      return place;
    };
    // 藏在後面的終端機（它的容器被設成 display: none）：看不到，吉祥物與頭像都不必管。只讀行內樣式，不量版面。
    // 藏著的終端機是一列一列畫的，背景的 agent 一直輸出時 xterm 照樣整個重畫，變動量比顯示中的那個還大
    const isPaneHidden = (xtermEl) => xtermEl.parentElement?.style.display === 'none';
    // 終端機裡面的變動分開看：輸出中每秒幾十批、上萬筆，不能每次都整頁重查
    // - 列被重畫（一列一列畫的終端機才有）：吉祥物會重新出現，只處理那一個終端機
    // - 其他（xterm 跟著游標搬輸入框、量字寬、畫布改大小、這裡自己改頭像的位置）：頭像由 onRender 與定時檢查負責，這裡只補還沒換的字型
    const onMutations = (records) => {
      const touched = records.map((record) => placeOf(record.target));
      if (touched.includes(OUTSIDE)) return scheduleUpdate();
      const redrawn = [...new Set(touched.filter(({ isRow }) => isRow).map(({ xtermEl }) => xtermEl))].filter((xtermEl) => !isPaneHidden(xtermEl));
      redrawn.forEach(hideMascotNow);
      if (redrawn.length > 0) scheduleAvatars();
      if (hasUnpatchedFont) scheduleFonts();
    };
    // 面板開關、切換 agent 是改 style／class，終端機輸出是改文字，三種都要看
    new MutationObserver(onMutations).observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ['style', 'class'],
    });
    window.addEventListener('resize', scheduleUpdate);
    window.__paEvery(() => shownTerminals().forEach(placeAvatar), AVATAR_REDRAW_MS);
    scheduleUpdate();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
