// 圖片面板：置中的大面板，一批圖用 ← → 切換，agent 用 MCP 的 show_images 叫出來（desktop_ops.rs），
// 終端機 Ctrl+點圖片路徑、桌面截圖縮圖也走這裡。window.__paGallery.show({ items, index })，
// items 是 [{ path, label?, src? }]（有 src 就直接用，沒有就用 path 呼叫 image_preview 讀成 data URL）。
// - 兩種打開方式：
//   open：使用者自己打開的（Ctrl+點路徑、點縮圖、點徽章）。焦點直接移到面板，所有按鍵歸面板，關掉時還給原本的地方
//   show：agent 叫出來的。不搶焦點（使用者可能正在終端機打字），但鍵盤不必先點面板：Esc 隨時能關；
//   ← → 在面板跳出來後就能切圖，使用者在終端機打了別的字就把鍵盤還給終端機（點一下面板再拿回來）
// - 面板沒有擋住背景的遮罩（才不會擋到終端機），用右上角 ✕ 或 Esc 關閉
// - 一批兩張以上：底部一排縮圖，點哪張看哪張。縮圖捲到看得見才讀，讀進來在頁面裡縮小，只留小圖
// - 面板開著時又來一批新圖：頂部提示，使用者按了才換，不打斷正在看的那張
// - data URL 只在切到（含左右各預先載一張）才讀，最多留 MAX_CACHED 張；關掉面板就全部丟掉
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const PANEL_ID = 'pa-gallery';
  const MAX_CACHED = 5;
  const MAX_SCALE = 8;
  const ZOOM_STEP = 1.25;
  // 縮圖：長邊縮到這麼大（顯示 72×54，留一點給 2 倍螢幕）；同時最多讀這麼多張原圖，免得一批幾十張一起進記憶體
  const THUMB_PX = 160;
  const THUMB_QUALITY = 0.7;
  const MAX_THUMBS = 200;
  const THUMB_LOADS_AT_ONCE = 2;

  const css = `
    #${PANEL_ID} {
      position: fixed; z-index: 3150; top: 50%; left: 50%; transform: translate(-50%, -50%);
      width: min(1000px, 94vw); height: min(80vh, 820px); box-sizing: border-box;
      display: flex; flex-direction: column; gap: 8px; padding: 10px 12px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${PANEL_ID}[data-active="true"] { border-color: var(--color-accent, #5b4bd5); }
    #${PANEL_ID}:focus { outline: none; }
    #${PANEL_ID} .pa-gl-head { display: flex; align-items: center; gap: 10px; min-height: 28px; }
    #${PANEL_ID} .pa-gl-count { font-weight: 700; white-space: nowrap; }
    #${PANEL_ID} .pa-gl-name { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; cursor: copy; }
    #${PANEL_ID} .pa-gl-hint { font-size: 12px; color: var(--color-text-muted, #ffffff80); white-space: nowrap; }
    #${PANEL_ID} button { cursor: pointer; border: 0; color: inherit; font: inherit; background: var(--color-btn-bg, #3a3a52); }
    #${PANEL_ID} button:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    #${PANEL_ID} .pa-gl-close { padding: 2px 10px; }
    #${PANEL_ID} .pa-gl-fresh { padding: 6px 10px; background: var(--color-accent, #5b4bd5); color: #fff; font-weight: 600; }
    #${PANEL_ID} .pa-gl-stage { position: relative; flex: 1 1 auto; min-height: 0; overflow: hidden; display: flex; align-items: center; justify-content: center; background: #000; touch-action: none; }
    #${PANEL_ID} .pa-gl-stage img { max-width: 100%; max-height: 100%; object-fit: contain; user-select: none; -webkit-user-drag: none; cursor: grab; transform-origin: center; }
    #${PANEL_ID} .pa-gl-stage[data-dragging="true"] img { cursor: grabbing; }
    #${PANEL_ID} .pa-gl-note { position: absolute; color: var(--color-text-muted, #ffffffa0); text-align: center; padding: 0 16px; overflow-wrap: anywhere; }
    #${PANEL_ID} .pa-gl-arrow { position: absolute; top: 50%; transform: translateY(-50%); width: 44px; height: 72px; font-size: 24px; background: #000a; }
    #${PANEL_ID} .pa-gl-arrow:disabled { opacity: .25; cursor: default; }
    #${PANEL_ID} .pa-gl-prev { left: 6px; }
    #${PANEL_ID} .pa-gl-next { right: 6px; }
    #${PANEL_ID} .pa-gl-strip { flex: 0 0 auto; display: flex; gap: 6px; overflow-x: auto; padding-bottom: 4px; }
    #${PANEL_ID} .pa-gl-strip::before, #${PANEL_ID} .pa-gl-strip::after { content: ""; margin: auto; }
    #${PANEL_ID} .pa-gl-chip { flex: 0 0 auto; width: 76px; padding: 2px; display: flex; flex-direction: column; align-items: center; gap: 2px; outline: 2px solid transparent; }
    #${PANEL_ID} .pa-gl-chip[aria-current="true"] { background: var(--color-accent, #5b4bd5); color: #fff; outline-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-gl-thumb { width: 72px; height: 54px; background: #000; display: block; object-fit: contain; }
    #${PANEL_ID} .pa-gl-chip-text { max-width: 100%; font-size: 11px; line-height: 1.2; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  `;

  const make = ({ tag = 'div', className = '', text = '' } = {}) => Object.assign(document.createElement(tag), { className, textContent: text });
  const fileNameOf = (path) => String(path ?? '').split(/[\\/]/).pop() ?? '';

  const state = {
    items: [],
    index: 0,
    scale: 1,
    panX: 0,
    panY: 0,
    // ← → 現在歸面板（true）還是終端機（false）
    hasKeyboard: false,
    // 面板開著時送來、還沒被使用者接受的那一批
    pending: null,
    // path → data URL；Map 依插入順序，最舊的先丟
    cache: new Map(),
    // 來源（path 或 src）→ 縮小後的 data URL
    thumbs: new Map(),
    thumbWatcher: null,
    thumbQueue: [],
    thumbLoading: 0,
    // open 拿走焦點前，焦點原本在哪（通常是終端機）；關掉時還回去
    returnFocus: null,
    // 每次換張加一，載入完成時跟它比對，過期的結果不畫
    shown: 0,
    ui: null,
  };

  const remember = ({ key, src }) => {
    state.cache.delete(key);
    state.cache.set(key, src);
    while (state.cache.size > MAX_CACHED) state.cache.delete(state.cache.keys().next().value);
  };

  // 讀一張的 data URL（已有 src 或快取就直接用）；失敗丟例外
  const load = async (item) => {
    if (item.src) return item.src;
    const hit = state.cache.get(item.path);
    if (hit) return hit;
    const src = await invoke('image_preview', { path: item.path });
    remember({ key: item.path, src });
    return src;
  };

  // 把一張圖縮成長邊不超過 maxPx 的 data URL：原圖只在這裡經過一次，不留
  const shrink = async ({ src, maxPx }) => {
    const full = new Image();
    full.src = src;
    await full.decode();
    const ratio = Math.min(1, maxPx / Math.max(full.naturalWidth, full.naturalHeight));
    const canvas = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(full.naturalWidth * ratio)), height: Math.max(1, Math.round(full.naturalHeight * ratio)) });
    canvas.getContext('2d').drawImage(full, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL('image/webp', THUMB_QUALITY);
  };
  const sourceKeyOf = (item) => item.path || item.src;
  // 不留快取：給別的腳本（agent-images.js 的縮圖提示）用同一套縮圖，面板沒開時不該留東西在記憶體
  const thumbnailOf = async ({ item, maxPx }) => shrink({ src: item.src ?? state.cache.get(item.path) ?? (await invoke('image_preview', { path: item.path })), maxPx });
  // 縮圖列用的：留到面板關掉
  const stripThumbOf = async (item) => {
    const key = sourceKeyOf(item);
    const hit = state.thumbs.get(key);
    if (hit) return hit;
    const thumb = await thumbnailOf({ item, maxPx: THUMB_PX });
    if (!state.ui) return thumb;
    state.thumbs.set(key, thumb);
    while (state.thumbs.size > MAX_THUMBS) state.thumbs.delete(state.thumbs.keys().next().value);
    return thumb;
  };

  // 縮圖排隊讀：一次最多 THUMB_LOADS_AT_ONCE 張，面板關了或換了一批就不再畫
  const pumpThumbs = () => {
    while (state.thumbLoading < THUMB_LOADS_AT_ONCE && state.thumbQueue.length > 0) {
      const { item, image } = state.thumbQueue.shift();
      state.thumbLoading += 1;
      stripThumbOf(item)
        .then((thumb) => {
          if (image.isConnected) image.src = thumb;
        })
        // 讀不到的縮圖留黑底；點進去大圖那邊會說明原因
        .catch(() => {})
        .finally(() => {
          state.thumbLoading -= 1;
          pumpThumbs();
        });
    }
  };
  const watchThumb = ({ item, image }) => {
    const hit = state.thumbs.get(sourceKeyOf(item));
    if (hit) {
      image.src = hit;
      return;
    }
    state.thumbWatcher.observe(image);
    image.paItem = item;
  };

  const applyTransform = () => {
    const { image } = state.ui;
    image.style.transform = state.scale === 1 && !state.panX && !state.panY ? '' : `translate(${state.panX}px, ${state.panY}px) scale(${state.scale})`;
  };
  const resetView = () => Object.assign(state, { scale: 1, panX: 0, panY: 0 });

  // 以 (cx, cy)（相對舞台中心的座標）為中心縮放：縮放前後游標底下的點不動
  const zoomAt = ({ factor, cx = 0, cy = 0 }) => {
    const scale = Math.min(MAX_SCALE, Math.max(1, state.scale * factor));
    const ratio = scale / state.scale;
    if (ratio === 1) return;
    state.panX = scale === 1 ? 0 : cx - (cx - state.panX) * ratio;
    state.panY = scale === 1 ? 0 : cy - (cy - state.panY) * ratio;
    state.scale = scale;
    applyTransform();
  };

  // 0 鍵與雙擊：符合視窗 ↔ 原尺寸
  const toggleActualSize = () => {
    const { image } = state.ui;
    if (state.scale !== 1 || !image.clientWidth) {
      resetView();
    } else {
      state.scale = Math.min(MAX_SCALE, Math.max(1, image.naturalWidth / image.clientWidth));
    }
    applyTransform();
  };

  const paintChrome = () => {
    const { panel, count, name, prev, next, strip, fresh, hint } = state.ui;
    const item = state.items[state.index];
    count.textContent = `${state.index + 1} / ${state.items.length}`;
    const title = [item.label, fileNameOf(item.path)].filter(Boolean).join('　');
    name.textContent = title;
    name.title = item.path ? `${item.path}（點一下複製路徑）` : '';
    prev.disabled = state.index === 0;
    next.disabled = state.index === state.items.length - 1;
    panel.dataset.active = String(state.hasKeyboard);
    hint.textContent = state.hasKeyboard ? '← → 切換　+ − 縮放　0 原尺寸　Esc 關閉' : 'Esc 關閉　點一下面板可用 ← → 切換';
    fresh.hidden = !state.pending;
    if (state.pending) fresh.textContent = `有新的一批圖（${state.pending.items.length} 張）→ 查看`;
    // 只有一張就不顯示縮圖列；內容（哪幾張＋標籤）沒變就不重建
    const stripKey = state.items.length < 2 ? '' : state.items.map((entry, at) => `${at}:${entry.label ?? ''}:${entry.path ?? ''}`).join('|');
    if (strip.dataset.key !== stripKey) {
      strip.dataset.key = stripKey;
      state.thumbWatcher.disconnect();
      state.thumbQueue = [];
      strip.replaceChildren(
        ...(stripKey
          ? state.items.map((entry, at) => {
              const chip = make({ tag: 'button', className: 'pa-gl-chip' });
              chip.type = 'button';
              chip.title = [entry.label, fileNameOf(entry.path)].filter(Boolean).join('　');
              const thumb = make({ tag: 'img', className: 'pa-gl-thumb' });
              thumb.alt = '';
              thumb.draggable = false;
              chip.append(thumb, make({ tag: 'span', className: 'pa-gl-chip-text', text: entry.label || String(at + 1) }));
              chip.addEventListener('click', () => go(at));
              watchThumb({ item: entry, image: thumb });
              return chip;
            })
          : []),
      );
    }
    strip.hidden = !stripKey;
    [...strip.children].forEach((chip, at) => {
      const isCurrent = at === state.index;
      if (chip.getAttribute('aria-current') === String(isCurrent)) return;
      chip.setAttribute('aria-current', String(isCurrent));
      if (isCurrent) chip.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
    state.ui.live.textContent = `第 ${state.index + 1} 張，共 ${state.items.length} 張`;
  };

  const prefetch = (at) => {
    const item = state.items[at];
    if (item && !item.src && !state.cache.has(item.path)) load(item).catch(() => {});
  };

  const render = async () => {
    const { image, note } = state.ui;
    const item = state.items[state.index];
    const mine = (state.shown += 1);
    resetView();
    applyTransform();
    paintChrome();
    image.alt = item.label || fileNameOf(item.path);
    note.textContent = '載入中…';
    note.hidden = false;
    image.hidden = true;
    try {
      const src = await load(item);
      if (mine !== state.shown) return;
      image.src = src;
      image.hidden = false;
      note.hidden = true;
      // 預先載入左右各一張，切換時不用等
      prefetch(state.index - 1);
      prefetch(state.index + 1);
    } catch (error) {
      if (mine !== state.shown) return;
      note.textContent = `載入失敗：${window.__paUi?.friendlyError?.(error) ?? error}`;
    }
  };

  const go = (at) => {
    const target = Math.min(state.items.length - 1, Math.max(0, at));
    if (target === state.index) return;
    state.index = target;
    render();
  };

  const close = () => {
    // 焦點還在面板上（或沒有在任何地方）才還回去；使用者已經點到別處就不要搶
    const { returnFocus } = state;
    const isOurs = Boolean(state.ui?.panel.contains(document.activeElement)) || document.activeElement === document.body;
    document.getElementById(PANEL_ID)?.remove();
    if (returnFocus?.isConnected && isOurs) returnFocus.focus({ preventScroll: true });
    document.removeEventListener('keydown', onKey, true);
    document.removeEventListener('pointerdown', onPointerDown, true);
    // data URL 很大，關掉就全部丟掉，常駐成本是零
    state.thumbWatcher?.disconnect();
    Object.assign(state, { items: [], pending: null, ui: null, hasKeyboard: false, shown: state.shown + 1, thumbWatcher: null, thumbQueue: [], returnFocus: null });
    state.cache.clear();
    state.thumbs.clear();
  };

  const setKeyboard = (hasKeyboard) => {
    if (hasKeyboard === state.hasKeyboard) return;
    state.hasKeyboard = hasKeyboard;
    paintChrome();
  };

  // 點面板拿鍵盤，點到面板外面就還給終端機
  const onPointerDown = (event) => setKeyboard(Boolean(state.ui?.panel.contains(event.target)));

  const ALWAYS = { Escape: close };
  const flipKeys = () => ({ ArrowLeft: () => go(state.index - 1), ArrowRight: () => go(state.index + 1) });
  const viewKeys = () => ({
    Home: () => go(0),
    End: () => go(state.items.length - 1),
    0: toggleActualSize,
    '+': () => zoomAt({ factor: ZOOM_STEP }),
    '=': () => zoomAt({ factor: ZOOM_STEP }),
    '-': () => zoomAt({ factor: 1 / ZOOM_STEP }),
  });
  // 這個按鍵歸面板的話回要做的事（純判斷，不改狀態）：
  // - 別的輸入框（例如 Ctrl+P 面板）：全部留給它，連 Esc 也是（它要用 Esc 關自己）
  // - 終端機：Esc 一律關面板；← → 只在鍵盤還歸面板時切圖；數字、+ − 一定是要打進終端機的字
  // - 焦點不在任何輸入的地方：全部歸面板
  const actionFor = ({ key, place, hasKeyboard }) => {
    if (place === 'input') return null;
    if (place === 'terminal') return ALWAYS[key] ?? (hasKeyboard ? flipKeys()[key] : null) ?? null;
    return { ...ALWAYS, ...flipKeys(), ...viewKeys() }[key] ?? null;
  };
  const placeOf = (target) => {
    if (!(target instanceof Element)) return 'page';
    if (target.closest('.xterm')) return 'terminal';
    return target.closest('input, textarea, select, [contenteditable="true"]') ? 'input' : 'page';
  };

  const onKey = (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const place = placeOf(event.target);
    const action = actionFor({ key: event.key, place, hasKeyboard: state.hasKeyboard });
    if (!action) {
      // 在終端機打了別的字：使用者回去做事了，← → 還給終端機（修飾鍵本身不算）
      if (place === 'terminal' && !['Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) setKeyboard(false);
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    action();
  };

  const build = () => {
    const panel = make({});
    panel.id = PANEL_ID;
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-label', '圖片預覽');
    // 不搶焦點，所以不是真正的 modal
    panel.setAttribute('aria-modal', 'false');
    // 可以用程式給焦點（open），但不在 Tab 順序裡
    panel.tabIndex = -1;

    const count = make({ tag: 'span', className: 'pa-gl-count' });
    const name = make({ tag: 'span', className: 'pa-gl-name' });
    const hint = make({ tag: 'span', className: 'pa-gl-hint' });
    const closeButton = make({ tag: 'button', className: 'pa-gl-close', text: '✕' });
    closeButton.type = 'button';
    closeButton.setAttribute('aria-label', '關閉圖片預覽');
    const head = make({ className: 'pa-gl-head' });
    head.append(count, name, hint, closeButton);

    const fresh = make({ tag: 'button', className: 'pa-gl-fresh' });
    fresh.type = 'button';
    fresh.hidden = true;

    const stage = make({ className: 'pa-gl-stage' });
    const image = make({ tag: 'img' });
    image.draggable = false;
    const note = make({ className: 'pa-gl-note' });
    const prev = make({ tag: 'button', className: 'pa-gl-arrow pa-gl-prev', text: '‹' });
    const next = make({ tag: 'button', className: 'pa-gl-arrow pa-gl-next', text: '›' });
    [prev, next].forEach((button) => (button.type = 'button'));
    prev.setAttribute('aria-label', '上一張');
    next.setAttribute('aria-label', '下一張');
    stage.append(image, note, prev, next);

    const strip = make({ className: 'pa-gl-strip' });
    const live = make({});
    live.setAttribute('aria-live', 'polite');
    Object.assign(live.style, { position: 'absolute', width: '1px', height: '1px', overflow: 'hidden', clip: 'rect(0 0 0 0)' });

    panel.append(head, fresh, stage, strip, live);
    state.ui = { panel, count, name, hint, prev, next, strip, fresh, image, note, live, stage };
    // 縮圖捲到看得見（左右各多預備一點）才排進去讀
    state.thumbWatcher = new IntersectionObserver(
      (entries) => {
        entries
          .filter((entry) => entry.isIntersecting)
          .forEach((entry) => {
            state.thumbWatcher.unobserve(entry.target);
            state.thumbQueue.push({ item: entry.target.paItem, image: entry.target });
          });
        pumpThumbs();
      },
      { root: strip, rootMargin: '0px 200px' },
    );

    closeButton.addEventListener('click', close);
    prev.addEventListener('click', () => go(state.index - 1));
    next.addEventListener('click', () => go(state.index + 1));
    fresh.addEventListener('click', () => {
      const batch = state.pending;
      Object.assign(state, { pending: null, items: batch.items, index: batch.index });
      render();
    });
    name.addEventListener('click', () => {
      const path = state.items[state.index]?.path;
      if (path) navigator.clipboard?.writeText(path).catch(() => {});
    });

    // 滾輪以游標為中心縮放（要能 preventDefault，所以不能是 passive）
    stage.addEventListener(
      'wheel',
      (event) => {
        event.preventDefault();
        const box = stage.getBoundingClientRect();
        zoomAt({ factor: event.deltaY < 0 ? ZOOM_STEP : 1 / ZOOM_STEP, cx: event.clientX - box.left - box.width / 2, cy: event.clientY - box.top - box.height / 2 });
      },
      { passive: false },
    );
    image.addEventListener('dblclick', toggleActualSize);
    // 放大後拖曳平移
    image.addEventListener('pointerdown', (event) => {
      if (state.scale === 1) return;
      event.preventDefault();
      image.setPointerCapture(event.pointerId);
      stage.dataset.dragging = 'true';
      const start = { x: event.clientX - state.panX, y: event.clientY - state.panY };
      const move = (moveEvent) => {
        state.panX = moveEvent.clientX - start.x;
        state.panY = moveEvent.clientY - start.y;
        applyTransform();
      };
      const stop = () => {
        stage.dataset.dragging = 'false';
        image.removeEventListener('pointermove', move);
        image.removeEventListener('pointerup', stop);
        image.removeEventListener('pointercancel', stop);
      };
      image.addEventListener('pointermove', move);
      image.addEventListener('pointerup', stop);
      image.addEventListener('pointercancel', stop);
    });
    return panel;
  };

  // 整理成一批：丟掉沒有來源的，index 夾在範圍內
  const normalize = ({ items, index }) => {
    const list = (Array.isArray(items) ? items : []).filter((item) => item && (item.path || item.src));
    return { items: list, index: Math.min(Math.max(0, Number(index) || 0), Math.max(0, list.length - 1)) };
  };

  const show = (request) => {
    const batch = normalize(request);
    if (batch.items.length === 0) return false;
    // 已經開著：不換掉使用者正在看的，只在頂部提示
    if (state.ui) {
      state.pending = batch;
      paintChrome();
      return true;
    }
    // 一跳出來 ← → 就歸面板；使用者在終端機打了別的字才還回去（onKey）
    Object.assign(state, { items: batch.items, index: batch.index, pending: null, hasKeyboard: true });
    document.body.append(build());
    document.addEventListener('keydown', onKey, true);
    document.addEventListener('pointerdown', onPointerDown, true);
    render();
    return true;
  };

  // 使用者自己打開的：已經開著就直接換成這一批（是他要看的），並把焦點移到面板
  const open = (request) => {
    const batch = normalize(request);
    if (batch.items.length === 0) return false;
    if (state.ui) {
      Object.assign(state, { items: batch.items, index: batch.index, pending: null });
      render();
    } else {
      show(batch);
    }
    const focused = document.activeElement;
    if (!state.ui.panel.contains(focused)) state.returnFocus = focused;
    state.ui.panel.focus({ preventScroll: true });
    setKeyboard(true);
    return true;
  };

  window.__paGallery = { show, open, close, thumbnailOf };

  const start = () => document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
