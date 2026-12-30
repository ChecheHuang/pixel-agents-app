// 「請 Claude 畫新角色」：打一句描述 → 開一個看得到的 agent 畫圖 → 在這裡看牠走路打字 → 收下才加進角色。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const ROOT_ID = 'pa-character-maker';
  // 畫到一半的那一隻：{ folder, description }
  const PENDING_KEY = 'pixel-agents-app:character-pending';
  const POLL_MS = 2000;
  const FRAME_MS = 180;
  const ZOOM = 4;
  const FRAME_W = 16;
  const FRAME_H = 32;
  const EXAMPLES = ['戴黃色帽子的橘貓', '穿雨衣的小朋友', '抱著咖啡杯的企鵝', '圓滾滾的小幽靈'];
  // 一次看四種：正面走、側面走、背面走、打字
  const SHOWN = [
    { title: '正面走', row: 0, frames: [0, 1, 2, 1] },
    { title: '側面走', row: 2, frames: [0, 1, 2, 1] },
    { title: '背面走', row: 1, frames: [0, 1, 2, 1] },
    { title: '打字', row: 1, frames: [3, 4] },
  ];

  const promptFor = (description) => `請幫「工坊」畫一個新角色：${description}

做法：在目前資料夾寫一支小程式產生圖檔，存成 assets/characters/char_0.png，然後執行它。

圖檔規格（一定要照這個）：
- PNG、透明背景，整張寬 112、高 96 像素
- 切成 7 欄 × 3 列，每格寬 16、高 32
- 三列依序是：面向下（正面）、面向上（背面）、面向右（朝左是程式鏡像，不用畫）
- 七欄依序是：走路 A、站立、走路 B、打字 A、打字 B、看書 A、看書 B
- 角色大約寬 14、高 24 像素，每格裡腳底對齊格子最下緣、左右置中

風格：可愛的像素小人（大頭、深色外框、色塊清楚），走路與打字的格子要看得出手腳在動。
請畫原創角色：描述裡如果提到現成作品的角色或真人，只取顏色、配件這類特徵，不要照著畫。
畫完自己打開圖檢查一次，再跟我說「畫好了」，我會回工坊再打開「請 Claude 畫一個新角色」看成果。`;

  const ui = () => window.__paUi;
  const invoke = (...args) => window.__TAURI_INTERNALS__.invoke(...args);
  const state = { poll: null, anim: null };

  const readPending = () => {
    try {
      return JSON.parse(localStorage.getItem(PENDING_KEY));
    } catch {
      return null;
    }
  };
  const make = (tag, props = {}, children = []) => {
    const node = Object.assign(document.createElement(tag), props);
    node.append(...children);
    return node;
  };

  const stopTimers = () => {
    clearInterval(state.poll);
    clearInterval(state.anim);
    Object.assign(state, { poll: null, anim: null });
  };
  const close = () => {
    stopTimers();
    document.getElementById(ROOT_ID)?.remove();
  };

  const show = ({ title, body, buttons }) => {
    const box = document.querySelector(`#${ROOT_ID} .pa-cm-box`);
    if (!box) return;
    box.replaceChildren(make('h3', { textContent: title }), ...body, make('div', { className: 'pa-cm-buttons' }, buttons));
  };
  const closeButton = () => ui().button({ text: '關閉', onClick: close });

  const fail = (error) => ui().notice({ title: '沒有成功', lines: [String(error?.message ?? error)] });

  const start = async (description) => {
    const app = window.__pixelAgentsApp;
    try {
      const folder = await invoke('create_chat_folder', { name: app.chatFolderName() });
      localStorage.setItem(PENDING_KEY, JSON.stringify({ folder, description }));
      close();
      await app.launchChatWith({ path: folder, name: app.reserveAgentName?.('角色畫家') ?? '角色畫家', message: promptFor(description) });
    } catch (error) {
      await fail(error);
    }
  };

  const showAsk = (previous = '') => {
    stopTimers();
    const input = make('textarea', { placeholder: '想要什麼樣的小人？例如：戴黃色帽子的橘貓', value: previous, maxLength: 200 });
    const chips = make('div', { className: 'pa-cm-chips' }, EXAMPLES.map((text) => ui().button({ text, onClick: () => (input.value = text) })));
    show({
      title: '✨ 請 Claude 畫一個新角色',
      body: [make('div', { className: 'pa-cm-hint', textContent: '會開一個看得到的 agent 幫你畫（會用到 token）。它問要不要執行程式時按允許。' }), input, chips],
      buttons: [closeButton(), ui().button({ text: '從圖片轉…', title: '選一張本機的 PNG／JPG 直接轉成角色，不叫 Claude、不花 token', onClick: pickImage }), ui().button({ text: '開始畫', isPrimary: true, onClick: () => (input.value.trim() ? start(input.value.trim()) : input.focus()) })],
    });
    input.focus();
  };

  // ---- 從圖片轉 ----
  // 太大的圖先縮到這個邊長再處理，去背才不會卡住畫面
  const MAX_SOURCE_PX = 384;
  const readImage = async (file) => {
    const bitmap = await createImageBitmap(file);
    const scale = Math.min(1, MAX_SOURCE_PX / Math.max(bitmap.width, bitmap.height));
    const canvas = make('canvas', { width: Math.max(1, Math.round(bitmap.width * scale)), height: Math.max(1, Math.round(bitmap.height * scale)) });
    const ctx = canvas.getContext('2d');
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    bitmap.close();
    return ctx.getImageData(0, 0, canvas.width, canvas.height);
  };
  const urlOf = ({ width, height, data }) => {
    const canvas = make('canvas', { width, height });
    canvas.getContext('2d').putImageData(new ImageData(data, width, height), 0, 0);
    return canvas.toDataURL('image/png');
  };

  const showImported = ({ image, options }) => {
    const sheet = window.__paCharacterImage.sheetFrom({ image, ...options });
    const change = (patch) => showImported({ image, options: { ...options, ...patch } });
    const slider = ({ label, name, min, max }) => {
      const input = make('input', { type: 'range', min, max, value: options[name] });
      input.addEventListener('change', () => change({ [name]: Number(input.value) }));
      return make('label', { className: 'pa-cm-option' }, [label, input]);
    };
    const outline = make('input', { type: 'checkbox', checked: options.hasOutline });
    outline.addEventListener('change', () => change({ hasOutline: outline.checked }));
    const extra = [
      slider({ label: '去背強度（背景沒挖乾淨就調高）', name: 'tolerance', min: 0, max: 160 }),
      slider({ label: '顏色數', name: 'colorCount', min: 2, max: 16 }),
      make('label', { className: 'pa-cm-option' }, ['深色外框', outline]),
    ];
    if (!sheet) {
      return show({ title: '整張圖都被當成背景了', body: [make('div', { className: 'pa-cm-hint', textContent: '把去背強度調低，或換一張背景跟角色差比較多的圖。' }), ...extra], buttons: [closeButton(), ui().button({ text: '換一張', onClick: pickImage })] });
    }
    const url = urlOf(sheet);
    const save = () => invoke('character_import', { pngBase64: url.slice(url.indexOf(',') + 1) });
    return showSheet({ url, extra, discardText: '換一張', onDiscard: pickImage, onAccept: () => accept(save) });
  };

  // 角色圖的規格：7 或 8 格寬 × 3 排（跟 character_maker.rs 一致）
  const isSheet = ({ file, image }) => file.type === 'image/png' && image.height === 96 && [112, 128].includes(image.width);

  const showShared = (file) => {
    const reader = new FileReader();
    reader.addEventListener('load', () => {
      const url = String(reader.result);
      const save = () => invoke('character_import', { pngBase64: url.slice(url.indexOf(',') + 1) });
      showSheet({ url, discardText: '換一張', onDiscard: pickImage, onAccept: () => accept(save) });
    });
    reader.readAsDataURL(file);
  };

  const pickImage = () => {
    const input = make('input', { type: 'file', accept: 'image/png,image/jpeg' });
    input.addEventListener('change', async () => {
      const [file] = input.files;
      if (!file) return;
      try {
        const image = await readImage(file);
        if (isSheet({ file, image })) return showShared(file);
        showImported({ image, options: { tolerance: 40, colorCount: 8, hasOutline: true } });
      } catch (error) {
        await fail(error);
      }
    });
    input.click();
  };

  const discard = () => {
    const previous = readPending()?.description;
    localStorage.removeItem(PENDING_KEY);
    showAsk(previous);
  };

  const accept = async (save) => {
    try {
      const path = await save();
      window.__pixelAgents.send({ type: 'addExternalAssetDirectory', path });
      close();
      // 直接回角色名單，選中剛收下的這一個
      window.__pixelAgents.getActions()?.showNewImageCharacter();
    } catch (error) {
      await fail(error);
    }
  };

  // url：角色圖；extra：預覽下面多的控制項；onDiscard／onAccept：兩顆按鈕做什麼
  const showSheet = ({ url, extra = [], discardText, onDiscard, onAccept }) => {
    stopTimers();
    const image = new Image();
    image.src = url;
    const views = SHOWN.map((view) => ({ ...view, canvas: make('canvas', { width: FRAME_W * ZOOM, height: FRAME_H * ZOOM }) }));
    const tick = { count: 0 };
    const draw = () => {
      if (!image.complete) return;
      views.forEach(({ canvas, row, frames }) => {
        const ctx = canvas.getContext('2d');
        ctx.imageSmoothingEnabled = false;
        ctx.clearRect(0, 0, canvas.width, canvas.height);
        ctx.drawImage(image, frames[tick.count % frames.length] * FRAME_W, row * FRAME_H, FRAME_W, FRAME_H, 0, 0, canvas.width, canvas.height);
      });
      tick.count += 1;
    };
    show({
      title: '看看喜不喜歡',
      body: [make('div', { className: 'pa-cm-views' }, views.map(({ title, canvas }) => make('figure', {}, [canvas, make('figcaption', { textContent: title })]))), ...extra],
      buttons: [closeButton(), ui().button({ text: discardText, onClick: onDiscard }), ui().button({ text: '收下', isPrimary: true, onClick: onAccept })],
    });
    image.onload = draw;
    state.anim = setInterval(draw, FRAME_MS);
  };

  // 畫圖中：視窗開著時每隔一下看圖出來了沒
  const showWaiting = ({ folder, description }) => {
    const note = make('div', { className: 'pa-cm-hint', textContent: `「${description}」還在畫。可以先關掉視窗，agent 做完會通知你，再回來看。` });
    show({ title: '畫圖中…', body: [note], buttons: [closeButton(), ui().button({ text: '放棄，重來', onClick: discard })] });
    const check = async () => {
      try {
        const url = await invoke('character_sheet', { folder });
        if (!url || !state.poll) return;
        const save = async () => {
          const path = await invoke('character_accept', { folder });
          localStorage.removeItem(PENDING_KEY);
          return path;
        };
        showSheet({ url, discardText: '不要，重畫', onDiscard: discard, onAccept: () => accept(save) });
      } catch (error) {
        note.textContent = `圖還不能用：${String(error?.message ?? error)}。可以到那個 agent 的終端機請它修正。`;
      }
    };
    state.poll = setInterval(check, POLL_MS);
    check();
  };

  const STYLE = `
    #${ROOT_ID} { position: fixed; inset: 0; z-index: 1999; display: flex; align-items: center; justify-content: center; background: rgba(0,0,0,0.45); }
    #${ROOT_ID} .pa-cm-box { width: min(440px, calc(100vw - 32px)); display: flex; flex-direction: column; gap: 10px; padding: 16px; background: var(--color-bg, #1e1e2e); color: var(--color-text, #eee); border: 2px solid var(--color-border, #444); font: 13px var(--pa-font); }
    #${ROOT_ID} h3 { margin: 0; font-size: 16px; }
    #${ROOT_ID} textarea { width: 100%; min-height: 70px; resize: vertical; box-sizing: border-box; background: transparent; color: inherit; border: 2px solid var(--color-border, #444); padding: 6px; font: inherit; }
    #${ROOT_ID} .pa-cm-hint { opacity: 0.75; line-height: 1.5; }
    #${ROOT_ID} .pa-cm-chips, #${ROOT_ID} .pa-cm-buttons { display: flex; flex-wrap: wrap; gap: 8px; }
    #${ROOT_ID} .pa-cm-buttons { justify-content: flex-end; }
    #${ROOT_ID} .pa-cm-views { display: flex; justify-content: space-around; background: #6b4a32; border-radius: 8px; padding: 10px 0; }
    #${ROOT_ID} .pa-cm-option { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
    #${ROOT_ID} figure { margin: 0; text-align: center; color: #fff; }
    #${ROOT_ID} canvas { image-rendering: pixelated; }
  `;

  const open = () => {
    close();
    const root = make('div', { id: ROOT_ID }, [make('style', { textContent: STYLE }), make('div', { className: 'pa-cm-box' })]);
    root.querySelector('.pa-cm-box').setAttribute('role', 'dialog');
    // 打字不能漏到底下的辦公室快捷鍵
    root.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape' && !event.isComposing) close();
    });
    document.body.append(root);
    const pending = readPending();
    return pending ? showWaiting(pending) : showAsk();
  };

  // 角色名單的「從圖片轉」：開好視窗直接選檔
  const openImage = () => {
    open();
    pickImage();
  };

  window.__paCharacterMaker = Object.freeze({ open, openImage });
})();
