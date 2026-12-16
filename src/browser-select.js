// 內建瀏覽器：截圖標註，連同打字說的話一起送給 Claude（跟 HTML 頁面面板的對話列同一套想法）。
// - 網址列右邊一顆「✂」：先用 WebView2 原生截圖（browser_capture）拍下整個網頁，在原位用 annotator.js 框選範圍、畫箭頭／矩形／文字…（Snipaste 式），
//   完成後再問網頁範圍中心是哪個元素（browser_describe_point），一起變成一個選取
// - 沒有原生截圖的平台（Mac）退回在網頁裡框選（browser-pick.js），只送 DOM 資訊與位置
// - 網頁（原生子 webview）下方留一條對話列：已選的東西是小標籤（有縮圖，可移除）、輸入框、「送給：○○」選單、送出
// - 送出：截圖存成暫存檔、貼成 @路徑；範圍中心元素的 CSS 選擇器、標籤、文字、主要屬性一起寫進訊息；
//   切到選定的 Claude agent，貼進它的終端機並按 Enter（預設送給最近看過的 Claude agent）
// 掛在 window.__paBrowserSelect：BOTTOM_HEIGHT（browser.js 要讓出的高度）、attach(bar)、layout(…)、receive(id, payload)
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BOTTOM_HEIGHT = 46;
  const COMPOSER_ID = 'pa-browser-composer';
  const MODE_BUTTON_CLASS = 'pa-browser-mode';
  const REPLY_SUBMIT_DELAY_MS = 150;
  const SWITCH_WAIT_MS = 6000;
  const POLL_MS = 150;
  const TRACK_MS = 400;
  const TOAST_MS = 2600;
  const MAX_DOM_HTML_FOR_MESSAGE = 1500;
  const KIND_LABEL = { region: '✂ 截圖', element: '▢ 元素' };
  // 自己的「終端機」「瀏覽器」角色不是 Claude
  const NON_CLAUDE_NAME = /^(終端機|瀏覽器)( \d+)?$/;

  const app = () => window.__pixelAgentsApp;
  const isClaudeAgent = (agentId) => agentId != null && (Boolean(app().sessionOf(agentId)) || !NON_CLAUDE_NAME.test(app().agentNameOf?.(agentId) ?? ''));
  const claudeAgents = () => app().terminalState().agentIds.filter(isClaudeAgent);
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;

  const state = {
    browserId: null,
    mode: null,
    // 網頁（原生子 webview）在主畫面上的位置：截圖標註要蓋在剛好同一個地方
    webArea: null,
    isAnnotating: false,
    attachments: [],
    // 送給誰：使用者在選單選的；沒選就用最近看過的 Claude agent
    target: null,
    // 網頁放在某個 session 的工作區裡時，送給誰就是那個 session，不能改
    locked: null,
    lastClaude: null,
    composer: null,
    // 正在看的是自己的公開網址：跟訪客一樣用網頁裡的留言與標註工具，
    // 送出的東西出現在「🔗 公開網址」，要不要送給 Claude 在那裡決定，這裡的對話列與 ✂／▢ 收起來
    isPublic: false,
    urlCheckedAt: 0,
  };
  const URL_CHECK_MS = 1000;

  // 隔一陣子問一次目前網址（換頁、換分頁都會跟上）
  const checkPublic = async (id) => {
    if (Date.now() - state.urlCheckedAt < URL_CHECK_MS) return;
    state.urlCheckedAt = Date.now();
    const url = await invoke('browser_current_url', { id }).catch(() => '');
    const isPublic = state.browserId === id && Boolean(window.__paShare?.isPublicUrl(url));
    if (isPublic === state.isPublic) return;
    state.isPublic = isPublic;
    if (isPublic && state.mode) await setMode(state.mode);
    renderComposer();
  };

  // ---- 提示 ----

  let toastTimer = null;
  const toast = (text) => {
    const el = document.getElementById('pa-browser-toast') ?? Object.assign(document.createElement('div'), { id: 'pa-browser-toast' });
    el.textContent = text;
    el.hidden = false;
    document.body.append(el);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (el.hidden = true), TOAST_MS);
  };

  // ---- 選取模式 ----

  const refreshModeButtons = () =>
    document.querySelectorAll(`.${MODE_BUTTON_CLASS}`).forEach((button) => {
      button.setAttribute('aria-pressed', String(button.dataset.mode === state.mode || state.isAnnotating));
      button.hidden = state.isPublic;
    });

  const setMode = async (mode) => {
    if (state.browserId == null) return;
    state.mode = state.mode === mode ? null : mode;
    refreshModeButtons();
    await invoke('browser_pick', { id: state.browserId, mode: state.mode ?? 'off' }).catch((error) => {
      state.mode = null;
      refreshModeButtons();
      toast(`無法開始選取：${error}`);
    });
  };

  // ✂：拍下整個網頁 → 原位標註 → 問範圍中心是哪個元素 → 變成一個選取。拍不到（Mac）就退回網頁裡的框選
  const annotate = async () => {
    const id = state.browserId;
    const area = state.webArea;
    if (id == null || !area || state.isAnnotating) return;
    if (state.mode) await setMode(state.mode);
    state.isAnnotating = true;
    refreshModeButtons();
    try {
      const png = await invoke('browser_capture', { id }).then((bytes) => new Uint8Array(bytes)).catch(() => null);
      if (!png) return void (await setMode('region'));
      const result = await window.__paAnnotator.open({ image: new Blob([png], { type: 'image/png' }), area });
      if (!result) return;
      const described = await invoke('browser_describe_point', { id, fx: result.fx, fy: result.fy })
        .then((json) => JSON.parse(json))
        .catch(() => null);
      state.attachments.push({ kind: 'region', dom: described?.dom ?? null, url: String(described?.url ?? ''), title: String(described?.title ?? ''), image: new Uint8Array(await result.png.arrayBuffer()), note: '' });
      renderComposer();
      state.composer?.input.focus();
    } catch (error) {
      toast(`截圖標註失敗：${window.__paUi.friendlyError(error)}`);
    } finally {
      state.isAnnotating = false;
      refreshModeButtons();
    }
  };

  // 網址列加「✂」（browser.js 建好網址列後呼叫一次）
  const attach = (bar) => {
    const button = Object.assign(document.createElement('button'), { type: 'button', textContent: '✂', title: '截圖標註：框出一塊畫面，可以畫箭頭、矩形、文字、編號、馬賽克，再送給 Claude' });
    button.className = MODE_BUTTON_CLASS;
    button.dataset.mode = 'region';
    button.addEventListener('click', annotate);
    bar.append(button);
  };

  // ---- 收到網頁的選取 ----

  const receive = async (id, payloadJson) => {
    let payload;
    try {
      payload = JSON.parse(payloadJson);
    } catch {
      return;
    }
    state.mode = null;
    refreshModeButtons();
    if (payload.kind !== 'region' && payload.kind !== 'element') return;
    const attachment = { kind: payload.kind, dom: payload.dom ?? null, url: String(payload.url ?? ''), title: String(payload.title ?? ''), image: null, note: '' };
    try {
      // 截圖與裁切都在 Rust 做，傳回來的只有裁好的那一塊（不必把整張 PNG 傳過來用畫布裁）
      const { x, y, width, height } = payload.rect;
      attachment.image = new Uint8Array(await invoke('browser_capture_region', { id, x, y, width, height, viewportWidth: payload.viewport.width }));
    } catch (error) {
      attachment.note = `沒有截圖（${error}）`;
    }
    state.attachments.push(attachment);
    renderComposer();
    state.composer?.input.focus();
  };

  // ---- 送出 ----

  // 「送給」選單裡「＋ 新開 Claude」的選項：每個專案資料夾一個；選了送出時才開新的 session，瀏覽器變成它專屬的
  const NEW_PREFIX = 'new:';
  const directories = () => app().launchDirectories?.() ?? [];
  // 這次送出是不是要新開 session：選了「新開」，或根本沒有 Claude 可送（而且瀏覽器沒綁在某個 session 上）
  const newDirectory = () => {
    if (state.locked != null) return null;
    const chosen = typeof state.target === 'string' && state.target.startsWith(NEW_PREFIX) ? directories()[Number(state.target.slice(NEW_PREFIX.length))] : null;
    return chosen ?? (claudeAgents().length === 0 ? (directories()[0] ?? null) : null);
  };
  const targetId = () => (state.locked != null ? state.locked : claudeAgents().includes(state.target) ? state.target : claudeAgents().includes(state.lastClaude) ? state.lastClaude : (claudeAgents()[0] ?? null));

  const base64Of = (bytes) => {
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(binary);
  };

  // 組訊息（純計算）：每個選取的來源、元素資訊、截圖路徑，最後是你說的話
  const composeMessage = ({ attachments, imagePaths, text }) => {
    const first = attachments[0];
    const lines = [`關於網頁《${first?.title || '（沒有標題）'}》${first?.url ? `（${first.url}）` : ''}：`];
    attachments.forEach((attachment, index) => {
      lines.push(`【選取 ${index + 1}】${KIND_LABEL[attachment.kind].replace(/^\S+ /, '')}`);
      const { dom } = attachment;
      if (dom) {
        lines.push(`選擇器：${dom.selector}`, `標籤：<${dom.tag}>${dom.text ? `　文字：「${dom.text}」` : ''}`);
        const attributes = Object.entries(dom.attributes ?? {}).map(([name, value]) => `${name}="${value}"`).join(' ');
        if (attributes) lines.push(`屬性：${attributes}`);
        if (attachment.kind === 'element') lines.push(`HTML：${dom.html.slice(0, MAX_DOM_HTML_FOR_MESSAGE)}${dom.isHtmlTruncated ? '…（已截斷）' : ''}`);
      }
      if (imagePaths[index]) lines.push(`截圖：@${imagePaths[index]}`);
      if (attachment.note) lines.push(attachment.note);
    });
    if (text) lines.push(text);
    return lines.join('\n');
  };

  const SpeechRecognitionApi = window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;
  const voice = { recognition: null };
  const stopVoice = (micButton) => {
    voice.recognition?.stop();
    voice.recognition = null;
    micButton?.setAttribute('aria-pressed', 'false');
  };
  const toggleVoice = ({ input, micButton }) => {
    if (!SpeechRecognitionApi) return;
    if (voice.recognition) return stopVoice(micButton);
    const base = input.value ? `${input.value} ` : '';
    const next = new SpeechRecognitionApi();
    next.lang = 'zh-TW';
    next.interimResults = true;
    next.continuous = false;
    next.onresult = (event) => {
      input.value = base + [...event.results].map((result) => result[0].transcript).join('');
    };
    next.onerror = (event) => toast(`語音輸入失敗：${event.error}`);
    next.onend = () => {
      if (voice.recognition === next) stopVoice(micButton);
    };
    voice.recognition = next;
    micButton.setAttribute('aria-pressed', 'true');
    try {
      next.start();
      input.focus();
    } catch (error) {
      toast(`語音輸入無法開始：${error.message ?? error}`);
      stopVoice(micButton);
    }
  };

  const waitForAgent = (agentId) =>
    new Promise((resolve, reject) => {
      const deadline = Date.now() + SWITCH_WAIT_MS;
      const poll = () => {
        if (app().terminalState().shownAgentId === agentId && visibleXterm()) return resolve(app().terminalOf(visibleXterm()));
        if (Date.now() > deadline) return reject(new Error('切不到那個 agent'));
        setTimeout(poll, POLL_MS);
      };
      poll();
    });

  let isSending = false;
  const send = async () => {
    const { composer } = state;
    const text = composer.input.value.trim();
    const agentId = targetId();
    const directory = newDirectory();
    if (isSending) return;
    if (directory == null && agentId == null) return toast('找不到 Claude agent，也沒有可以開新 session 的專案資料夾');
    if (!text && state.attachments.length === 0) return toast('先用 ✂ 截一塊畫面，或打字說點什麼');
    isSending = true;
    try {
      const imagePaths = await Promise.all(state.attachments.map((attachment) => (attachment.image ? invoke('save_clipboard_image', attachment.image) : '')));
      const message = composeMessage({ attachments: state.attachments, imagePaths, text });
      if (directory != null) {
        // 新開一個 Claude：準備好後送出這則訊息，這個瀏覽器變成它專屬的（顯示在它的工作區）
        const browserId = state.browserId;
        const intro = `（內建瀏覽器 ${browserId} 已經開著，要看網頁請用 browser_* 工具。）\n`;
        const newId = await app().launchClaudeWith({ directory, name: '瀏覽器助手', message: intro + message });
        window.__paWorkspace?.adopt({ agentId: newId, browserId });
        window.__paWorkspace?.reveal({ agentId: newId, mode: 'browser' });
      } else {
        await pasteToClaude({ agentId, message });
      }
      state.attachments = [];
      stopVoice(composer.element.querySelector('.pa-bs-mic'));
      composer.input.value = '';
      renderComposer();
    } catch (error) {
      toast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    } finally {
      isSending = false;
    }
  };

  // 瀏覽器角色不是 Claude：切到選定的 Claude agent 再貼、送出
  const pasteToClaude = async ({ agentId, message }) => {
    if (app().terminalState().shownAgentId !== agentId) app().activateAgent?.(agentId);
    const terminal = await waitForAgent(agentId);
    terminal.paste(message);
    setTimeout(() => terminal.input('\r'), REPLY_SUBMIT_DELAY_MS);
  };

  // 彈出視窗（dist/browser-window.html）的對話列送出：截圖已存成檔，這裡組訊息貼給 Claude。
  // 綁在某個 session 的瀏覽器送給那個 session，其他送給「送給」選的／最近看過的 Claude
  const deliver = async (id, { attachments, imagePaths, text, agentId: chosen = null }) => {
    // 彈出視窗「送給」選的；沒選（或那個 session 已經不在）就送給瀏覽器屬於的 session，再沒有就是最近看過的 Claude
    const agentId = claudeAgents().includes(chosen) ? chosen : (window.__paWorkspace?.ownerOf(id) ?? targetId());
    if (agentId == null) return toast('找不到 Claude agent，先開一個 Claude 再送');
    try {
      await pasteToClaude({ agentId, message: composeMessage({ attachments, imagePaths, text }) });
    } catch (error) {
      toast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    }
  };

  // ---- 對話列 ----

  const ensureComposer = () => {
    if (state.composer) return state.composer;
    const element = document.createElement('div');
    element.id = COMPOSER_ID;
    const chips = document.createElement('div');
    chips.className = 'pa-bs-chips';
    const input = Object.assign(document.createElement('input'), { placeholder: '對 Claude 說…（Enter 送出；可以先用上面的 ✂ 截圖標註要問的地方）', spellcheck: false });
    // 輸入框裡的按鍵不要傳給底下的終端機或 app 的快捷鍵
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter' && !event.isComposing) send();
    });
    // 語音輸入：說完轉成文字接在輸入框後面（瀏覽器內建的語音辨識，中文）；不支援的環境不顯示
    const micButton = Object.assign(document.createElement('button'), { type: 'button', textContent: '🎤', title: '語音輸入（說完會自動轉成文字）', className: 'pa-bs-mic' });
    micButton.hidden = !SpeechRecognitionApi;
    // 按下去不要讓按鈕搶走輸入框的焦點
    micButton.addEventListener('mousedown', (event) => event.preventDefault());
    micButton.addEventListener('click', () => toggleVoice({ input, micButton }));
    const select = document.createElement('select');
    select.title = '要送給哪一個 Claude';
    select.addEventListener('change', () => {
      state.target = select.value.startsWith(NEW_PREFIX) ? select.value : Number(select.value);
    });
    const sendButton = Object.assign(document.createElement('button'), { type: 'button', textContent: '送出' });
    sendButton.addEventListener('click', send);
    const controls = Object.assign(document.createElement('div'), { className: 'pa-bs-controls' });
    controls.append(chips, input, micButton, Object.assign(document.createElement('span'), { textContent: '送給' }), select, sendButton);
    const publicNote = Object.assign(document.createElement('div'), {
      className: 'pa-bs-public',
      textContent: '這是你的公開網址：用網頁右下角的「💬 留言給作者」「📌 標註」送出，會出現在「🔗 公開網址」，要不要送給 Claude 在那裡決定',
    });
    element.append(controls, publicNote);
    element.style.display = 'none';
    document.body.append(element);
    state.composer = { element, controls, publicNote, chips, input, select, optionsKey: '', chipsKey: '' };
    return state.composer;
  };

  // 縮圖的網址每個選取只做一次（對話列每 150ms 會被呼叫一次，不能每次都重做）
  const thumbOf = (attachment) => (attachment.thumb ??= URL.createObjectURL(new Blob([attachment.image], { type: 'image/png' })));

  function renderComposer() {
    const { chips, select, optionsKey, chipsKey, controls, publicNote } = ensureComposer();
    controls.hidden = state.isPublic;
    publicNote.hidden = !state.isPublic;
    refreshModeButtons();
    const nextChipsKey = state.attachments.map((attachment, index) => `${index}:${attachment.kind}:${attachment.image?.length ?? 0}`).join('|');
    if (nextChipsKey !== chipsKey) chips.replaceChildren(
      ...state.attachments.map((attachment) => {
        const chip = document.createElement('div');
        chip.className = 'pa-bs-chip';
        chip.title = attachment.dom?.selector ?? '';
        if (attachment.image) chip.append(Object.assign(document.createElement('img'), { src: thumbOf(attachment) }));
        const label = attachment.kind === 'element' ? `▢ ${attachment.dom?.tag ?? ''}${attachment.dom?.text ? ` 「${attachment.dom.text.slice(0, 16)}」` : ''}` : KIND_LABEL.region;
        const remove = Object.assign(document.createElement('button'), { type: 'button', textContent: '✕', title: '移除' });
        remove.addEventListener('click', () => {
          if (attachment.thumb) URL.revokeObjectURL(attachment.thumb);
          state.attachments = state.attachments.filter((other) => other !== attachment);
          renderComposer();
        });
        chip.append(Object.assign(document.createElement('span'), { textContent: label }), remove);
        return chip;
      }),
    );
    state.composer.chipsKey = nextChipsKey;
    // 「送給」選單：現在有哪些 Claude agent
    const agents = claudeAgents();
    const folders = directories();
    const picked = newDirectory();
    const key = `${agents.join(',')}|${agents.map((id) => app().agentNameOf?.(id)).join(',')}|${targetId()}|${folders.map((folder) => folder.name).join(',')}|${picked?.path ?? ''}`;
    if (key !== optionsKey) {
      state.composer.optionsKey = key;
      const option = ({ value, text, selected }) => Object.assign(document.createElement('option'), { value, textContent: text, selected });
      select.replaceChildren(
        ...agents.map((id) => option({ value: String(id), text: app().agentNameOf?.(id) || `agent ${id}`, selected: picked == null && id === targetId() })),
        ...folders.map((folder, index) => option({ value: `${NEW_PREFIX}${index}`, text: `＋ 新開 Claude：${folder.name}`, selected: picked?.path === folder.path })),
      );
    }
  }

  // browser.js 每次同步時呼叫：rect 是網頁區域（含對話列）的位置；null＝現在沒有在看瀏覽器角色
  const layout = (next) => {
    if (!next) {
      state.browserId = null;
      if (state.mode) {
        state.mode = null;
        refreshModeButtons();
      }
      if (state.composer) state.composer.element.style.display = 'none';
      return;
    }
    state.locked = next.targetAgent ?? null;
    state.webArea = next.webArea ? { left: next.webArea.left, top: next.webArea.top, width: next.webArea.right - next.webArea.left, height: next.webArea.bottom - next.webArea.top } : null;
    if (state.composer) state.composer.select.style.display = state.locked != null ? 'none' : '';
    if (state.browserId !== next.id) {
      state.browserId = next.id;
      state.mode = null;
      refreshModeButtons();
    }
    checkPublic(next.id);
    const { element } = ensureComposer();
    Object.assign(element.style, { display: 'flex', left: `${next.rect.left}px`, top: `${next.rect.bottom - BOTTOM_HEIGHT}px`, width: `${next.rect.width}px`, height: `${BOTTOM_HEIGHT}px` });
    renderComposer();
  };

  const css = `
    .${MODE_BUTTON_CLASS}[aria-pressed="true"] { background: var(--color-accent, #5b4bd5) !important; border-color: var(--color-accent-bright, #8b7bff) !important; }
    #${COMPOSER_ID} {
      position: fixed; z-index: 55; box-sizing: border-box; align-items: center; gap: 6px; padding: 5px 8px;
      background: var(--color-bg, #1e1e2e); border-top: 2px solid var(--color-border, #4a4a6a); color: var(--color-text, #ffffffe6);
      font: 13px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${COMPOSER_ID} .pa-bs-controls { flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px; }
    #${COMPOSER_ID} .pa-bs-controls[hidden], #${COMPOSER_ID} .pa-bs-public[hidden], .${MODE_BUTTON_CLASS}[hidden] { display: none !important; }
    #${COMPOSER_ID} .pa-bs-public { flex: 1; color: var(--color-text-muted, #ffffff99); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${COMPOSER_ID} .pa-bs-chips { display: flex; gap: 4px; max-width: 45%; overflow-x: auto; scrollbar-width: none; }
    #${COMPOSER_ID} .pa-bs-chip { flex: none; display: flex; align-items: center; gap: 4px; padding: 2px 4px; border: 1px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); }
    #${COMPOSER_ID} .pa-bs-chip img { height: 28px; max-width: 64px; object-fit: cover; background: #fff; }
    #${COMPOSER_ID} .pa-bs-chip button { cursor: pointer; padding: 0 3px; background: transparent; color: inherit; border: 0; opacity: .6; }
    #${COMPOSER_ID} input { flex: 1; min-width: 0; height: 30px; box-sizing: border-box; padding: 0 8px; font: inherit; background: var(--color-bg-dark, #181828); color: inherit; border: 1px solid var(--color-border, #4a4a6a); outline: none; }
    #${COMPOSER_ID} input:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${COMPOSER_ID} select { height: 30px; max-width: 150px; font: inherit; background: var(--color-bg-dark, #181828); color: inherit; border: 1px solid var(--color-border, #4a4a6a); }
    #${COMPOSER_ID} > .pa-bs-mic { padding: 0 8px; font-size: 14px; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${COMPOSER_ID} > .pa-bs-mic[aria-pressed="true"] { background: #c4352f; }
    #${COMPOSER_ID} > button { height: 30px; padding: 0 14px; cursor: pointer; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-accent, #5b4bd5); }
    #pa-browser-toast {
      position: fixed; z-index: 1001; left: 50%; bottom: 24px; transform: translateX(-50%); padding: 8px 16px; max-width: 70vw;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", sans-serif;
    }
    #pa-browser-toast[hidden] { display: none; }
  `;

  // F1：焦點在網頁裡時由 Rust 轉進來（recording.rs 的 listen_hotkey）；不是這裡在看的瀏覽器按的就不管
  window.__paAnnotateHotkey = (id = null) => (id == null || id === state.browserId) && void annotate();
  window.__paBrowserSelect = { BOTTOM_HEIGHT, attach, layout, receive, deliver, claudeAgents, defaultTarget: () => targetId() };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    // 記住最近看過的 Claude agent，當「送給」的預設
    window.__paEvery(() => {
      const shown = app().terminalState().shownAgentId;
      if (isClaudeAgent(shown)) state.lastClaude = shown;
    }, TRACK_MS);
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
