// 放進「頁面」iframe 最前面的橋接腳本（頁面面板 page-view.js 用）。
// iframe 是沒有 same-origin 的沙箱，頁面自己做不到下載、複製、列印，也不能跟外層溝通，所以這支腳本：
// - 攔下 navigator.clipboard.writeText／write（文字、圖片）、<a download>.click()（下載檔案）、window.print（列印），改成 postMessage 通知外層
// - 補上「下載 HTML」「複製成圖片」兩顆按鈕（頁面自己已經有就不動）
// - 藏起 skill 自己的「回覆」介面（回覆按鈕、已作答列、回覆對話框）與頁面標題上方的署名：
//   跟 Claude 說話改由外層面板底下的對話列負責；頁面上的選擇、評論、標註仍然記在頁面裡，外層送出時用 paGetReply 向頁面要（skill 的回覆文字）一起送
// - 標註工具：「✂ 截圖」把整個畫面畫成圖交給外層（paAnnotate），外層用 annotator.js 在原位框選、畫箭頭／文字…（Snipaste 式），
//   畫好的圖送回來（paAnnotated），這裡補上範圍中心的面板與節點；反白文字後按「💬 問 Claude」。
//   選到的東西（圖片、文字、所在面板與節點）用 paSelect 送給外層，由外層對話列附在要送給 Claude 的訊息裡
// - 訪客模式（分享出去的頁面，外層不是小程式）維持在頁面裡拖曳框選與「▢ 元素」
// 腳本在 iframe 裡執行，不能用外面的任何變數：寫成一個函式，轉成字串塞進頁面。截圖用的 html-to-image 另外先塞進去（見 withBridge）
// 掛在 window.__paPageBridge.withBridge({ html, librarySource })
// 分享出去給訪客的那一份（tunnels.rs）也用同一套標註工具：visitorScripts(librarySource) 給「訪客模式」——不攔剪貼簿、下載、列印、不加工具列按鈕，
// 選到的東西 postMessage 給自己（top 頁面的 parent 就是自己），由留言小工具（share-widget.js）收進留言、送回作者
(() => {
  const bridge = ({ isVisitor = false } = {}) => {
    // 留言小工具（share-widget.js）看這個決定要不要說明「✂ 框選」怎麼用
    if (isVisitor) window.__paVisitorAnnotate = true;
    const post = (message) => parent.postMessage(message, '*');
    const toBase64 = (blob) =>
      new Promise((resolve) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
        reader.readAsDataURL(blob);
      });
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const INJECTED = 'data-pa-injected';
    // 下載的 HTML 不要把這些腳本與補上的元件一起存進去
    const cleanHtml = () => {
      const copy = document.documentElement.cloneNode(true);
      copy.querySelectorAll(`script[data-pa-bridge], script[data-pa-bridge-lib], [${INJECTED}]`).forEach((node) => node.remove());
      return `<!doctype html>\n${copy.outerHTML}`;
    };
    const stripBridge = (html) => html.replace(/<script data-pa-bridge(?:-lib)?>[\s\S]*?<\/script>/g, '');

    // ---- 剪貼簿、下載、列印（訪客模式不攔：訪客自己的瀏覽器本來就能複製、下載） ----
    if (!isVisitor) {

    // 焦點在頁面裡時外層收不到按鍵：Ctrl+`（顯示／隱藏終端機）轉送出去
    document.addEventListener(
      'keydown',
      (event) => {
        if (!event.ctrlKey || event.altKey || event.shiftKey || event.metaKey || event.code !== 'Backquote') return;
        event.preventDefault();
        post({ paToggleTerminal: true });
      },
      true,
    );

    // 沙箱裡 ClipboardItem 與 isSecureContext 可能缺，補上讓頁面的「複製圖片」路徑走得通
    class BridgeClipboardItem {
      constructor(items) {
        this.items = items;
      }
      get types() {
        return Object.keys(this.items);
      }
      async getType(type) {
        return this.items[type];
      }
    }
    try {
      if (typeof window.ClipboardItem === 'undefined') window.ClipboardItem = BridgeClipboardItem;
      Object.defineProperty(window, 'isSecureContext', { value: true, configurable: true });
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: {
          writeText: async (text) => post({ paClipboard: String(text) }),
          write: async (items) => {
            for (const item of items) {
              const type = item.types.find((candidate) => candidate.startsWith('image/'));
              if (!type) continue;
              post({ paImage: await toBase64(await item.getType(type)), mime: type });
              return;
            }
          },
        },
      });
    } catch {
      // 改不了就維持頁面原本的行為（複製失敗）
    }

    const originalClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function click() {
      if (!this.hasAttribute('download') || !this.href) return originalClick.call(this);
      const name = this.getAttribute('download') || 'download';
      fetch(this.href)
        .then((response) => response.blob())
        .then(async (blob) => {
          const isHtml = blob.type.startsWith('text/html');
          const data = await toBase64(isHtml ? new Blob([stripBridge(await blob.text())], { type: blob.type }) : blob);
          post({ paDownload: { name, data } });
        });
    };
    window.print = () => post({ paPrint: true });
    }

    // ---- 藏起 skill 自己的回覆介面與署名；回覆文字改成外層要的時候才向頁面取 ----

    const hideStyle = document.createElement('style');
    hideStyle.setAttribute(INJECTED, '');
    hideStyle.textContent = '.am-btn--reply, .am-reply, .am-reply-bar, .am-colophon { display: none !important; }';
    document.head.append(hideStyle);

    // 打開（看不見的）回覆對話框，讀 skill 組好的回覆文字（「# Re: 標題」開頭，含決定、評論、標註），再關掉
    const getReply = async () => {
      const open = document.querySelector('[data-am="reply"]');
      if (!open) return '';
      open.click();
      await sleep(200);
      const copy = [...document.querySelectorAll('[data-am="copy-text"]')].find((button) => (button.dataset.text || '').startsWith('# Re:'));
      // skill 把組好的文字放在回覆對話框的文字框；早期做的頁面放在「複製」按鈕的 data-text
      const composed = document.querySelector('.am-reply textarea')?.value ?? '';
      const text = composed.startsWith('# Re:') ? composed : (copy?.dataset.text ?? '');
      [...document.querySelectorAll('.am-reply button')].find((button) => /關閉|Close/.test(button.textContent))?.click();
      return withoutRemarks(text);
    };
    window.addEventListener('message', async (event) => {
      if (event.source !== parent || !event.data?.paGetReply) return;
      post({ paReply: await getReply(), requestId: event.data.requestId });
    });
    // ---- 頁面自己的標註（answer-me-with-html 的 remark：紅底、建議／疑問…）----
    // 改放進「📌 標註」清單各自送：有變動就把清單交給外層（訪客模式是給留言小工具），回覆文字裡的那一段拿掉免得送兩次
    const replyUi = () => {
      try {
        return JSON.parse(document.querySelector('[data-am="reply"]')?.dataset.ui ?? '{}');
      } catch {
        return {};
      }
    };
    const withoutRemarks = (text) => {
      const heading = replyUi().remarks;
      const lines = text.split('\n');
      const start = heading ? lines.indexOf(`## ${heading}`) : -1;
      if (start < 0) return text;
      const end = lines.findIndex((line, index) => index > start && (line.startsWith('## ') || /^_.*_$/.test(line)));
      return [...lines.slice(0, start), ...(end < 0 ? [] : lines.slice(end))].join('\n').replace(/\n{3,}/g, '\n\n');
    };
    window.__paWithoutRemarks = withoutRemarks;
    const remarksNow = () => {
      const kinds = replyUi().kinds ?? {};
      return (window.__amRemarkData?.() ?? []).map((remark) => {
        const panel = remark.panel ? document.getElementById(`panel-${remark.panel}`) : null;
        return {
          panel: panel ? describe(panel).panel : null,
          quote: String(remark.quote ?? ''),
          kind: String(remark.kind ?? ''),
          kindLabel: String(kinds[remark.kind] ?? remark.kind ?? ''),
          note: String(remark.note ?? ''),
        };
      });
    };
    // 標註小視窗的批註框：Enter 直接儲存（外掛本來要 Ctrl+Enter），儲存後外掛自己會關掉視窗；Shift+Enter 照樣換行。
    // 還沒選種類時「儲存」是灰的，就什麼都不做
    document.addEventListener(
      'keydown',
      (event) => {
        if (event.key !== 'Enter' || event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
        const pop = event.target instanceof HTMLTextAreaElement ? event.target.closest('.am-remark-pop') : null;
        if (!pop) return;
        event.preventDefault();
        event.stopPropagation();
        const save = pop.querySelector('.am-remark-actions button');
        if (save && !save.disabled) save.click();
      },
      true,
    );
    const postRemarks = () => post({ paRemarks: remarksNow() });
    document.addEventListener('am-remark-change', postRemarks);
    // 從上次存的還原時不會發事件：頁面長好後先送一次
    document.addEventListener('DOMContentLoaded', () => setTimeout(postRemarks, 0));

    // 「已作答 N 項」那條現在藏起來了，把它的數字告訴外層，對話列才知道要不要顯示「頁面上的選擇」
    let lastCount = null;
    setInterval(() => {
      const bar = document.querySelector('.am-reply-bar');
      const count = bar && !bar.hidden ? (bar.querySelector('.am-reply-bar-count')?.textContent ?? '').trim() : '';
      if (count !== lastCount) {
        lastCount = count;
        post({ paReplyState: count });
      }
    }, 600);

    // ---- 標註工具 ----

    const pixelRatio = () => Math.min(2, window.devicePixelRatio || 1);
    const backgroundColor = () => {
      const color = getComputedStyle(document.body).backgroundColor;
      return !color || color === 'rgba(0, 0, 0, 0)' ? '#ffffff' : color;
    };
    const MIN_REGION_PX = 8;
    const isHostNode = (node) => node instanceof Element && node.hasAttribute(INJECTED);
    // 截圖時略過的元素：自己加的工具，以及沒有畫面的影片／canvas（藏起來、寬高 0）。
    // html-to-image 把它們畫成 data:, 這種空圖，載入失敗就整張截圖失敗（一般網站常有預先載好但藏起來的影片）
    const hasNoPicture = (node) => (node instanceof HTMLVideoElement || node instanceof HTMLCanvasElement) && (() => {
      const box = node.getBoundingClientRect();
      return box.width < 1 || box.height < 1;
    })();
    const skipInShot = (node) => !isHostNode(node) && !hasNoPicture(node);

    // 選到的東西在哪個面板、哪個節點、文字是什麼（給 Claude 看的結構資訊）
    const describe = (element) => {
      const panel = element.closest?.('.am-panel');
      const letter = panel?.querySelector('.am-panel-id')?.textContent.trim() ?? '';
      const title = (panel?.querySelector('.am-panel-head')?.textContent ?? '').replace(letter, '').trim();
      const node = element.closest?.('[data-key]');
      const text = (element.innerText ?? element.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 300);
      return { panel: panel ? { letter, title } : null, nodeKey: node?.getAttribute('data-key') ?? null, text };
    };

    // 把一個元素畫成 PNG（base64）；沒有 html-to-image 就回空字串，只送文字
    const imageOfElement = async (element) => {
      if (!window.htmlToImage) return '';
      const blob = await window.htmlToImage.toBlob(element, { pixelRatio: pixelRatio(), backgroundColor: backgroundColor(), filter: skipInShot });
      return blob ? toBase64(blob) : '';
    };

    // 框選一塊：把「目前看到的畫面」畫成圖再裁出選的範圍（rect 是視窗座標）。
    // 不能整頁畫：畫布變成整頁那麼大，vh 單位與 position: fixed／sticky 的東西（工具列、側邊導覽）都會跑到別的位置，
    // 凍結在畫面上的截圖就跟實際畫面對不起來（看起來像跑版）。所以畫布只開視窗那麼大，內容用負的 margin 捲到目前位置，
    // fixed 的東西照原本的視窗位置畫
    const imageOfRegion = async (rect) => {
      if (!window.htmlToImage) return '';
      const root = document.documentElement;
      const ratio = pixelRatio();
      const canvas = await window.htmlToImage.toCanvas(root, {
        pixelRatio: ratio,
        backgroundColor: backgroundColor(),
        width: window.innerWidth,
        height: window.innerHeight,
        style: { marginTop: `${-window.scrollY}px`, marginLeft: `${-window.scrollX}px` },
        filter: skipInShot,
      });
      const cropped = document.createElement('canvas');
      cropped.width = Math.max(1, Math.round(rect.width * ratio));
      cropped.height = Math.max(1, Math.round(rect.height * ratio));
      cropped.getContext('2d').drawImage(canvas, Math.round(rect.x * ratio), Math.round(rect.y * ratio), cropped.width, cropped.height, 0, 0, cropped.width, cropped.height);
      const blob = await new Promise((resolve) => cropped.toBlob(resolve, 'image/png'));
      return blob ? toBase64(blob) : '';
    };

    const sendSelection = (selection) => post({ paSelect: { ...selection, pageTitle: document.title } });

    // 小程式（非訪客）的 ✂：整個畫面畫成圖交給外層標註；外層畫好送回來時補上中心點的面板與節點
    const requestAnnotation = async () => {
      const image = await imageOfRegion({ x: 0, y: 0, width: window.innerWidth, height: window.innerHeight }).catch((error) => (console.warn('截圖失敗', error), ''));
      if (image) post({ paAnnotate: { image } });
    };
    if (!isVisitor) {
      window.addEventListener('message', (event) => {
        if (event.source !== parent) return;
        const annotated = event.data?.paAnnotated;
        if (typeof annotated?.image !== 'string' || !Number.isFinite(annotated.fx) || !Number.isFinite(annotated.fy)) return;
        const center = document.elementsFromPoint(annotated.fx * window.innerWidth, annotated.fy * window.innerHeight).find((node) => !isHostNode(node));
        sendSelection({ kind: 'region', image: annotated.image, ...(center ? describe(center) : { panel: null, nodeKey: null, text: '' }) });
      });
    }

    const initAnnotate = () => {
      const host = document.createElement('div');
      host.setAttribute(INJECTED, '');
      const root = host.attachShadow({ mode: 'open' });
      root.innerHTML = `<style>
        :host { all: initial; }
        .bar { position: fixed; right: 14px; bottom: 14px; display: flex; gap: 6px; padding: 6px; border-radius: 8px; background: #1e1e2eee; box-shadow: 0 2px 12px #0006; z-index: 2147483646; font: 13px system-ui, "Microsoft JhengHei", sans-serif; }
        button { cursor: pointer; padding: 5px 10px; color: #fff; background: #3a3a52; border: 1px solid #5a5a7a; border-radius: 5px; font: inherit; }
        button:hover, button[aria-pressed="true"] { background: #5b4bd5; border-color: #8b7bff; }
        .layer { position: fixed; inset: 0; display: none; cursor: crosshair; z-index: 2147483645; background: #00000022; touch-action: none; }
        .box { position: fixed; display: none; pointer-events: none; border: 2px solid #8b7bff; background: #8b7bff33; z-index: 2147483647; }
        .ask { position: fixed; z-index: 2147483647; display: none; }
        .hint { position: fixed; left: 50%; top: 12px; transform: translateX(-50%); display: none; padding: 5px 12px; border-radius: 6px; color: #fff; background: #1e1e2ecc; font: 13px system-ui, "Microsoft JhengHei", sans-serif; z-index: 2147483647; pointer-events: none; }
      </style>
      <div class="bar">${isVisitor
        ? '<button type="button" data-mode="region" title="拖曳框出一塊畫面，截成圖片附在留言裡">✂ 框選</button><button type="button" data-mode="element" title="點一個面板、節點或表格列，附在留言裡">▢ 元素</button>'
        : '<button type="button" data-annotate title="截圖標註：框出一塊畫面，可以畫箭頭、矩形、文字、編號、馬賽克，再送給 Claude">✂ 截圖</button>'}</div>
      <div class="layer"></div><div class="box"></div><button type="button" class="ask">${isVisitor ? '💬 留言問這段' : '💬 問 Claude'}</button><div class="hint"></div>`;
      document.documentElement.append(host);
      // 一般網站的框架重畫頁面時可能把工具列拿掉：不見了就放回去
      setInterval(() => {
        if (!host.isConnected) document.documentElement.append(host);
      }, 1000);
      const $ = (selector) => root.querySelector(selector);
      const layer = $('.layer');
      const box = $('.box');
      const ask = $('.ask');
      const hint = $('.hint');
      let mode = null;

      const showBox = (rect) => Object.assign(box.style, { display: 'block', left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.width}px`, height: `${rect.height}px` });
      const setMode = (next) => {
        mode = mode === next ? null : next;
        root.querySelectorAll('.bar button').forEach((button) => button.setAttribute('aria-pressed', String(button.dataset.mode === mode)));
        layer.style.display = mode === 'region' ? 'block' : 'none';
        box.style.display = 'none';
        hint.style.display = mode ? 'block' : 'none';
        // 選完一個不會自動關掉，可以連續標好幾個再一起送出；Esc 或再按一次按鈕才結束
        hint.textContent = mode === 'region' ? '拖曳框出要問的範圍，可以連續框好幾塊（Esc 結束）' : mode === 'element' ? '點面板、節點或表格列，可以連續點好幾個（Esc 結束）' : '';
      };
      root.querySelectorAll('.bar button[data-mode]').forEach((button) => button.addEventListener('click', () => setMode(button.dataset.mode)));
      root.querySelector('.bar button[data-annotate]')?.addEventListener('click', requestAnnotation);
      document.addEventListener('keydown', (event) => {
        if (event.key === 'Escape' && mode) setMode(mode);
      });

      // 框選：在蓋滿畫面的透明層上拖曳；放開後把整頁畫成圖再裁出範圍
      const rectOf = (a, b) => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), width: Math.abs(a.x - b.x), height: Math.abs(a.y - b.y) });
      let start = null;
      // pointer 事件：滑鼠、手指（手機上的訪客）都能拖
      layer.addEventListener('pointerdown', (event) => {
        layer.setPointerCapture(event.pointerId);
        start = { x: event.clientX, y: event.clientY };
        showBox(rectOf(start, start));
      });
      layer.addEventListener('pointermove', (event) => {
        if (start) showBox(rectOf(start, { x: event.clientX, y: event.clientY }));
      });
      layer.addEventListener('pointerup', async (event) => {
        if (!start) return;
        const rect = rectOf(start, { x: event.clientX, y: event.clientY });
        start = null;
        box.style.display = 'none';
        if (rect.width < MIN_REGION_PX || rect.height < MIN_REGION_PX) return;
        // 中心點底下的元素，當作「選在哪個面板、哪個節點」的線索
        const center = document.elementsFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2).find((node) => !isHostNode(node));
        const image = await imageOfRegion(rect).catch((error) => (console.warn('框選截圖失敗，只送位置與文字', error), ''));
        sendSelection({ kind: 'region', image, ...(center ? describe(center) : { panel: null, nodeKey: null, text: '' }) });
      });

      // 元素：滑鼠移過去高亮、點下去選中（點擊不再交給頁面原本的處理）
      // answer-me-with-html 的頁面選有意義的區塊；一般網站（轉送連接埠）滑鼠在哪個元素就選哪個
      const isAnswerPage = Boolean(document.querySelector('.am-panel, .am-toolbar'));
      const pickable = (target) => {
        if (!(target instanceof Element) || isHostNode(target) || target === document.documentElement || target === document.body) return null;
        return isAnswerPage ? target.closest('.am-node, tr, li, .am-panel-head, .am-ask-card, .am-panel') : target;
      };
      document.addEventListener(
        'mousemove',
        (event) => {
          if (mode !== 'element') return;
          const target = pickable(event.target);
          if (!target) return void (box.style.display = 'none');
          showBox(target.getBoundingClientRect());
        },
        true,
      );
      document.addEventListener(
        'click',
        async (event) => {
          if (mode !== 'element') return;
          const target = pickable(event.target);
          if (!target) return;
          event.preventDefault();
          event.stopPropagation();
          const image = await imageOfElement(target).catch((error) => (console.warn('元素截圖失敗，只送文字', error), ''));
          sendSelection({ kind: 'element', image, ...describe(target) });
        },
        true,
      );

      // 文字：反白後在旁邊出現「💬 問 Claude」，按了把選到的原文送出（手機長按反白不會有 mouseup，另外看 selectionchange）
      let selectionTimer = null;
      const onSelectionMaybeDone = () => {
        clearTimeout(selectionTimer);
        selectionTimer = setTimeout(() => {
          const selection = getSelection();
          const text = selection?.toString().trim() ?? '';
          if (!text || !selection.rangeCount || mode) return void (ask.style.display = 'none');
          const rect = selection.getRangeAt(0).getBoundingClientRect();
          Object.assign(ask.style, { display: 'block', left: `${Math.max(8, Math.min(rect.right, window.innerWidth - 130))}px`, top: `${Math.min(rect.bottom + 6, window.innerHeight - 40)}px` });
        }, isVisitor ? 400 : 10);
      };
      document.addEventListener('mouseup', onSelectionMaybeDone);
      if (isVisitor) document.addEventListener('selectionchange', onSelectionMaybeDone);
      document.addEventListener('pointerdown', (event) => {
        if (!event.composedPath().includes(ask)) ask.style.display = 'none';
      });
      ask.addEventListener('pointerdown', (event) => event.preventDefault());
      ask.addEventListener('click', () => {
        const selection = getSelection();
        const text = selection?.toString().trim() ?? '';
        if (!text) return;
        const anchor = selection.anchorNode instanceof Element ? selection.anchorNode : selection.anchorNode?.parentElement;
        sendSelection({ kind: 'text', image: '', ...(anchor ? describe(anchor) : { panel: null, nodeKey: null }), text });
        selection.removeAllRanges();
        ask.style.display = 'none';
      });
    };

    // ---- 工具列補按鈕、標註工具要等頁面長好才掛 ----

    document.addEventListener('DOMContentLoaded', () => {
      initAnnotate();
      const toolbar = document.querySelector('.am-toolbar');
      if (!toolbar || isVisitor) return;
      const isChinese = (document.documentElement.lang || '').startsWith('zh');
      const add = ({ marker, label, onClick }) => {
        if (toolbar.querySelector(`[${marker}]`)) return;
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'am-btn';
        button.setAttribute(marker, '');
        button.setAttribute(INJECTED, '');
        button.textContent = label;
        button.addEventListener('click', onClick);
        toolbar.append(button);
      };
      add({
        marker: 'data-am-download',
        label: isChinese ? '下載 HTML' : 'Download HTML',
        onClick: () => {
          const title = (document.title || 'page').trim() || 'page';
          toBase64(new Blob([cleanHtml()], { type: 'text/html' })).then((data) => post({ paDownload: { name: `${title}.html`, data } }));
        },
      });
      // 圖片本身交給頁面自己的匯出功能（匯出 → 複製為圖片），它的結果一樣會經過上面攔截的 clipboard.write
      add({
        marker: 'data-am-copy-png',
        label: isChinese ? '複製成圖片' : 'Copy as image',
        onClick: () => document.querySelector('[data-export="copy"]')?.click(),
      });
    });
  };

  const BRIDGE_SCRIPT = `<script data-pa-bridge>(${bridge.toString()})();<\/script>`;
  // 給分享出去的頁面（訪客模式）：html-to-image＋橋接腳本，由 tunnels.rs 插在 <head> 後面
  const visitorScripts = (librarySource) =>
    `${librarySource ? `<script data-pa-bridge-lib>${librarySource}<\/script>` : ''}<script data-pa-bridge>(${bridge.toString()})({ isVisitor: true });<\/script>`;

  // 插在 <head> 後面（沒有就 <html> 後面、再沒有就最前面）；放在 doctype 前面會讓頁面變成怪異模式。
  // librarySource 是 html-to-image 的原始碼（Rust 的 html_to_image_source），先於橋接腳本放進去
  const withBridge = ({ html, librarySource }) => {
    const library = librarySource ? `<script data-pa-bridge-lib>${librarySource}<\/script>` : '';
    const injected = `${library}${BRIDGE_SCRIPT}`;
    const anchor = /<head[^>]*>/i.exec(html) ?? /<html[^>]*>/i.exec(html);
    return anchor ? `${html.slice(0, anchor.index + anchor[0].length)}${injected}${html.slice(anchor.index + anchor[0].length)}` : `${injected}${html}`;
  };

  window.__paPageBridge = { withBridge, visitorScripts };
})();
