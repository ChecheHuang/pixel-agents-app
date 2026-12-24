// 分享出去的頁面（tunnels.rs 的小伺服器回給訪客的那一份）最後面加上的留言小工具。
// - 訪客按右下角的「💬 留言給作者」寫幾句話送出，POST 到同一個網址的 /__pixel-agents/feedback，由工坊收下來給作者看。
// - 跟 answer-me-with-html 的頁面接軌：那種頁面本來就有選項、每個面板的評論欄，原本的「複製回覆」是給作者自己貼回 Claude 用的，
//   訪客用不到，所以藏起來；改成送出留言時，把訪客在頁面上的選擇與評論（skill 組好的「# Re: 標題」回覆文字）一起附上。
// - 頁面上有跟作者 app 一樣的「✂ 框選」「▢ 元素」、反白文字「💬 留言問這段」（page-bridge.js 的訪客模式，postMessage 給自己）：
//   選到的東西（截圖、所在面板、原文）收進另一個獨立的「📌 標註」面板，每一則可以寫一句說明、各自送出，也可以全部一起送；
//   作者那邊看得到截圖與說明、也能直接貼給 Claude。
// - 兩個面板同時只開一個；點面板外面就收起來。
// 這段只存在於「送給訪客的那一份」，不會寫進頁面檔案。
(() => {
  const MAX_TEXT = 2000;
  const MAX_NAME = 40;
  const REPLY_WAIT_MS = 200;
  const COUNT_POLL_MS = 600;
  // 伺服器一則留言最多收幾個標註（tunnels.rs 的 MAX_FEEDBACK_ATTACHMENTS）：「全部送出」超過就分幾則送
  const MAX_ATTACHMENTS_PER_POST = 5;
  const MAX_ANNOTATIONS = 30;
  const MAX_NOTE = 1000;
  const REATTACH_MS = 1000;
  const KIND_LABEL = { region: '✂ 框選', element: '▢ 元素', text: '❝ 文字', image: '📷 截圖' };
  // 留言裡貼上的截圖：一則留言最多幾張；太大的縮小到長邊 MAX_PASTE_SIDE_PX，還是超過伺服器的上限（base64 3 MB）就再縮
  const MAX_PASTED_IMAGES = 5;
  const MAX_PASTE_SIDE_PX = 1600;
  const MAX_IMAGE_BASE64_CHARS = 3 * 1024 * 1024;
  const SHRINK_STEP = 0.7;

  const css = `
    .am-btn--reply, .am-reply, .am-reply-bar, .am-colophon { display: none !important; }
    #pa-share-fab, #pa-share-box, #pa-share-box *, #pa-anno-fab, #pa-anno-box, #pa-anno-box * { box-sizing: border-box; font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; }
    #pa-share-fab { position: fixed; right: 18px; bottom: 64px; z-index: 2147483646; padding: 10px 16px; border: 0; border-radius: 999px; cursor: pointer; color: #fff; background: #5b4bd5; box-shadow: 0 4px 14px #0006; }
    #pa-anno-fab { position: fixed; right: 18px; bottom: 112px; z-index: 2147483646; display: none; padding: 8px 14px; border: 0; border-radius: 999px; cursor: pointer; color: #fff; background: #2f8f6b; box-shadow: 0 4px 14px #0006; }
    #pa-anno-fab[data-count] { display: block; }
    #pa-share-box, #pa-anno-box { position: fixed; right: 18px; bottom: 160px; max-height: calc(100vh - 140px); overflow: auto; z-index: 2147483646; width: min(360px, calc(100vw - 36px)); display: none; flex-direction: column; gap: 8px; padding: 14px; border-radius: 12px; color: #1b1b2a; background: #fff; box-shadow: 0 8px 30px #0007; }
    #pa-share-box[data-open="true"], #pa-anno-box[data-open="true"] { display: flex; }
    #pa-share-box input, #pa-share-box textarea, #pa-anno-box input { width: 100%; padding: 8px; border: 1px solid #c9c9d6; border-radius: 6px; color: inherit; background: #fff; }
    #pa-share-box textarea { min-height: 110px; resize: vertical; }
    #pa-share-pasted { display: flex; flex-wrap: wrap; gap: 6px; }
    #pa-share-pasted:empty { display: none; }
    .pa-share-shot { position: relative; }
    .pa-share-shot img { display: block; height: 64px; max-width: 120px; object-fit: cover; border: 1px solid #c9c9d6; border-radius: 4px; }
    .pa-share-shot button { position: absolute; top: -6px; right: -6px; width: 20px; height: 20px; padding: 0; border: 0; border-radius: 50%; cursor: pointer; color: #fff; background: #555; font-size: 11px; line-height: 20px; }
    #pa-share-box button, #pa-anno-box button { padding: 8px; border: 0; border-radius: 6px; cursor: pointer; color: #fff; background: #5b4bd5; }
    #pa-share-box button:disabled, #pa-anno-box button:disabled { opacity: .5; cursor: default; }
    #pa-share-answers { font-size: 12px; color: #3d3d8f; }
    #pa-share-note, #pa-anno-note { min-height: 18px; font-size: 12px; color: #555; }
    #pa-anno-box h4 { margin: 0; font-size: 14px; }
    .pa-anno { display: flex; gap: 8px; padding: 6px; border: 1px solid #c9c9d6; border-radius: 6px; background: #f4f4fa; }
    .pa-anno img { flex: none; width: 56px; height: 42px; object-fit: cover; border-radius: 3px; }
    .pa-anno-body { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
    .pa-anno-label { font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #pa-anno-box .pa-anno input { padding: 5px 6px; font-size: 13px; }
    .pa-anno-actions { display: flex; gap: 6px; }
    #pa-anno-box .pa-anno-actions button { flex: 1; padding: 4px 6px; font-size: 12px; }
    #pa-anno-box .pa-anno-actions button.pa-anno-remove { flex: none; color: #555; background: transparent; }
    #pa-share-tip { font-size: 12px; color: #666; }
  `;
  const make = (tag, props) => Object.assign(document.createElement(tag), props);
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // answer-me-with-html 的頁面：打開（看不見的）回覆對話框，讀 skill 組好的回覆文字，再關掉。不是那種頁面就回空字串
  const pageAnswers = async () => {
    const open = document.querySelector('[data-am="reply"]');
    if (!open) return '';
    open.click();
    await sleep(REPLY_WAIT_MS);
    const copy = [...document.querySelectorAll('[data-am="copy-text"]')].find((button) => (button.dataset.text || '').startsWith('# Re:'));
    // skill 把組好的文字放在回覆對話框的文字框；早期做的頁面放在「複製」按鈕的 data-text
    const composed = document.querySelector('.am-reply textarea')?.value ?? '';
    const text = composed.startsWith('# Re:') ? composed : (copy?.dataset.text ?? '');
    [...document.querySelectorAll('.am-reply button')].find((button) => /關閉|Close/.test(button.textContent))?.click();
    // 頁面自己的標註改在「📌 標註」各自送，回覆文字裡的那一段拿掉（page-bridge.js 訪客模式提供）
    return window.__paWithoutRemarks?.(text) ?? text;
  };
  // 頁面上已作答幾項（skill 的「已作答 N 項」那條被藏起來了，這裡顯示在留言框裡）
  const answeredCount = () => {
    const bar = document.querySelector('.am-reply-bar');
    return bar && !bar.hidden ? (bar.querySelector('.am-reply-bar-count')?.textContent ?? '').trim() : '';
  };

  const whereOf = (item) => [item.panel ? `面板 ${item.panel.letter}「${item.panel.title}」` : '', item.nodeKey ? `「${item.nodeKey}」` : ''].filter(Boolean).join('・');
  const labelOf = (item) => [KIND_LABEL[item.kind], whereOf(item), item.kind === 'text' ? `「${item.text.slice(0, 20)}」` : ''].filter(Boolean).join(' ');
  // 頁面自己的標註（answer-me-with-html 的 remark）：用面板、引文、種類、批註認同一處；改了批註就算新的、可以再送
  const remarkSignature = (remark) => JSON.stringify([remark.panel?.letter ?? '', remark.quote, remark.kind, remark.note]);
  const remarkLabelOf = (remark) => [`📝 ${remark.kindLabel}`, whereOf(remark), `「${remark.quote.slice(0, 24)}${remark.quote.length > 24 ? '…' : ''}」`].filter(Boolean).join(' ');
  // 送給伺服器的格式：當成一個 kind 為 remark 的附件，種類放在說明前面
  const remarkAttachment = (remark) => ({ kind: 'remark', image: '', text: remark.quote, panel: remark.panel, nodeKey: '', note: [remark.kindLabel, remark.note.trim()].filter(Boolean).join('：') });
  // 跟連接埠代理（port_proxy.rs 的 FEEDBACK_PATH）同一個路徑，免得撞到被分享的服務自己的 /feedback；url 是訪客當時在哪一頁
  const FEEDBACK_URL = '/__pixel-agents/feedback';
  const postFeedback = async (payload) => {
    const response = await fetch(FEEDBACK_URL, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ ...payload, url: `${location.pathname}${location.search}` }) });
    if (!response.ok) throw new Error(String(response.status));
  };
  const chunksOf = (list, size) => Array.from({ length: Math.ceil(list.length / size) }, (_, index) => list.slice(index * size, (index + 1) * size));

  const start = () => {
    document.head.append(make('style', { textContent: css }));
    const hasAnnotate = () => Boolean(window.__paVisitorAnnotate);

    // ---- 留言給作者 ----
    const fab = make('button', { id: 'pa-share-fab', type: 'button', textContent: '💬 留言給作者' });
    const box = make('div', { id: 'pa-share-box' });
    const name = make('input', { placeholder: '你的名字（可不填）', maxLength: MAX_NAME });
    const text = make('textarea', { placeholder: '想跟作者說的話…（Enter 送出、Shift+Enter 換行；可以直接貼上截圖 Ctrl+V）', maxLength: MAX_TEXT });
    const pastedRow = make('div', { id: 'pa-share-pasted' });
    const pasted = [];
    const answers = make('div', { id: 'pa-share-answers' });
    const send = make('button', { type: 'button', textContent: '送出' });
    const note = make('div', { id: 'pa-share-note' });
    const tip = make('div', { id: 'pa-share-tip', textContent: '想指出頁面哪裡：用右下角「✂ 框選」截一塊畫面、「▢ 元素」點一個區塊，或反白文字，會收進「📌 標註」另外送。' });
    box.append(name, text, pastedRow, answers, ...(hasAnnotate() ? [tip] : []), send, note);

    // ---- 標註（頁面上選到的東西，page-bridge.js 訪客模式）：截圖、所在面板、原文，加上訪客寫的說明 ----
    const annoFab = make('button', { id: 'pa-anno-fab', type: 'button' });
    const annoBox = make('div', { id: 'pa-anno-box' });
    const annoTitle = make('h4');
    const annoName = make('input', { placeholder: '你的名字（可不填）', maxLength: MAX_NAME });
    const annoList = make('div', { className: 'pa-anno-list', style: 'display: flex; flex-direction: column; gap: 6px;' });
    const sendAll = make('button', { type: 'button', textContent: '全部送出' });
    const annoNote = make('div', { id: 'pa-anno-note' });
    annoBox.append(annoTitle, annoName, annoList, sendAll, annoNote);
    // 兩個面板的名字是同一個
    [
      [name, annoName],
      [annoName, name],
    ].forEach(([from, to]) => from.addEventListener('input', () => (to.value = from.value)));

    // ---- 貼上的截圖 ----
    const base64Of = (blob) =>
      new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(blob);
      });
    // 一律轉成 PNG（作者那邊當 PNG 顯示），太大就縮小
    const pngOf = async (file) => {
      const bitmap = await createImageBitmap(file);
      const encode = async (scale) => {
        const canvas = make('canvas', { width: Math.max(1, Math.round(bitmap.width * scale)), height: Math.max(1, Math.round(bitmap.height * scale)) });
        canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
        const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
        const data = blob ? await base64Of(blob) : '';
        return data.length <= MAX_IMAGE_BASE64_CHARS || scale < 0.05 ? data : encode(scale * SHRINK_STEP);
      };
      return encode(Math.min(1, MAX_PASTE_SIDE_PX / Math.max(bitmap.width, bitmap.height)));
    };
    const renderPasted = () =>
      pastedRow.replaceChildren(
        ...pasted.map((image, index) => {
          const item = make('div', { className: 'pa-share-shot' });
          const remove = make('button', { type: 'button', textContent: '✕', title: '拿掉這張' });
          remove.addEventListener('click', () => {
            pasted.splice(index, 1);
            renderPasted();
          });
          item.append(make('img', { src: `data:image/png;base64,${image}`, alt: '' }), remove);
          return item;
        }),
      );
    // Enter 送出、Shift+Enter 換行；輸入法選字中的 Enter 不算
    text.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
      event.preventDefault();
      send.click();
    });
    text.addEventListener('paste', async (event) => {
      const files = [...(event.clipboardData?.items ?? [])].filter((item) => item.type.startsWith('image/')).map((item) => item.getAsFile()).filter(Boolean);
      if (!files.length) return;
      event.preventDefault();
      if (pasted.length + files.length > MAX_PASTED_IMAGES) return void (note.textContent = `一則留言最多貼 ${MAX_PASTED_IMAGES} 張圖`);
      note.textContent = '處理截圖中…';
      try {
        pasted.push(...(await Promise.all(files.map(pngOf))).filter(Boolean));
        note.textContent = '';
      } catch (error) {
        console.warn('貼上的圖片讀不出來', error);
        note.textContent = '這張圖讀不出來，換一張試試';
      }
      renderPasted();
    });

    // ---- 開關：同時只開一個；點外面或按 Esc 就收起來 ----
    const setOpen = (panel, isOpen) => (panel.dataset.open = String(isOpen));
    const open = (panel) => {
      setOpen(box, panel === box);
      setOpen(annoBox, panel === annoBox);
    };
    const toggle = (panel) => (panel.dataset.open === 'true' ? setOpen(panel, false) : open(panel));
    document.addEventListener(
      'pointerdown',
      (event) => {
        const path = event.composedPath();
        [
          [box, fab],
          [annoBox, annoFab],
        ].forEach(([panel, button]) => {
          if (panel.dataset.open === 'true' && !path.includes(panel) && !path.includes(button)) setOpen(panel, false);
        });
      },
      true,
    );
    document.addEventListener(
      'keydown',
      (event) => {
        if (event.key !== 'Escape' || event.isComposing) return;
        const opened = [box, annoBox].filter((panel) => panel.dataset.open === 'true');
        if (!opened.length) return;
        opened.forEach((panel) => setOpen(panel, false));
        event.stopPropagation();
      },
      true,
    );

    const annotations = [];
    let remarks = [];
    const sentRemarks = new Set();
    const unsentRemarks = () => remarks.filter((remark) => !sentRemarks.has(remarkSignature(remark)));
    let isSending = false;
    const remarkRow = (remark) => {
      const isSent = sentRemarks.has(remarkSignature(remark));
      const row = make('div', { className: 'pa-anno', title: remark.quote, style: isSent ? 'opacity: .55' : '' });
      const body = make('div', { className: 'pa-anno-body' });
      body.append(make('div', { className: 'pa-anno-label', textContent: remarkLabelOf(remark) }));
      if (remark.note.trim()) body.append(make('div', { className: 'pa-anno-label', textContent: remark.note.trim() }));
      const actions = make('div', { className: 'pa-anno-actions' });
      const sendOne = make('button', { type: 'button', textContent: isSent ? '已送出' : '送出這一則', disabled: isSending || isSent, title: isSent ? '已經送過；在頁面上改了批註就能再送' : '' });
      sendOne.addEventListener('click', () => sendAnnotations({ items: [], remarks: [remark] }));
      actions.append(sendOne);
      body.append(actions);
      row.append(body);
      return row;
    };
    const renderAnnotations = () => {
      const pending = annotations.length + unsentRemarks().length;
      if (annotations.length + remarks.length) annoFab.dataset.count = String(pending);
      else delete annoFab.dataset.count;
      annoFab.textContent = `📌 標註（${pending}）`;
      annoTitle.textContent = `📌 標註（${pending}）`;
      sendAll.disabled = isSending || pending === 0;
      if (annotations.length + remarks.length === 0) setOpen(annoBox, false);
      annoList.replaceChildren(
        ...annotations.map((item) => {
          const row = make('div', { className: 'pa-anno', title: item.text || '' });
          if (item.image) row.append(make('img', { src: `data:image/png;base64,${item.image}`, alt: '' }));
          const body = make('div', { className: 'pa-anno-body' });
          const said = make('input', { placeholder: '這裡怎麼了…（Enter 送出這一則）', maxLength: MAX_NOTE, value: item.note });
          said.addEventListener('input', () => (item.note = said.value));
          said.addEventListener('keydown', (event) => {
            if (event.key === 'Enter' && !event.isComposing) sendAnnotations({ items: [item], remarks: [] });
          });
          const actions = make('div', { className: 'pa-anno-actions' });
          const sendOne = make('button', { type: 'button', textContent: '送出這一則', disabled: isSending });
          sendOne.addEventListener('click', () => sendAnnotations({ items: [item], remarks: [] }));
          const remove = make('button', { type: 'button', className: 'pa-anno-remove', textContent: '✕', title: '拿掉' });
          remove.addEventListener('click', () => {
            annotations.splice(annotations.indexOf(item), 1);
            renderAnnotations();
          });
          actions.append(sendOne, remove);
          body.append(make('div', { className: 'pa-anno-label', textContent: labelOf(item) }), said, actions);
          row.append(body);
          item.input = said;
          return row;
        }),
        ...remarks.map(remarkRow),
      );
    };
    // 送標註：超過一則留言能帶的數量就分幾則送；送成功的才從清單拿掉
    // 送成功的：選取從清單拿掉，頁面標註留在頁面上、清單標「已送出」
    const sendAnnotations = async ({ items, remarks: pickedRemarks }) => {
      const picked = [
        ...items.map((item) => ({ attachment: (({ kind, image, text, panel, nodeKey, note }) => ({ kind, image, text, panel, nodeKey, note: note.trim() }))(item), done: () => annotations.splice(annotations.indexOf(item), 1) })),
        ...pickedRemarks.map((remark) => ({ attachment: remarkAttachment(remark), done: () => sentRemarks.add(remarkSignature(remark)) })),
      ];
      if (isSending || picked.length === 0) return;
      isSending = true;
      renderAnnotations();
      annoNote.textContent = '送出中…';
      try {
        for (const chunk of chunksOf(picked, MAX_ATTACHMENTS_PER_POST)) {
          await postFeedback({ name: name.value.trim(), text: '', reply: '', attachments: chunk.map((entry) => entry.attachment) });
          chunk.forEach((entry) => entry.done());
        }
        annoNote.textContent = picked.length > 1 ? `已送出 ${picked.length} 則，謝謝！` : '已送出，謝謝！';
      } catch {
        annoNote.textContent = '送不出去（作者可能已經關閉分享）';
      }
      isSending = false;
      renderAnnotations();
    };
    sendAll.addEventListener('click', () => sendAnnotations({ items: [...annotations], remarks: unsentRemarks() }));
    window.addEventListener('message', (event) => {
      // 頁面自己的標註清單（page-bridge.js 訪客模式）
      const latest = event.source === window ? event.data?.paRemarks : null;
      if (Array.isArray(latest)) {
        const text = (value, max) => String(value ?? '').slice(0, max);
        remarks = latest.slice(0, MAX_ANNOTATIONS).map((remark) => ({
          panel: remark?.panel ? { letter: text(remark.panel.letter, 8), title: text(remark.panel.title, 200) } : null,
          quote: text(remark?.quote, 300),
          kind: text(remark?.kind, 40),
          kindLabel: text(remark?.kindLabel, 40),
          note: text(remark?.note, MAX_NOTE),
        }));
        renderAnnotations();
        return;
      }
      const selection = event.source === window ? event.data?.paSelect : null;
      if (!selection || !KIND_LABEL[selection.kind]) return;
      if (annotations.length >= MAX_ANNOTATIONS) return void (annoNote.textContent = `最多 ${MAX_ANNOTATIONS} 則，先送出或拿掉一些`);
      const item = { kind: selection.kind, image: typeof selection.image === 'string' ? selection.image : '', text: String(selection.text ?? '').slice(0, 2000), panel: selection.panel ?? null, nodeKey: selection.nodeKey ?? '', note: '' };
      annotations.push(item);
      annoNote.textContent = '寫一句說明，可以這則先送，也可以標完全部再送';
      renderAnnotations();
      open(annoBox);
      item.input?.focus();
    });

    const showAnswers = () => {
      const count = answeredCount();
      answers.textContent = count ? `✓ 你在頁面上的選擇與評論（${count}）會一起送出` : '';
    };
    setInterval(showAnswers, COUNT_POLL_MS);
    fab.addEventListener('click', () => {
      toggle(box);
      if (box.dataset.open === 'true') text.focus();
    });
    annoFab.addEventListener('click', () => toggle(annoBox));
    send.addEventListener('click', async () => {
      const message = text.value.trim();
      const reply = answeredCount() ? await pageAnswers() : '';
      if (!message && !reply && !pasted.length) return void (note.textContent = '先寫點什麼、貼張截圖，或在頁面上選擇、評論再送出');
      send.disabled = true;
      note.textContent = '送出中…';
      try {
        const images = pasted.map((image) => ({ kind: 'image', image, text: '', panel: null, nodeKey: '', note: '' }));
        await postFeedback({ name: name.value.trim(), text: message, reply, attachments: images });
        text.value = '';
        pasted.splice(0);
        renderPasted();
        note.textContent = '已送出，謝謝！';
      } catch {
        note.textContent = '送不出去（作者可能已經關閉分享）';
      }
      send.disabled = false;
    });
    renderAnnotations();
    const widgets = [annoFab, fab, annoBox, box];
    document.body.append(...widgets);
    // 被分享的是一般網站時，React 之類的框架重畫 <body> 可能把小工具拿掉：不見了就放回去
    setInterval(() => {
      const missing = widgets.filter((widget) => !widget.isConnected);
      if (missing.length) document.body?.append(...missing);
    }, REATTACH_MS);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
