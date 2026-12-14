// 截圖標註（Snipaste 式）：在一張凍結的截圖上原地框選範圍、拖邊角調整，再用工具列畫矩形、箭頭、畫筆、文字、編號、馬賽克，
// 完成後輸出「裁好、畫好」的 PNG。內建瀏覽器（主視窗與彈出視窗）與 HTML 頁面面板共用這一份。
// 用法：const result = await window.__paAnnotator.open({ image: Blob, area: { left, top, width, height } })
//   area 是截圖要蓋在畫面上的位置（CSS px），畫面看起來就像網頁凍結住了；
//   結果 { rect, fx, fy, png }：rect 是選的範圍（area 內的 CSS px），fx／fy 是範圍中心在截圖裡的比例（0～1，給呼叫端找中心點的元素），png 是 Blob；取消回 null
// 快捷鍵：R 矩形、A 箭頭、P 畫筆、T 文字、N 編號、M 馬賽克、Ctrl+Z 復原、Enter／雙擊完成、Esc／右鍵取消。
// 主視窗的根元素是 role="dialog"：browser.js 看到它蓋住網頁，會自動把原生網頁藏起來（不然原生網頁永遠蓋在最上面）。
(() => {
  if (window.__paAnnotator) return;

  const ROOT_ID = 'pa-annotator';
  const MIN_SELECTION_PX = 8;
  const HANDLE_PX = 10;
  const TOOLBAR_GAP_PX = 6;
  const TOOLBAR_HEIGHT_PX = 40;
  const MOSAIC_BLOCK_PX = 10;
  const MIN_SHAPE_PX = 3;
  const DIM = 'rgba(0, 0, 0, 0.45)';
  const ACCENT = '#8b7bff';
  const COLORS = ['#ff3b30', '#ffcc00', '#34c759', '#0a84ff', '#ffffff', '#111111'];
  const SIZES = [
    { value: 2, label: '細' },
    { value: 4, label: '中' },
    { value: 7, label: '粗' },
  ];
  const TOOLS = [
    { id: 'rect', icon: '▭', label: '矩形', key: 'r' },
    { id: 'arrow', icon: '↗', label: '箭頭', key: 'a' },
    { id: 'pen', icon: '✎', label: '畫筆', key: 'p' },
    { id: 'text', icon: 'T', label: '文字', key: 't' },
    { id: 'number', icon: '①', label: '編號', key: 'n' },
    { id: 'mosaic', icon: '▦', label: '馬賽克（蓋掉不想送出去的內容）', key: 'm' },
  ];
  // 8 個控制點：方向決定拖曳時改哪幾條邊
  const HANDLES = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
  const HANDLE_CURSOR = { nw: 'nwse-resize', se: 'nwse-resize', ne: 'nesw-resize', sw: 'nesw-resize', n: 'ns-resize', s: 'ns-resize', e: 'ew-resize', w: 'ew-resize' };

  const css = `
    #${ROOT_ID} { position: fixed; z-index: 2147483000; overflow: hidden; cursor: crosshair; user-select: none; outline: none; touch-action: none; }
    #${ROOT_ID}, #${ROOT_ID} * { box-sizing: border-box; font-family: "Segoe UI Variable Text", "Segoe UI", "SF Pro Text", -apple-system, "PingFang TC", "Microsoft JhengHei UI", "Noto Sans TC", system-ui, sans-serif; }
    #${ROOT_ID} > img, #${ROOT_ID} > canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
    #${ROOT_ID} .pa-an-dim { position: absolute; inset: 0; background: ${DIM}; pointer-events: none; }
    #${ROOT_ID} .pa-an-sel { position: absolute; border: 1px solid ${ACCENT}; box-shadow: 0 0 0 99999px ${DIM}; pointer-events: none; }
    #${ROOT_ID}[data-phase="edit"][data-tool=""] .pa-an-sel { cursor: move; }
    #${ROOT_ID} .pa-an-handle { position: absolute; width: ${HANDLE_PX}px; height: ${HANDLE_PX}px; margin: -${HANDLE_PX / 2}px 0 0 -${HANDLE_PX / 2}px; background: #fff; border: 1px solid ${ACCENT}; pointer-events: auto; }
    #${ROOT_ID} .pa-an-size { position: absolute; padding: 1px 6px; font-size: 12px; color: #fff; background: #000000b0; pointer-events: none; white-space: nowrap; }
    #${ROOT_ID} .pa-an-hint { position: absolute; left: 50%; top: 12px; transform: translateX(-50%); padding: 6px 14px; font-size: 13px; color: #fff; background: #1e1e2ee6; border: 1px solid #ffffff30; pointer-events: none; white-space: nowrap; }
    #${ROOT_ID} .pa-an-bar { position: absolute; display: flex; align-items: center; gap: 2px; height: ${TOOLBAR_HEIGHT_PX}px; padding: 4px; color: #fff; background: #1e1e2ef2; border: 1px solid #ffffff30; box-shadow: 0 2px 10px #0008; cursor: default; pointer-events: auto; }
    #${ROOT_ID} .pa-an-bar button { min-width: 30px; height: 30px; padding: 0 6px; cursor: pointer; font-size: 15px; line-height: 1; color: inherit; background: transparent; border: 1px solid transparent; }
    #${ROOT_ID} .pa-an-bar button:hover { background: #ffffff1a; }
    #${ROOT_ID} .pa-an-bar button[aria-pressed="true"] { background: #5b4bd5; border-color: ${ACCENT}; }
    #${ROOT_ID} .pa-an-bar button:focus-visible { outline: 2px solid ${ACCENT}; outline-offset: -2px; }
    #${ROOT_ID} .pa-an-bar button:disabled { opacity: .35; cursor: default; }
    #${ROOT_ID} .pa-an-sep { width: 1px; height: 20px; margin: 0 4px; background: #ffffff30; }
    #${ROOT_ID} .pa-an-color { min-width: 22px !important; width: 22px; height: 22px !important; padding: 0 !important; border: 2px solid #ffffff40 !important; }
    #${ROOT_ID} .pa-an-color[aria-pressed="true"] { border-color: #fff !important; outline: 1px solid ${ACCENT}; }
    #${ROOT_ID} .pa-an-dot { display: inline-block; border-radius: 50%; background: currentColor; vertical-align: middle; }
    #${ROOT_ID} .pa-an-done { color: #4cd964 !important; font-weight: 700; }
    #${ROOT_ID} .pa-an-cancel { color: #ff8a80 !important; }
    #${ROOT_ID} .pa-an-text { position: absolute; min-width: 40px; padding: 0 2px; border: 1px dashed #ffffffa0; background: #00000030; outline: none; pointer-events: auto; cursor: text; line-height: 1.2; font-weight: 700; }
  `;

  // ---- 純計算 ----

  const clamp = ({ value, min, max }) => Math.min(Math.max(value, min), max);
  const rectBetween = ({ a, b }) => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), width: Math.abs(a.x - b.x), height: Math.abs(a.y - b.y) });
  const isInside = ({ point, rect }) => point.x >= rect.x && point.x <= rect.x + rect.width && point.y >= rect.y && point.y <= rect.y + rect.height;
  const clampPoint = ({ point, rect }) => ({ x: clamp({ value: point.x, min: rect.x, max: rect.x + rect.width }), y: clamp({ value: point.y, min: rect.y, max: rect.y + rect.height }) });
  const fontPxOf = (size) => 14 + size * 2;
  const numberRadiusOf = (size) => 10 + size * 1.5;

  // 拖控制點：依方向改邊，再正規化（拖過頭會翻面）
  const resized = ({ rect, handle, point, bounds }) => {
    const p = clampPoint({ point, rect: bounds });
    const left = handle.includes('w') ? p.x : rect.x;
    const right = handle.includes('e') ? p.x : rect.x + rect.width;
    const top = handle.includes('n') ? p.y : rect.y;
    const bottom = handle.includes('s') ? p.y : rect.y + rect.height;
    return rectBetween({ a: { x: left, y: top }, b: { x: right, y: bottom } });
  };

  const moved = ({ rect, dx, dy, bounds }) => ({
    ...rect,
    x: clamp({ value: rect.x + dx, min: 0, max: bounds.width - rect.width }),
    y: clamp({ value: rect.y + dy, min: 0, max: bounds.height - rect.height }),
  });

  // 工具列放選取範圍下面靠右；下面放不下就放上面，上下都不行就放在範圍裡面的底部
  const toolbarPosition = ({ sel, bounds, width }) => {
    const left = clamp({ value: sel.x + sel.width - width, min: 4, max: Math.max(4, bounds.width - width - 4) });
    const below = sel.y + sel.height + TOOLBAR_GAP_PX;
    if (below + TOOLBAR_HEIGHT_PX <= bounds.height) return { left, top: below };
    const above = sel.y - TOOLBAR_GAP_PX - TOOLBAR_HEIGHT_PX;
    if (above >= 0) return { left, top: above };
    return { left, top: Math.max(0, sel.y + sel.height - TOOLBAR_HEIGHT_PX - TOOLBAR_GAP_PX) };
  };

  // ---- 畫圖（預覽與輸出共用）：view 把「area 的 CSS px」換成畫布像素 ----

  const toCanvas = ({ point, view }) => ({ x: (point.x - view.offsetX) * view.scale, y: (point.y - view.offsetY) * view.scale });

  const drawArrow = ({ ctx, from, to, width }) => {
    const angle = Math.atan2(to.y - from.y, to.x - from.x);
    const head = Math.max(10, width * 4);
    ctx.lineWidth = width;
    ctx.beginPath();
    ctx.moveTo(from.x, from.y);
    ctx.lineTo(to.x - Math.cos(angle) * head * 0.6, to.y - Math.sin(angle) * head * 0.6);
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(to.x, to.y);
    ctx.lineTo(to.x - head * Math.cos(angle - Math.PI / 7), to.y - head * Math.sin(angle - Math.PI / 7));
    ctx.lineTo(to.x - head * Math.cos(angle + Math.PI / 7), to.y - head * Math.sin(angle + Math.PI / 7));
    ctx.closePath();
    ctx.fill();
  };

  // 馬賽克：把那塊原圖縮成很小再放大（不平滑），用的是截圖本身的像素
  const drawMosaic = ({ ctx, shape, view, image, imageScale }) => {
    const rect = rectBetween({ a: shape.from, b: shape.to });
    if (rect.width < 1 || rect.height < 1) return;
    const columns = Math.max(1, Math.round(rect.width / MOSAIC_BLOCK_PX));
    const rows = Math.max(1, Math.round(rect.height / MOSAIC_BLOCK_PX));
    const tiny = Object.assign(document.createElement('canvas'), { width: columns, height: rows });
    tiny.getContext('2d').drawImage(image, rect.x * imageScale, rect.y * imageScale, rect.width * imageScale, rect.height * imageScale, 0, 0, columns, rows);
    const at = toCanvas({ point: { x: rect.x, y: rect.y }, view });
    ctx.save();
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(tiny, 0, 0, columns, rows, at.x, at.y, rect.width * view.scale, rect.height * view.scale);
    ctx.restore();
  };

  const drawShape = ({ ctx, shape, view, image, imageScale }) => {
    const width = shape.size * view.scale;
    ctx.strokeStyle = shape.color;
    ctx.fillStyle = shape.color;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    if (shape.type === 'mosaic') return drawMosaic({ ctx, shape, view, image, imageScale });
    if (shape.type === 'rect') {
      const rect = rectBetween({ a: toCanvas({ point: shape.from, view }), b: toCanvas({ point: shape.to, view }) });
      ctx.lineWidth = width;
      return ctx.strokeRect(rect.x, rect.y, rect.width, rect.height);
    }
    if (shape.type === 'arrow') return drawArrow({ ctx, from: toCanvas({ point: shape.from, view }), to: toCanvas({ point: shape.to, view }), width });
    if (shape.type === 'pen') {
      const points = shape.points.map((point) => toCanvas({ point, view }));
      ctx.lineWidth = width;
      ctx.beginPath();
      points.forEach((point, index) => (index ? ctx.lineTo(point.x, point.y) : ctx.moveTo(point.x, point.y)));
      return ctx.stroke();
    }
    if (shape.type === 'number') {
      const at = toCanvas({ point: shape.at, view });
      const radius = numberRadiusOf(shape.size) * view.scale;
      ctx.beginPath();
      ctx.arc(at.x, at.y, radius, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = shape.color === '#ffffff' || shape.color === '#ffcc00' ? '#111' : '#fff';
      ctx.font = `700 ${Math.round(radius * 1.15)}px "Segoe UI", system-ui, sans-serif`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      return ctx.fillText(String(shape.number), at.x, at.y + radius * 0.05);
    }
    if (shape.type === 'text') {
      const at = toCanvas({ point: shape.at, view });
      const fontPx = fontPxOf(shape.size) * view.scale;
      ctx.font = `700 ${fontPx}px "Segoe UI", "Microsoft JhengHei UI", "PingFang TC", system-ui, sans-serif`;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'top';
      // 描一圈對比色的邊，放在任何背景上都看得清楚
      ctx.lineWidth = Math.max(2, fontPx / 8);
      ctx.strokeStyle = shape.color === '#111111' ? '#ffffff' : '#000000a0';
      shape.text.split('\n').forEach((line, index) => {
        ctx.strokeText(line, at.x, at.y + index * fontPx * 1.2);
        ctx.fillText(line, at.x, at.y + index * fontPx * 1.2);
      });
    }
  };

  // ---- 互動 ----

  const open = ({ image, area }) =>
    new Promise((resolve) => {
      document.getElementById(ROOT_ID)?.remove();
      if (!document.getElementById(`${ROOT_ID}-style`)) document.head.append(Object.assign(document.createElement('style'), { id: `${ROOT_ID}-style`, textContent: css }));
      const bounds = { width: area.width, height: area.height };
      const url = URL.createObjectURL(image);
      const root = Object.assign(document.createElement('div'), { id: ROOT_ID, tabIndex: -1 });
      root.setAttribute('role', 'dialog');
      root.setAttribute('aria-label', '截圖標註：拖曳框出範圍，用工具列標註，Enter 完成、Esc 取消');
      Object.assign(root.style, { left: `${area.left}px`, top: `${area.top}px`, width: `${area.width}px`, height: `${area.height}px` });
      const img = Object.assign(document.createElement('img'), { src: url, alt: '', draggable: false });
      const canvas = document.createElement('canvas');
      const pixelRatio = window.devicePixelRatio || 1;
      canvas.width = Math.round(area.width * pixelRatio);
      canvas.height = Math.round(area.height * pixelRatio);
      const dim = Object.assign(document.createElement('div'), { className: 'pa-an-dim' });
      const sel = Object.assign(document.createElement('div'), { className: 'pa-an-sel' });
      const sizeLabel = Object.assign(document.createElement('div'), { className: 'pa-an-size' });
      const hint = Object.assign(document.createElement('div'), { className: 'pa-an-hint', textContent: '拖曳框出範圍（直接點一下＝整個畫面）・Esc 取消' });
      const handles = HANDLES.map((handle) => {
        const node = Object.assign(document.createElement('div'), { className: 'pa-an-handle' });
        node.dataset.handle = handle;
        node.style.cursor = HANDLE_CURSOR[handle];
        return node;
      });
      root.append(img, canvas, dim, sel, ...handles, sizeLabel, hint);

      const state = { phase: 'select', sel: null, shapes: [], draft: null, drag: null, tool: '', color: COLORS[0], size: SIZES[1].value, typing: null };
      const imageScale = () => img.naturalWidth / area.width;
      const numberCount = () => state.shapes.filter((shape) => shape.type === 'number').length;

      // 預覽：只畫在選取範圍裡（範圍外是暗的）
      const paint = () => {
        const ctx = canvas.getContext('2d');
        ctx.clearRect(0, 0, canvas.width, canvas.height);
        if (!state.sel || !img.naturalWidth) return;
        const view = { offsetX: 0, offsetY: 0, scale: pixelRatio };
        ctx.save();
        ctx.beginPath();
        ctx.rect(state.sel.x * pixelRatio, state.sel.y * pixelRatio, state.sel.width * pixelRatio, state.sel.height * pixelRatio);
        ctx.clip();
        [...state.shapes, ...(state.draft ? [state.draft] : [])].forEach((shape) => drawShape({ ctx, shape, view, image: img, imageScale: imageScale() }));
        ctx.restore();
      };

      const bar = Object.assign(document.createElement('div'), { className: 'pa-an-bar' });
      bar.setAttribute('role', 'toolbar');
      bar.setAttribute('aria-label', '標註工具');
      const barButton = ({ text, title, className = '', onClick }) => {
        const node = Object.assign(document.createElement('button'), { type: 'button', textContent: text, title, className });
        node.setAttribute('aria-label', title);
        node.addEventListener('click', (event) => {
          event.stopPropagation();
          onClick();
        });
        return node;
      };
      const toolButtons = TOOLS.map((tool) => {
        const node = barButton({ text: tool.icon, title: `${tool.label}（${tool.key.toUpperCase()}）`, onClick: () => setTool(state.tool === tool.id ? '' : tool.id) });
        node.dataset.tool = tool.id;
        return node;
      });
      const colorButtons = COLORS.map((color) => {
        const node = barButton({ text: '', title: `顏色 ${color}`, className: 'pa-an-color', onClick: () => setStyle({ color }) });
        node.style.background = color;
        node.dataset.color = color;
        return node;
      });
      const sizeButtons = SIZES.map((size) => {
        const node = barButton({ text: '', title: `粗細：${size.label}`, onClick: () => setStyle({ size: size.value }) });
        node.append(Object.assign(document.createElement('span'), { className: 'pa-an-dot' }));
        Object.assign(node.firstChild.style, { width: `${size.value + 3}px`, height: `${size.value + 3}px` });
        node.dataset.size = String(size.value);
        return node;
      });
      const undoButton = barButton({ text: '↶', title: '復原（Ctrl+Z）', onClick: () => undo() });
      const separator = () => Object.assign(document.createElement('span'), { className: 'pa-an-sep' });
      bar.append(
        ...toolButtons,
        separator(),
        ...colorButtons,
        separator(),
        ...sizeButtons,
        separator(),
        undoButton,
        barButton({ text: '✕', title: '取消（Esc）', className: 'pa-an-cancel', onClick: () => finish(null) }),
        barButton({ text: '✓', title: '完成（Enter）', className: 'pa-an-done', onClick: () => done() }),
      );
      root.append(bar);

      const render = () => {
        root.dataset.phase = state.phase;
        root.dataset.tool = state.tool;
        const hasSel = Boolean(state.sel);
        dim.style.display = hasSel ? 'none' : 'block';
        sel.style.display = hasSel ? 'block' : 'none';
        hint.style.display = state.phase === 'select' && !state.drag ? 'block' : 'none';
        const showEdit = state.phase === 'edit';
        bar.style.display = showEdit ? 'flex' : 'none';
        handles.forEach((node) => (node.style.display = showEdit && !state.tool && state.shapes.length === 0 ? 'block' : 'none'));
        if (hasSel) {
          const { x, y, width, height } = state.sel;
          Object.assign(sel.style, { left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` });
          const spots = { nw: [x, y], n: [x + width / 2, y], ne: [x + width, y], e: [x + width, y + height / 2], se: [x + width, y + height], s: [x + width / 2, y + height], sw: [x, y + height], w: [x, y + height / 2] };
          handles.forEach((node) => Object.assign(node.style, { left: `${spots[node.dataset.handle][0]}px`, top: `${spots[node.dataset.handle][1]}px` }));
          const scale = imageScale() || 1;
          sizeLabel.textContent = `${Math.round(width * scale)} × ${Math.round(height * scale)}`;
          Object.assign(sizeLabel.style, { display: 'block', left: `${x}px`, top: `${y >= 22 ? y - 22 : y + 4}px` });
        } else sizeLabel.style.display = 'none';
        if (showEdit) {
          const position = toolbarPosition({ sel: state.sel, bounds, width: bar.offsetWidth || 520 });
          Object.assign(bar.style, { left: `${position.left}px`, top: `${position.top}px` });
        }
        toolButtons.forEach((node) => node.setAttribute('aria-pressed', String(node.dataset.tool === state.tool)));
        colorButtons.forEach((node) => node.setAttribute('aria-pressed', String(node.dataset.color === state.color)));
        sizeButtons.forEach((node) => node.setAttribute('aria-pressed', String(Number(node.dataset.size) === state.size)));
        sizeButtons.forEach((node) => (node.style.color = state.color));
        undoButton.disabled = state.shapes.length === 0;
        root.style.cursor = state.phase === 'select' || state.tool ? (state.tool === 'text' ? 'text' : 'crosshair') : 'default';
        paint();
      };

      const setTool = (tool) => {
        commitText();
        state.tool = tool;
        render();
      };
      const setStyle = (change) => {
        Object.assign(state, change);
        if (state.typing) Object.assign(state.typing.node.style, { color: state.color, fontSize: `${fontPxOf(state.size)}px` });
        render();
      };
      const undo = () => {
        if (state.typing) return cancelText();
        state.shapes = state.shapes.slice(0, -1);
        render();
      };

      // ---- 文字：點一下出現輸入框，Enter 寫上去（Shift+Enter 換行），Esc 不要 ----
      const startText = (point) => {
        commitText();
        const node = Object.assign(document.createElement('div'), { className: 'pa-an-text', contentEditable: 'plaintext-only' });
        Object.assign(node.style, { left: `${point.x}px`, top: `${point.y}px`, color: state.color, fontSize: `${fontPxOf(state.size)}px` });
        node.addEventListener('pointerdown', (event) => event.stopPropagation());
        root.append(node);
        state.typing = { node, at: point };
        node.focus();
      };
      function commitText() {
        if (!state.typing) return;
        const text = state.typing.node.innerText.replace(/\n+$/, '');
        if (text.trim()) state.shapes = [...state.shapes, { type: 'text', at: state.typing.at, text, color: state.color, size: state.size }];
        state.typing.node.remove();
        state.typing = null;
        root.focus();
        render();
      }
      function cancelText() {
        state.typing?.node.remove();
        state.typing = null;
        root.focus();
        render();
      }

      // ---- 指標 ----
      const pointOf = (event) => {
        const box = root.getBoundingClientRect();
        return { x: clamp({ value: event.clientX - box.left, min: 0, max: bounds.width }), y: clamp({ value: event.clientY - box.top, min: 0, max: bounds.height }) };
      };

      const onPointerDown = (event) => {
        if (event.button === 2) return;
        if (event.target.closest?.('.pa-an-bar, .pa-an-text')) return;
        event.preventDefault();
        const point = pointOf(event);
        commitText();
        root.setPointerCapture(event.pointerId);
        if (state.phase === 'select') {
          state.drag = { kind: 'new', start: point };
          state.sel = { x: point.x, y: point.y, width: 0, height: 0 };
          return render();
        }
        const handle = event.target.dataset?.handle;
        if (handle) {
          state.drag = { kind: 'resize', handle };
          return;
        }
        const isInSel = isInside({ point, rect: state.sel });
        if (state.tool && isInSel) {
          if (state.tool === 'text') return void (state.drag = null, startText(point));
          if (state.tool === 'number') {
            state.shapes = [...state.shapes, { type: 'number', at: point, number: numberCount() + 1, color: state.color, size: state.size }];
            return render();
          }
          state.drag = { kind: 'draw' };
          state.draft = state.tool === 'pen' ? { type: 'pen', points: [point], color: state.color, size: state.size } : { type: state.tool, from: point, to: point, color: state.color, size: state.size };
          return render();
        }
        // 還沒畫東西時：範圍裡拖＝搬移，範圍外拖＝重新框
        if (state.shapes.length > 0) return;
        if (isInSel && !state.tool) {
          state.drag = { kind: 'move', last: point };
          return;
        }
        state.phase = 'select';
        state.drag = { kind: 'new', start: point };
        state.sel = { x: point.x, y: point.y, width: 0, height: 0 };
        render();
      };

      const onPointerMove = (event) => {
        if (!state.drag) return;
        const point = pointOf(event);
        const { drag } = state;
        if (drag.kind === 'new') state.sel = rectBetween({ a: drag.start, b: point });
        if (drag.kind === 'resize') state.sel = resized({ rect: state.sel, handle: drag.handle, point, bounds: { x: 0, y: 0, ...bounds } });
        if (drag.kind === 'move') {
          state.sel = moved({ rect: state.sel, dx: point.x - drag.last.x, dy: point.y - drag.last.y, bounds });
          drag.last = point;
        }
        if (drag.kind === 'draw' && state.draft) {
          const inside = clampPoint({ point, rect: state.sel });
          state.draft = state.draft.type === 'pen' ? { ...state.draft, points: [...state.draft.points, inside] } : { ...state.draft, to: inside };
        }
        render();
      };

      const isTooSmall = (shape) => {
        if (shape.type === 'pen') return shape.points.length < 2;
        return Math.abs(shape.to.x - shape.from.x) < MIN_SHAPE_PX && Math.abs(shape.to.y - shape.from.y) < MIN_SHAPE_PX;
      };

      const onPointerUp = () => {
        const { drag } = state;
        state.drag = null;
        if (!drag) return;
        if (drag.kind === 'new') {
          // 點一下沒拖＝整個畫面
          const isTiny = state.sel.width < MIN_SELECTION_PX || state.sel.height < MIN_SELECTION_PX;
          state.sel = isTiny ? { x: 0, y: 0, ...bounds } : state.sel;
          state.phase = 'edit';
        }
        if (drag.kind === 'resize' && (state.sel.width < MIN_SELECTION_PX || state.sel.height < MIN_SELECTION_PX)) state.sel = { ...state.sel, width: Math.max(state.sel.width, MIN_SELECTION_PX), height: Math.max(state.sel.height, MIN_SELECTION_PX) };
        if (drag.kind === 'draw' && state.draft) {
          if (!isTooSmall(state.draft)) state.shapes = [...state.shapes, state.draft];
          state.draft = null;
        }
        render();
      };

      // ---- 完成：裁出範圍、把標註畫上去（用截圖原本的解析度） ----
      const compose = () =>
        new Promise((done) => {
          const scale = imageScale();
          const { x, y, width, height } = state.sel;
          const out = Object.assign(document.createElement('canvas'), { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) });
          const ctx = out.getContext('2d');
          ctx.drawImage(img, x * scale, y * scale, width * scale, height * scale, 0, 0, out.width, out.height);
          const view = { offsetX: x, offsetY: y, scale };
          state.shapes.forEach((shape) => drawShape({ ctx, shape, view, image: img, imageScale: scale }));
          out.toBlob(done, 'image/png');
        });

      const done = async () => {
        if (state.phase !== 'edit' || !state.sel) return;
        commitText();
        const png = await compose();
        const { x, y, width, height } = state.sel;
        finish({ rect: { ...state.sel }, fx: (x + width / 2) / bounds.width, fy: (y + height / 2) / bounds.height, png });
      };

      const onKey = (event) => {
        if (state.typing) {
          if (event.key === 'Escape') {
            event.preventDefault();
            cancelText();
          } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
            event.preventDefault();
            commitText();
          }
          event.stopPropagation();
          return;
        }
        event.stopPropagation();
        if (event.key === 'Escape') return void (event.preventDefault(), finish(null));
        if (event.key === 'Enter') return void (event.preventDefault(), done());
        if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') return void (event.preventDefault(), undo());
        if (state.phase !== 'edit' || event.ctrlKey || event.metaKey || event.altKey) return;
        const tool = TOOLS.find((item) => item.key === event.key.toLowerCase());
        if (tool) {
          event.preventDefault();
          setTool(state.tool === tool.id ? '' : tool.id);
        }
      };

      const onContextMenu = (event) => {
        event.preventDefault();
        finish(null);
      };
      const onDoubleClick = (event) => {
        if (state.phase === 'edit' && !state.tool && isInside({ point: pointOf(event), rect: state.sel })) done();
      };

      const finish = (result) => {
        window.removeEventListener('keydown', onKey, true);
        root.remove();
        URL.revokeObjectURL(url);
        resolve(result);
      };

      root.addEventListener('pointerdown', onPointerDown);
      root.addEventListener('pointermove', onPointerMove);
      root.addEventListener('pointerup', onPointerUp);
      root.addEventListener('pointercancel', onPointerUp);
      root.addEventListener('contextmenu', onContextMenu);
      root.addEventListener('dblclick', onDoubleClick);
      window.addEventListener('keydown', onKey, true);
      document.body.append(root);
      img.decode().catch(() => {}).finally(() => {
        render();
        root.focus();
      });
    });

  window.__paAnnotator = Object.freeze({ open });
})();
