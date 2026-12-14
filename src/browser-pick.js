// 內建瀏覽器網頁裡的選取輔助（在瀏覽器的網頁裡執行，由小程式用 eval 注入，見 browser.rs）：
// - describeAt(fx, fy)：截圖標註（annotator.js）完成後，找範圍中心點底下的元素，給 Claude 一個「選在哪裡」的線索（browser_describe_point）
// - 框選備援：沒有原生截圖的平台（Mac）在網頁上蓋透明層拖曳出矩形，只回報位置與中心點元素（browser_pick）
// - Esc 取消。選完一次就自動關掉模式。結果用 browser_selection 指令交給小程式（外部網站只能呼叫這個指令與 browser_report）
// 用 shadow DOM 蓋在最上層，網頁自己的樣式與腳本碰不到；選取的動作期間先把自己藏起來再回報，免得截圖截到高亮框
(() => {
  if (window.__paPick) return;

  const invoke = (command, args) => window.__TAURI_INTERNALS__?.invoke(command, args);
  const MIN_REGION_PX = 8;
  const MAX_TEXT = 200;
  const MAX_HTML = 1500;
  const MAX_PATH_DEPTH = 8;
  const KEY_ATTRIBUTES = ['id', 'name', 'type', 'href', 'src', 'alt', 'title', 'aria-label', 'placeholder', 'role', 'data-testid', 'value'];

  const state = { id: null, mode: null };

  const host = document.createElement('div');
  host.style.cssText = 'all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none;';
  const root = host.attachShadow({ mode: 'open' });
  root.innerHTML = `<style>
    .layer { position: fixed; inset: 0; display: none; cursor: crosshair; background: #00000022; pointer-events: auto; }
    .box { position: fixed; display: none; pointer-events: none; border: 2px solid #8b7bff; background: #8b7bff33; box-sizing: border-box; }
    .hint { position: fixed; left: 50%; top: 10px; transform: translateX(-50%); display: none; padding: 5px 12px; border-radius: 6px; color: #fff; background: #1e1e2ee6; font: 13px system-ui, "Microsoft JhengHei", sans-serif; }
  </style><div class="layer"></div><div class="box"></div><div class="hint"></div>`;
  const layer = root.querySelector('.layer');
  const box = root.querySelector('.box');
  const hint = root.querySelector('.hint');

  const showBox = (rect) => Object.assign(box.style, { display: 'block', left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.width}px`, height: `${rect.height}px` });
  const sleepFrames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));

  const cssPath = (element) => {
    const parts = [];
    for (let node = element; node?.nodeType === 1 && parts.length < MAX_PATH_DEPTH; node = node.parentElement) {
      let part = node.tagName.toLowerCase();
      if (node.id) {
        parts.unshift(`${part}#${CSS.escape(node.id)}`);
        break;
      }
      part += [...node.classList].slice(0, 3).map((name) => `.${CSS.escape(name)}`).join('');
      const siblings = node.parentElement ? [...node.parentElement.children].filter((sibling) => sibling.tagName === node.tagName) : [];
      if (siblings.length > 1) part += `:nth-of-type(${siblings.indexOf(node) + 1})`;
      parts.unshift(part);
    }
    return parts.join(' > ');
  };

  // 給 Claude 看的元素資訊
  const describe = (element) => {
    const attributes = Object.fromEntries(KEY_ATTRIBUTES.map((name) => [name, element.getAttribute(name)]).filter(([, value]) => value));
    const classes = [...element.classList].join(' ');
    if (classes) attributes.class = classes;
    return {
      selector: cssPath(element),
      tag: element.tagName.toLowerCase(),
      text: (element.innerText ?? element.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, MAX_TEXT),
      attributes,
      html: element.outerHTML.slice(0, MAX_HTML),
      isHtmlTruncated: element.outerHTML.length > MAX_HTML,
    };
  };

  const viewport = () => ({ width: window.innerWidth, height: window.innerHeight });

  const report = (payload) => invoke('browser_selection', { id: state.id, payload: JSON.stringify({ url: location.href, title: document.title, viewport: viewport(), ...payload }) });

  const setMode = (next) => {
    state.mode = next;
    layer.style.display = next === 'region' ? 'block' : 'none';
    box.style.display = 'none';
    hint.style.display = next ? 'block' : 'none';
    hint.textContent = next === 'region' ? '拖曳框出要問的範圍（Esc 取消）' : '';
    host.style.pointerEvents = next === 'region' ? 'auto' : 'none';
  };

  // 結束模式並先藏起來，等畫面真的重畫過再回報（小程式收到才截圖）
  const finish = async (payload) => {
    setMode(null);
    await sleepFrames();
    report(payload);
  };

  // 框選
  let start = null;
  const rectBetween = (a, b) => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), width: Math.abs(a.x - b.x), height: Math.abs(a.y - b.y) });
  layer.addEventListener('mousedown', (event) => {
    start = { x: event.clientX, y: event.clientY };
    showBox(rectBetween(start, start));
  });
  layer.addEventListener('mousemove', (event) => {
    if (start) showBox(rectBetween(start, { x: event.clientX, y: event.clientY }));
  });
  layer.addEventListener('mouseup', (event) => {
    if (!start) return;
    const rect = rectBetween(start, { x: event.clientX, y: event.clientY });
    start = null;
    if (rect.width < MIN_REGION_PX || rect.height < MIN_REGION_PX) return void setMode('region');
    // 中心點底下的元素：給 Claude 一個「選在哪裡」的線索（這時透明層還在，要先藏起來才點得到網頁）
    layer.style.display = 'none';
    const center = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
    finish({ kind: 'region', rect, dom: center ? describe(center) : null });
  });

  document.addEventListener(
    'keydown',
    (event) => {
      if (event.key !== 'Escape' || !state.mode) return;
      event.preventDefault();
      setMode(null);
      report({ kind: 'cancel' });
    },
    true,
  );

  // fx、fy 是在畫面上的比例（0～1）：截圖跟網頁座標的縮放不一定一樣，用比例換算最穩
  const describeAt = (fx, fy) => {
    const element = document.elementFromPoint(fx * window.innerWidth, fy * window.innerHeight);
    return { url: location.href, title: document.title, dom: element && element !== host ? describe(element) : null };
  };

  // 小程式呼叫：start(id, 'region' | 'off')、describeAt(fx, fy)
  window.__paPick = {
    describeAt,
    start: (id, mode) => {
      state.id = id;
      if (!host.isConnected) document.documentElement.append(host);
      setMode(mode === 'off' ? null : mode);
    },
  };
})();
