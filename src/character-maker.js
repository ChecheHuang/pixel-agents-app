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
  // 「可換裝」只畫頭，身體與衣服用衣櫥；「自由畫」畫整隻但不能換
  const MODES = [
    { id: 'head', label: '可換裝（只畫頭）', hint: '身體是人形，衣服和帽子之後可以隨便換。' },
    { id: 'free', label: '自由畫（整隻）', hint: '什麼形狀都行，但衣服換不了。' },
  ];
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
畫完自己打開圖檢查一次，再跟我說「畫好了」。不要用提問工具問我問題，自己決定就好。工坊的預覽面板就在旁邊，存檔後會自動顯示；我想改哪裡會直接跟你說，改完覆蓋同一個檔就好。`;

  const headPromptFor = (description) => `請幫「工坊」畫一個新角色的頭：${description}

身體、衣服和動畫工坊都有現成的，你只要畫「頭」。在目前資料夾寫一支小程式產生圖檔，存成 assets/characters/head.png，然後執行它。

圖檔規格（一定要照這個）：
- PNG、透明背景，整張寬 48、高 16 像素
- 由左到右三格，每格 16×16：正面、背面、朝右的側面
- 每一格的頭要盡量佔滿（寬約 14～16、高約 14～16、頂端貼齊格子上緣），才蓋得住底下身體原本的頭
- 臉部中間不要留透明的洞
- 最大面積的顏色用膚色或毛色：工坊會把身體染成同一個顏色

風格：可愛的像素大頭、深色外框、色塊清楚。帽子、耳朵、眼鏡可以畫在頭上。
請畫原創角色：描述裡如果提到現成作品的角色或真人，只取顏色、配件這類特徵，不要照著畫。
畫完自己打開圖檢查一次，再跟我說「畫好了」。不要用提問工具問我問題，自己決定就好。工坊的預覽面板就在旁邊，存檔後會自動顯示；我想改哪裡會直接跟你說，改完覆蓋同一個檔就好。`;

  const fileOf = (mode) => (mode === 'head' ? 'assets/characters/head.png' : 'assets/characters/char_0.png');

  const ui = () => window.__paUi;
  const invoke = (...args) => window.__TAURI_INTERNALS__.invoke(...args);
  const state = { poll: null, anim: null, isLaunching: false };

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

  const start = async (description, mode) => {
    const app = window.__pixelAgentsApp;
    try {
      const folder = await invoke('create_chat_folder', { name: app.chatFolderName() });
      // 畫完把底下換回原本在看的 agent
      const previousId = app.terminalState().shownAgentId;
      localStorage.setItem(PENDING_KEY, JSON.stringify({ folder, description, mode, previousId }));
      // 全程停在角色名單：畫家的終端機在它後面跑，畫面不跳走
      if (!document.querySelector('.chv-root')) window.__pixelAgents.getActions()?.openCharacters();
      state.isLaunching = true;
      showWaiting({ folder, description, mode });
      await app.launchChatWith({
        path: folder,
        name: app.reserveAgentName?.('角色畫家') ?? '角色畫家',
        message: (mode === 'head' ? headPromptFor : promptFor)(description),
        onLaunch: (agentId) => localStorage.setItem(PENDING_KEY, JSON.stringify({ folder, description, mode, previousId, agentId })),
      });
    } catch (error) {
      await fail(error);
    } finally {
      state.isLaunching = false;
    }
  };

  const showAsk = (previous = '', previousMode = MODES[0].id) => {
    stopTimers();
    const input = make('textarea', { placeholder: '想要什麼樣的小人？例如：戴黃色帽子的橘貓', value: previous, maxLength: 200 });
    const chips = make('div', { className: 'pa-cm-chips' }, EXAMPLES.map((text) => ui().button({ text, onClick: () => (input.value = text) })));
    const picked = { mode: previousMode };
    const hint = make('div', { className: 'pa-cm-hint' });
    const modes = MODES.map(({ id, label }) => ui().button({ text: label, onClick: () => pick(id) }));
    const pick = (mode) => {
      picked.mode = mode;
      hint.textContent = MODES.find(({ id }) => id === mode).hint;
      modes.forEach((button, index) => button.setAttribute('aria-pressed', String(MODES[index].id === mode)));
    };
    pick(previousMode);
    show({
      title: '✨ 請 Claude 畫一個新角色',
      body: [make('div', { className: 'pa-cm-hint', textContent: '會開一個看得到的 agent 幫你畫（會用到 token）。它問要不要執行程式時按允許。' }), make('div', { className: 'pa-cm-chips' }, modes), hint, input, chips],
      buttons: [closeButton(), ui().button({ text: '從圖片轉…', title: '選一張本機的 PNG／JPG 直接轉成角色，不叫 Claude、不花 token', onClick: pickImage }), ui().button({ text: '開始畫', isPrimary: true, onClick: () => (input.value.trim() ? start(input.value.trim(), picked.mode) : input.focus()) })],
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

  // 畫家還開著嗎（關掉、重開工坊之後就不是同一個了）
  const painterOf = (pending) => {
    const app = window.__pixelAgentsApp;
    const id = pending?.agentId;
    if (id == null || !window.__pixelAgents?.getState()?.agentIds?.includes(id)) return null;
    const folder = app.directoryOf?.(id) ?? app.launchedDirectoryOf?.(id);
    return folder === pending.folder ? id : null;
  };
  // 畫完或不要了：畫家自動下班
  const closePainter = (pending) => {
    const id = painterOf(pending);
    if (id == null) return;
    const actions = window.__pixelAgents.getActions();
    actions?.closeAgent(id);
    const { previousId } = pending;
    if (previousId != null && window.__pixelAgents.getState().agentIds.includes(previousId)) actions?.selectAgent(previousId);
  };
  const screenLines = (terminal) => {
    const buffer = terminal.buffer.active;
    return Array.from({ length: terminal.rows }, (_, row) => buffer.getLine(buffer.baseY + row)?.translateToString(true) ?? '');
  };

  const discard = () => {
    closePainter(readPending());
    const previous = readPending();
    localStorage.removeItem(PENDING_KEY);
    showAsk(previous?.description, previous?.mode);
  };

  // 三顆頭 → 部件圖 → 穿上身體的整張角色圖；回 { head, url }
  const dressHead = async ({ headUrl, description }) => {
    const blob = await (await fetch(headUrl)).blob();
    const result = window.__paCharacterImage.headSheetFrom(await readImage(blob));
    if (result.error) throw new Error(result.error);
    const head = { url: urlOf(result.sheet), skinHex: result.skinHex, label: description };
    return { head, url: await window.__pixelAgents.getActions().previewHeadCharacter(head) };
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

  // 角色圖 → 四個會動的預覽；換圖時舊的動畫停掉
  const sheetViews = (url) => {
    clearInterval(state.anim);
    const image = new Image();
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
    image.onload = draw;
    image.src = url;
    state.anim = setInterval(draw, FRAME_MS);
    return make('div', { className: 'pa-cm-views' }, views.map(({ title, canvas }) => make('figure', {}, [canvas, make('figcaption', { textContent: title })])));
  };

  // ---- 畫圖中：畫筆把一隻小角色一格格塗出來 ----
  const SKETCH = [
    '..kk........kk..',
    '.kpok......kopk.',
    '.kooookkkkooook.',
    'kooooooooooooook',
    'kookkooooookkook',
    'koooowwppwwooook',
    '.kooowwwwwwoook.',
    '..kkkkkkkkkkkk..',
    '...krrrrrrrrk...',
    '..korrrrrrrrok..',
    '..kkrrrrrrrrkk..',
    '...kbbbbbbbbk...',
    '...kbbk..kbbk...',
    '...kkkk..kkkk...',
  ];
  const INKS = { k: '#34221e', o: '#f0963c', p: '#f08c96', w: '#fff5e6', r: '#e86a62', b: '#5573c4' };
  // 由下往上塗（像在打底），同一列左右來回
  const STROKES = SKETCH.map((row, y) => [...row].map((ink, x) => ({ x, y, ink })).filter(({ ink }) => ink !== '.'))
    .reverse()
    .flatMap((row, index) => (index % 2 ? row.reverse() : row));
  const PIXELS_PER_TICK = 4;
  const HOLD_TICKS = 8;
  const SKETCH_ZOOM = 6;
  // 畫布比角色大一圈，留位置給畫筆
  const PAD = { left: 3, top: 7, width: 28, height: 23 };

  const paintSketch = (ctx, count) => {
    const dot = ({ x, y, color }) => {
      ctx.fillStyle = color;
      ctx.fillRect((PAD.left + x) * SKETCH_ZOOM, (PAD.top + y) * SKETCH_ZOOM, SKETCH_ZOOM, SKETCH_ZOOM);
    };
    ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    STROKES.forEach(({ x, y, ink }, index) => dot({ x, y, color: index < count ? INKS[ink] : 'rgba(255,255,255,0.14)' }));
    const tip = STROKES[Math.min(count, STROKES.length - 1)];
    [[0, 0, '#ff5a8c'], [1, -1, '#ff5a8c'], [2, -2, '#cfd3da'], [3, -3, '#f5c85a'], [4, -4, '#f5c85a'], [5, -5, '#f5c85a'], [6, -6, '#34221e']].forEach(
      ([dx, dy, color]) => dot({ x: tip.x + dx, y: tip.y + dy, color }),
    );
  };

  const loadingView = () => {
    const canvas = make('canvas', { width: PAD.width * SKETCH_ZOOM, height: PAD.height * SKETCH_ZOOM });
    canvas.setAttribute('aria-label', '畫圖中');
    const ctx = canvas.getContext('2d');
    const total = Math.ceil(STROKES.length / PIXELS_PER_TICK) + HOLD_TICKS;
    const tick = { count: 0 };
    const draw = () => {
      paintSketch(ctx, tick.count * PIXELS_PER_TICK);
      tick.count = (tick.count + 1) % total;
    };
    clearInterval(state.anim);
    draw();
    // 視窗看不到或省電時停在原地
    state.anim = setInterval(() => !document.hidden && !window.__paPowerSave?.isOn() && draw(), FRAME_MS);
    return make('div', { className: 'pa-cm-views pa-cm-loading' }, [canvas]);
  };

  // url：角色圖；extra：預覽下面多的控制項；onDiscard／onAccept：兩顆按鈕做什麼
  const showSheet = ({ url, extra = [], discardText, onDiscard, onAccept }) => {
    show({
      title: '看看喜不喜歡',
      body: [sheetViews(url), ...extra],
      buttons: [closeButton(), ui().button({ text: discardText, onClick: onDiscard }), ui().button({ text: '收下', isPrimary: true, onClick: onAccept })],
    });
  };

  // 請 Claude 畫的那一隻：進度、核准、修改、收下全在這張面板，不用碰終端機
  // mode 沒有值的是改版前留下的，當自由畫
  const showWaiting = ({ folder, description, mode }) => {
    stopTimers();
    const seen = { source: null, url: null, head: null, prompt: null, status: '', isRevising: false };
    const stage = make('div', {}, [loadingView()]);
    const status = make('div', { className: 'pa-cm-hint' });
    const setStatus = (text) => {
      if (seen.status === text) return;
      seen.status = text;
      status.textContent = text;
    };
    const terminalOfPainter = () => {
      const id = painterOf(readPending());
      return id == null ? null : (window.__pixelAgents.getTerminal(id) ?? null);
    };

    const detail = make('pre', { className: 'pa-cm-detail' });
    // 按下去那一刻再看一次畫面：已經沒在問就什麼都不送
    const answer = (key) => {
      const terminal = terminalOfPainter();
      if (!terminal || !window.__paCharacterImage.permissionOnScreen(screenLines(terminal))) return;
      terminal.input(key);
      permit.hidden = true;
    };
    const permit = make('div', { className: 'pa-cm-permit', hidden: true }, [
      detail,
      make('div', { className: 'pa-cm-buttons' }, [ui().button({ text: '不要', onClick: () => answer('\x1b') }), ui().button({ text: '允許', isPrimary: true, onClick: () => answer('1') })]),
    ]);

    const wish = make('input', { type: 'text', placeholder: '哪裡要改？例如：帽子改成紅色', maxLength: 200 });
    const sendWish = () => {
      const terminal = terminalOfPainter();
      const text = wish.value.trim();
      if (!text) return wish.focus();
      if (!terminal || !permit.hidden) return;
      terminal.paste(`${text}（改完覆蓋 ${fileOf(mode)}）`);
      setTimeout(() => terminal.input('\r'), 400);
      wish.value = '';
      seen.isRevising = true;
      setStatus('收到，正在改…');
    };
    wish.addEventListener('keydown', (event) => event.key === 'Enter' && !event.isComposing && sendWish());
    const wishRow = make('div', { className: 'pa-cm-wish' }, [wish, ui().button({ text: '請它改', onClick: sendWish })]);

    const finish = () => {
      closePainter(readPending());
      localStorage.removeItem(PENDING_KEY);
    };
    const save = async () => {
      const path = await invoke('character_accept', { folder });
      finish();
      return path;
    };
    // 「可換裝」進角色名單（不是圖片角色）
    const acceptHead = async () => {
      try {
        await window.__pixelAgents.getActions().addHeadCharacter(seen.head);
        finish();
        close();
      } catch (error) {
        await fail(error);
      }
    };
    const acceptButton = ui().button({ text: '收下', isPrimary: true, onClick: () => (mode === 'head' ? acceptHead() : accept(save)) });
    acceptButton.disabled = true;
    // 畫家中途沒了（工坊重開、被關掉）：原地再叫一個，不用回頭重打描述
    const retry = ui().button({ text: '再畫一次', onClick: () => start(description, mode) });
    retry.hidden = true;

    show({
      title: `✨ ${description}`,
      body: [stage, status, permit, wishRow],
      buttons: [closeButton(), ui().button({ text: '放棄，重來', onClick: discard }), retry, acceptButton],
    });

    const check = async () => {
      const terminal = terminalOfPainter();
      const prompt = terminal ? window.__paCharacterImage.permissionOnScreen(screenLines(terminal)) : null;
      if (prompt !== seen.prompt) {
        seen.prompt = prompt;
        permit.hidden = !prompt;
        detail.textContent = prompt ?? '';
      }
      wishRow.hidden = !terminal;
      // 在等你按允許、或畫家沒了的時候不要假裝在畫
      stage.hidden = !seen.url && (Boolean(prompt) || (!terminal && !state.isLaunching));
      retry.hidden = Boolean(terminal) || Boolean(seen.url) || state.isLaunching;
      try {
        const source = await invoke(mode === 'head' ? 'character_head' : 'character_sheet', { folder });
        if (!state.poll) return;
        if (source && source !== seen.source) {
          const dressed = mode === 'head' ? await dressHead({ headUrl: source, description }) : { head: null, url: source };
          Object.assign(seen, { source, ...dressed });
          stage.replaceChildren(sheetViews(seen.url));
          acceptButton.disabled = false;
          seen.isRevising = false;
        }
        if (prompt) return setStatus('它要做下面這件事，看過再決定：');
        if (!terminal && !source && !state.isLaunching) return setStatus('畫家中途關掉了，按「再畫一次」。');
        if (seen.isRevising) return setStatus('收到，正在改…');
        setStatus(seen.url ? '畫好了，喜歡就收下，想改就打在下面。' : '畫圖中…畫好會直接出現在這裡。');
      } catch (error) {
        setStatus(`圖還不能用：${String(error?.message ?? error)}。在下面請它修正。`);
      }
    };
    state.poll = setInterval(check, POLL_MS);
    check();
  };

  const STYLE = `
    #${ROOT_ID} { position: fixed; inset: 0; z-index: 1999; display: flex; align-items: center; justify-content: center; background: rgba(0,0,0,0.45); }
    #${ROOT_ID} .pa-cm-box { width: min(440px, calc(100vw - 32px)); display: flex; flex-direction: column; gap: 10px; padding: 16px; background: var(--color-bg, #1e1e2e); color: var(--color-text, #eee); border: 2px solid var(--color-border, #444); font: 13px var(--pa-font); }
    #${ROOT_ID} .pa-cm-permit { display: flex; flex-direction: column; gap: 8px; }
    #${ROOT_ID} .pa-cm-permit[hidden], #${ROOT_ID} .pa-cm-wish[hidden] { display: none; }
    #${ROOT_ID} .pa-cm-detail { margin: 0; max-height: 200px; overflow: auto; padding: 8px; white-space: pre-wrap; overflow-wrap: anywhere; font-size: 12px; background: rgba(0,0,0,0.35); border: 1px solid var(--color-border, #444); }
    #${ROOT_ID} .pa-cm-wish { display: flex; gap: 8px; }
    #${ROOT_ID} .pa-cm-wish input { flex: 1; min-width: 0; background: transparent; color: inherit; border: 2px solid var(--color-border, #444); padding: 6px; font: inherit; }
    #${ROOT_ID} button[hidden], #${ROOT_ID} div[hidden] { display: none; }
    #${ROOT_ID} button[aria-pressed="true"] { border-color: var(--color-accent, #6c5ce7); background: var(--color-accent, #6c5ce7); color: #fff; }
    #${ROOT_ID} button:disabled { opacity: 0.4; cursor: default; }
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
