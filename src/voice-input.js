// 語音輸入（所有 agent 通用）：終端機右下角的「🎤」（離輸入框近）或快捷鍵 Ctrl+Shift+M 開始／停止聽，旁邊的「⏎」按鈕等於按 Enter 送出，說的話轉成文字（固定正體中文），
// 貼進目前正在顯示的終端機的輸入框，但不按 Enter —— 語音辨識常有錯字（尤其是英文詞），讓使用者看過、改過再自己送出。
// 用瀏覽器內建的語音辨識（SpeechRecognition）：要連網、第一次可能會問麥克風權限；環境不支援時整顆按鈕不出現。
// 快捷鍵可以自訂（左下「設定」面板的「語音快捷鍵」，記在 localStorage，預設 Ctrl+Shift+M，也可以清掉不設）。
// 麥克風旁還有一顆「📄」：請這個 Claude 用內建的 answer-me-with-html skill 直接做一頁 HTML（見 askForHtml）。
// 「❓」：請這個 Claude 用內建的 ask-me skill，把不確定的地方拿出來問你（見 askForQuestions）。
// 說話中的暫時結果顯示在畫面下方的小字幕，辨識完成的句子才貼進終端機。換到別的 agent 就自動停止，免得貼錯地方。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const Recognition = window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;
  if (!Recognition) return;

  const HOTKEY_KEY = 'pixel-agents-app:voice-hotkey';
  const DEFAULT_HOTKEY = { ctrlKey: true, shiftKey: true, altKey: false, metaKey: false, code: 'KeyM' };
  const TOGGLE_ID = 'pa-voice-fab';
  const SEND_ID = 'pa-voice-send';
  const HTML_ID = 'pa-html-ask';
  const BMAD_ID = 'pa-bmad-ask';
  const ASK_ID = 'pa-ask-me';
  const ASK_POPOVER_ID = 'pa-ask-me-pop';
  const ASK_SKILL_COMMAND = '/pixel-agents-app:ask-me';
  // 輸入框留白時，請 Claude 問的事
  const DEFAULT_ASK_REQUEST = '針對剛剛的內容，有不確定的地方都拿出來問我';
  const HTML_POPOVER_ID = 'pa-html-ask-pop';
  const BROWSER_ID = 'pa-browser-ask';
  const BROWSER_POPOVER_ID = 'pa-browser-ask-pop';
  const BROWSER_SKILL_COMMAND = '/pixel-agents-app:app-browser';
  // 輸入框留白時，請 Claude 做的事
  const DEFAULT_BROWSER_REQUEST = '針對剛剛的內容，用內建瀏覽器幫我查';
  // 小程式內建的 skill 完整名稱（plugin 名稱：skill 名稱），用斜線指令叫它一定會載入
  const HTML_SKILL_COMMAND = '/pixel-agents-app:answer-me-with-html';
  // 輸入框留白時，請 Claude 做的事
  const DEFAULT_HTML_REQUEST = '把剛剛的內容整理成一頁 HTML';
  // 兩顆按鈕之間的距離
  const GAP_PX = 8;
  const SUBMIT_DELAY_MS = 150;
  // 麥克風離終端機右下角的距離
  const EDGE_PX = 18;
  // 離終端機底邊的距離：小一點，才不會蓋到 Claude 輸入框的框線
  const BOTTOM_EDGE_PX = 6;
  const SIZE_PX = 40;
  const CAPTION_ID = 'pa-voice-caption';
  const LANGUAGE = 'zh-TW';
  const WATCH_MS = 500;
  const TOAST_MS = 3000;

  const app = () => window.__pixelAgentsApp;
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;
  const shownAgentId = () => app()?.terminalState?.().shownAgentId ?? null;

  const state = { recognition: null, agentId: null };

  // ---- 工具列按鈕要不要出現（左下「設定」面板的「工具列按鈕」，記在 localStorage，預設全部出現）----

  // 預設在畫面上由右往左的順序（Claude 專用的按鈕在不是 Claude 的畫面不佔位）；使用者可以在設定裡自訂，見 orderedToolbarButtons
  const TOOLBAR_BUTTONS = [
    { name: 'bmad', label: '🎭 BMAD 角色', isClaudeOnly: true },
    { name: 'voice', label: '🎤 語音輸入', isClaudeOnly: false },
    { name: 'send', label: '⏎ 送出', isClaudeOnly: false },
    { name: 'html', label: '📄 HTML 頁面', isClaudeOnly: true },
    { name: 'ask', label: '❓ 問我', isClaudeOnly: true },
    { name: 'browser', label: '🔍 內建瀏覽器', isClaudeOnly: true },
  ];
  const HIDDEN_BUTTONS_KEY = 'pixel-agents-app:toolbar-hidden';
  const readHiddenButtons = () => {
    try {
      return new Set(JSON.parse(localStorage.getItem(HIDDEN_BUTTONS_KEY) ?? '[]'));
    } catch {
      return new Set();
    }
  };
  const hiddenButtons = { names: readHiddenButtons() };
  const isToolbarButtonOn = (name) => !hiddenButtons.names.has(name);
  const setToolbarButton = ({ name, isOn }) => {
    hiddenButtons.names = new Set([...hiddenButtons.names].filter((hidden) => hidden !== name));
    if (!isOn) hiddenButtons.names.add(name);
    try {
      localStorage.setItem(HIDDEN_BUTTONS_KEY, JSON.stringify([...hiddenButtons.names]));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };
  // 順序：記下來的是「畫面上由左到右」的按鈕名字（設定清單由上到下就是這個順序）。預設是 TOOLBAR_BUTTONS 反過來；
  // 記的清單裡沒有的名字（之後新增的按鈕、或存壞了）接在後面，不認得的名字丟掉
  const ORDER_KEY = 'pixel-agents-app:toolbar-order';
  const DEFAULT_ORDER = [...TOOLBAR_BUTTONS].reverse().map(({ name }) => name);
  const normalizeOrder = (saved) => {
    const known = (Array.isArray(saved) ? saved : []).filter((name, index, all) => DEFAULT_ORDER.includes(name) && all.indexOf(name) === index);
    return [...known, ...DEFAULT_ORDER.filter((name) => !known.includes(name))];
  };
  // 把 name 往前（delta -1，畫面更左）或往後（delta 1，更右）挪一格；已經在邊界就原樣回傳
  const movedOrder = ({ order, name, delta }) => {
    const from = order.indexOf(name);
    const to = from + delta;
    if (from === -1 || to < 0 || to >= order.length) return order;
    return order.map((current, index) => (index === from ? order[to] : index === to ? order[from] : current));
  };
  const readOrder = () => {
    try {
      return normalizeOrder(JSON.parse(localStorage.getItem(ORDER_KEY) ?? '[]'));
    } catch {
      return DEFAULT_ORDER;
    }
  };
  const toolbarOrder = { names: readOrder() };
  const orderedToolbarButtons = () => toolbarOrder.names.map((name) => TOOLBAR_BUTTONS.find((button) => button.name === name));
  const moveToolbarButton = ({ name, delta }) => {
    toolbarOrder.names = movedOrder({ order: toolbarOrder.names, name, delta });
    try {
      localStorage.setItem(ORDER_KEY, JSON.stringify(toolbarOrder.names));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };
  window.__paToolbar = {
    get buttons() {
      return orderedToolbarButtons();
    },
    isOn: isToolbarButtonOn,
    set: setToolbarButton,
    move: moveToolbarButton,
  };

  // ---- 快捷鍵（可自訂）----

  // null＝不設快捷鍵
  const readHotkey = () => {
    try {
      const saved = localStorage.getItem(HOTKEY_KEY);
      return saved === null ? DEFAULT_HOTKEY : JSON.parse(saved);
    } catch {
      return DEFAULT_HOTKEY;
    }
  };
  const hotkey = { value: readHotkey() };
  const saveHotkey = (next) => {
    hotkey.value = next;
    try {
      localStorage.setItem(HOTKEY_KEY, JSON.stringify(next));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
    refreshTitle();
  };

  // KeyM → M、Digit1 → 1，其他（F5、Space、ArrowUp…）照 code 的名字
  const keyNameOf = (code) => code.replace(/^Key/, '').replace(/^Digit/, '');
  const MODIFIER_CODES = /^(Control|Shift|Alt|Meta)(Left|Right)$/;
  const labelOf = (value) =>
    value ? [value.ctrlKey && 'Ctrl', value.altKey && 'Alt', value.shiftKey && 'Shift', value.metaKey && (/Mac/.test(navigator.platform) ? 'Cmd' : 'Win'), keyNameOf(value.code)].filter(Boolean).join('+') : '未設定';
  const matches = ({ event, value }) =>
    Boolean(value) && event.code === value.code && event.ctrlKey === value.ctrlKey && event.shiftKey === value.shiftKey && event.altKey === value.altKey && event.metaKey === value.metaKey;

  // 設定面板用：等使用者按下一個組合，回傳 { hotkey, label }；Esc 取消（hotkey 不變）、Backspace 清掉。
  // 沒按修飾鍵（Ctrl／Alt／Cmd／Win）的單一按鍵不收，不然打字就會觸發語音
  let isRecording = false;
  const record = () =>
    new Promise((resolve) => {
      isRecording = true;
      const onKey = (event) => {
        if (MODIFIER_CODES.test(event.code)) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        if (event.code === 'Escape') return finish({ hotkey: hotkey.value, note: '已取消' });
        if (event.code === 'Backspace') return finish({ hotkey: null, note: '已清除，不設快捷鍵' });
        if (!(event.ctrlKey || event.altKey || event.metaKey)) return void say({ text: '快捷鍵要搭配 Ctrl、Alt 或 Cmd／Win 其中一個' });
        finish({ hotkey: { ctrlKey: event.ctrlKey, shiftKey: event.shiftKey, altKey: event.altKey, metaKey: event.metaKey, code: event.code }, note: '' });
      };
      const finish = ({ hotkey: next, note }) => {
        window.removeEventListener('keydown', onKey, true);
        isRecording = false;
        saveHotkey(next);
        resolve({ label: labelOf(next), note });
      };
      window.addEventListener('keydown', onKey, true);
    });

  const refreshTitle = () => {
    const button = document.getElementById(TOGGLE_ID);
    if (button) button.title = `語音輸入${hotkey.value ? `（${labelOf(hotkey.value)}）` : ''}：說的話會貼進終端機的輸入框，不會自動送出`;
  };
  window.__paVoice = { label: () => labelOf(hotkey.value), record };

  const caption = () => {
    const existing = document.getElementById(CAPTION_ID);
    if (existing) return existing;
    const created = Object.assign(document.createElement('div'), { id: CAPTION_ID });
    created.hidden = true;
    document.body.append(created);
    return created;
  };
  let captionTimer = null;
  const say = ({ text, isSticky = false }) => {
    const bubble = caption();
    bubble.textContent = text;
    bubble.hidden = !text;
    clearTimeout(captionTimer);
    if (!isSticky && text) captionTimer = setTimeout(() => (bubble.hidden = true), TOAST_MS);
  };

  const updateToggle = () => document.getElementById(TOGGLE_ID)?.setAttribute('aria-pressed', String(Boolean(state.recognition)));

  const stop = () => {
    const { recognition } = state;
    state.recognition = null;
    recognition?.stop();
    updateToggle();
    say({ text: '' });
  };

  const start = () => {
    const agentId = shownAgentId();
    if (agentId == null || !visibleXterm()) return say({ text: '先進到一個 agent 的終端機，才能用語音輸入' });
    const recognition = new Recognition();
    recognition.lang = LANGUAGE;
    recognition.interimResults = true;
    recognition.continuous = true;
    recognition.onresult = (event) => {
      const results = [...event.results].slice(event.resultIndex);
      const finalText = results.filter((result) => result.isFinal).map((result) => result[0].transcript).join('');
      const interimText = results.filter((result) => !result.isFinal).map((result) => result[0].transcript).join('');
      if (finalText) {
        const xterm = visibleXterm();
        const terminal = xterm ? app().terminalOf(xterm) : null;
        // 只貼文字、不按 Enter
        terminal?.paste(finalText);
        terminal?.focus();
      }
      // 按停止後，辨識還會把最後一段話送回來一次：那時候已經不在聽了，不要再把「聆聽中」的提示叫出來
      if (state.recognition === recognition) say({ text: interimText ? `🎤 ${interimText}` : '🎤 聆聽中…（再按一次停止）', isSticky: true });
    };
    recognition.onerror = (event) => {
      // no-speech：一陣子沒人說話，辨識自己結束，不算錯誤
      if (event.error !== 'no-speech' && event.error !== 'aborted') say({ text: `語音輸入失敗：${event.error}${event.error === 'not-allowed' ? '（沒有麥克風權限）' : event.error === 'network' ? '（需要連網）' : ''}` });
    };
    recognition.onend = () => {
      if (state.recognition === recognition) stop();
    };
    state.recognition = recognition;
    state.agentId = agentId;
    try {
      recognition.start();
      updateToggle();
      say({ text: '🎤 聆聽中…（再按一次停止）', isSticky: true });
    } catch (error) {
      state.recognition = null;
      say({ text: `語音輸入無法開始：${error.message ?? error}` });
    }
  };

  // 游標一律留在終端機（Claude 的輸入框）：說完直接按 Enter 送出、或自己動手改字都不用再點一下輸入框
  const focusTerminal = () => {
    const xterm = visibleXterm();
    if (xterm) app().terminalOf(xterm)?.focus();
  };
  const toggle = () => {
    if (state.recognition) stop();
    else start();
    focusTerminal();
  };

  // 「送出」＝在終端機按一下 Enter：說完（或自己改完字）可以用滑鼠點，不一定要摸鍵盤。送出前先停止聽，免得後面的話貼進下一則
  const send = () => {
    stop();
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    terminal?.input('\r');
    terminal?.focus();
  };

  // 這個 agent 是不是 Claude（普通終端機沒有 skill 可以叫）：有 session 或名字不是「終端機」
  const isClaudeAgent = (agentId) => agentId != null && (Boolean(app().sessionOf(agentId)) || !/^終端機( \d+)?$/.test(app().agentNameOf?.(agentId) ?? ''));

  const closeHtmlPopover = () => {
    document.getElementById(HTML_POPOVER_ID)?.remove();
    document.getElementById(HTML_ID)?.setAttribute('aria-expanded', 'false');
  };

  // 貼進目前顯示的 Claude 並送出
  const submitToShownClaude = (text) => {
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return;
    terminal.paste(text);
    // 貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
    terminal.focus();
  };

  // 直接叫 Claude 用 answer-me-with-html 做：斜線指令一定載入這個 skill，後面接你要做什麼（沒寫就是整理剛剛的內容）
  const askForHtml = (request) => {
    submitToShownClaude(`${HTML_SKILL_COMMAND} 請用這個 skill 產生 HTML 頁面（開在終端機右邊）：${request.trim() || DEFAULT_HTML_REQUEST}`);
    closeHtmlPopover();
  };

  const closeBrowserPopover = () => {
    document.getElementById(BROWSER_POPOVER_ID)?.remove();
    document.getElementById(BROWSER_ID)?.setAttribute('aria-expanded', 'false');
  };

  // 叫 Claude 用內建瀏覽器查：斜線指令一定載入 app-browser skill，後面再明講不要用 Chrome（使用者全域設定可能寫別的做法）
  const askForBrowser = (request) => {
    submitToShownClaude(`${BROWSER_SKILL_COMMAND} 請用小黑工作室的內建瀏覽器（pixel-agents 的 browser_* 工具）來做，不要用 Chrome：${request.trim() || DEFAULT_BROWSER_REQUEST}`);
    closeBrowserPopover();
  };

  const openBrowserPopover = (anchor) => {
    if (document.getElementById(BROWSER_POPOVER_ID)) return closeBrowserPopover();
    const popover = Object.assign(document.createElement('div'), { id: BROWSER_POPOVER_ID });
    const input = Object.assign(document.createElement('textarea'), { rows: 3, spellcheck: false, placeholder: '要用內建瀏覽器查什麼？（留白＝針對剛剛的內容查）　Enter 送出、Esc 取消' });
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') {
        closeBrowserPopover();
        visibleXterm() && app().terminalOf(visibleXterm())?.focus();
      } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        askForBrowser(input.value);
      }
    });
    const go = Object.assign(document.createElement('button'), { type: 'button', textContent: '去查' });
    go.addEventListener('click', () => askForBrowser(input.value));
    popover.append(window.__paVoiceField?.withMic(input) ?? input, go);
    document.body.append(popover);
    const rect = anchor.getBoundingClientRect();
    // 從按鈕左緣往右展開；超出視窗右邊就往左收
    const left = Math.max(GAP_PX, Math.min(rect.left, window.innerWidth - popover.offsetWidth - GAP_PX));
    Object.assign(popover.style, { left: `${left}px`, bottom: `${window.innerHeight - rect.top + GAP_PX}px` });
    anchor.setAttribute('aria-expanded', 'true');
    input.focus();
  };

  const closeAskPopover = () => {
    document.getElementById(ASK_POPOVER_ID)?.remove();
    document.getElementById(ASK_ID)?.setAttribute('aria-expanded', 'false');
  };

  // 叫 Claude 用 ask-me 問你：斜線指令一定載入這個 skill，後面接要討論什麼（沒寫就是剛剛的內容）
  const askForQuestions = (request) => {
    submitToShownClaude(`${ASK_SKILL_COMMAND} ${request.trim() || DEFAULT_ASK_REQUEST}`);
    closeAskPopover();
  };

  const openAskPopover = (anchor) => {
    if (document.getElementById(ASK_POPOVER_ID)) return closeAskPopover();
    const popover = Object.assign(document.createElement('div'), { id: ASK_POPOVER_ID });
    const input = Object.assign(document.createElement('textarea'), { rows: 3, spellcheck: false, placeholder: '想討論什麼？（留白＝針對剛剛的內容問我）　Enter 送出、Esc 取消' });
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') {
        closeAskPopover();
        visibleXterm() && app().terminalOf(visibleXterm())?.focus();
      } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        askForQuestions(input.value);
      }
    });
    const go = Object.assign(document.createElement('button'), { type: 'button', textContent: '問我' });
    go.addEventListener('click', () => askForQuestions(input.value));
    popover.append(window.__paVoiceField?.withMic(input) ?? input, go);
    document.body.append(popover);
    const rect = anchor.getBoundingClientRect();
    // 從按鈕左緣往右展開；視窗窄時會超出右邊，就往左收
    const left = Math.max(GAP_PX, Math.min(rect.left, window.innerWidth - popover.offsetWidth - GAP_PX));
    Object.assign(popover.style, { left: `${left}px`, bottom: `${window.innerHeight - rect.top + GAP_PX}px` });
    anchor.setAttribute('aria-expanded', 'true');
    input.focus();
  };

  const openHtmlPopover = (anchor) => {
    if (document.getElementById(HTML_POPOVER_ID)) return closeHtmlPopover();
    const popover = Object.assign(document.createElement('div'), { id: HTML_POPOVER_ID });
    const input = Object.assign(document.createElement('textarea'), { rows: 3, spellcheck: false, placeholder: '要做什麼 HTML？（留白＝把剛剛的內容整理成一頁）　Enter 送出、Esc 取消' });
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') {
        closeHtmlPopover();
        visibleXterm() && app().terminalOf(visibleXterm())?.focus();
      } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        askForHtml(input.value);
      }
    });
    const go = Object.assign(document.createElement('button'), { type: 'button', textContent: '產生' });
    go.addEventListener('click', () => askForHtml(input.value));
    popover.append(window.__paVoiceField?.withMic(input) ?? input, go);
    document.body.append(popover);
    const rect = anchor.getBoundingClientRect();
    // 從按鈕左緣往右展開；超出視窗右邊就往左收
    const left = Math.max(GAP_PX, Math.min(rect.left, window.innerWidth - popover.offsetWidth - GAP_PX));
    Object.assign(popover.style, { left: `${left}px`, bottom: `${window.innerHeight - rect.top + GAP_PX}px` });
    anchor.setAttribute('aria-expanded', 'true');
    input.focus();
  };

  // 浮在正在顯示的終端機的右下角（Claude 的輸入框在最下面，麥克風就在旁邊）；沒有終端機顯示（辦公室畫面）就藏起來
  const placeToggle = () => {
    const xterm = visibleXterm();
    let button = document.getElementById(TOGGLE_ID);
    if (!button) {
      button = Object.assign(document.createElement('button'), { id: TOGGLE_ID, type: 'button', textContent: '🎤' });
      refreshTitle();
      // 按下去不要讓按鈕搶走焦點（mousedown 預設會把焦點移到按鈕上）
      button.addEventListener('mousedown', (event) => event.preventDefault());
      button.addEventListener('click', toggle);
      document.body.append(button);
    }
    let sendButton = document.getElementById(SEND_ID);
    if (!sendButton) {
      sendButton = Object.assign(document.createElement('button'), { id: SEND_ID, type: 'button', textContent: '⏎', title: '送出（相當於在輸入框按 Enter）' });
      sendButton.addEventListener('mousedown', (event) => event.preventDefault());
      sendButton.addEventListener('click', send);
      document.body.append(sendButton);
    }
    let htmlButton = document.getElementById(HTML_ID);
    if (!htmlButton) {
      htmlButton = Object.assign(document.createElement('button'), { id: HTML_ID, type: 'button', textContent: '📄', title: '請 Claude 用內建的 HTML 頁面 skill 直接做（可以先寫要做什麼）' });
      htmlButton.addEventListener('mousedown', (event) => event.preventDefault());
      htmlButton.addEventListener('click', () => openHtmlPopover(htmlButton));
      document.body.append(htmlButton);
    }
    // 🎭 BMAD 角色：session 的畫面沒有左下的工具列，從這裡叫角色出來討論
    let bmadButton = document.getElementById(BMAD_ID);
    if (!bmadButton) {
      bmadButton = Object.assign(document.createElement('button'), { id: BMAD_ID, type: 'button', textContent: '🎭', title: '叫 BMAD 角色進這段對話討論（分析師、PM、架構師、開發…）\n（要開新的角色 Claude，用頭像欄的 🎭）' });
      bmadButton.addEventListener('mousedown', (event) => event.preventDefault());
      bmadButton.addEventListener('click', () => window.__paBmad?.toggle(bmadButton));
      document.body.append(bmadButton);
    }
    let askButton = document.getElementById(ASK_ID);
    if (!askButton) {
      askButton = Object.assign(document.createElement('button'), { id: ASK_ID, type: 'button', textContent: '❓', title: '請 Claude 用內建的 ask-me skill 把不確定的地方拿出來問你（可以先寫要討論什麼）' });
      askButton.addEventListener('mousedown', (event) => event.preventDefault());
      askButton.addEventListener('click', () => openAskPopover(askButton));
      document.body.append(askButton);
    }
    let browserButton = document.getElementById(BROWSER_ID);
    if (!browserButton) {
      browserButton = Object.assign(document.createElement('button'), { id: BROWSER_ID, type: 'button', textContent: '🔍', title: '請 Claude 用小黑工作室的內建瀏覽器查（可以先寫要查什麼）' });
      browserButton.addEventListener('mousedown', (event) => event.preventDefault());
      browserButton.addEventListener('click', () => openBrowserPopover(browserButton));
      document.body.append(browserButton);
    }
    const buttonOf = { bmad: bmadButton, voice: button, send: sendButton, html: htmlButton, ask: askButton, browser: browserButton };
    // 瀏覽器角色的畫面有自己的對話列（browser-select.js），這幾顆按鈕會蓋住它，所以藏起來
    const isBrowserAgent = /^瀏覽器( \d+)?$/.test(app().agentNameOf?.(shownAgentId()) ?? '');
    if (!xterm || isBrowserAgent) {
      Object.values(buttonOf).forEach((node) => (node.style.display = 'none'));
      closeHtmlPopover();
      closeAskPopover();
      closeBrowserPopover();
      return;
    }
    const rect = (xterm.parentElement ?? xterm).getBoundingClientRect();
    const top = `${rect.bottom - SIZE_PX - BOTTOM_EDGE_PX}px`;
    // 依設定的順序由左到右排，靠右邊貼齊（slot 0 是最右邊）；設定裡關掉的、以及不是 Claude 時的 Claude 專用按鈕都不佔位，其他的自動補上
    const isClaude = isClaudeAgent(shownAgentId());
    const leftOfSlot = (slot) => `${rect.right - SIZE_PX * (slot + 1) - EDGE_PX - GAP_PX * slot}px`;
    const isShown = ({ name, isClaudeOnly }) => isToolbarButtonOn(name) && (isClaude || !isClaudeOnly);
    const shownNames = orderedToolbarButtons().filter(isShown).map(({ name }) => name);
    TOOLBAR_BUTTONS.forEach(({ name }) => {
      const slot = shownNames.length - 1 - shownNames.indexOf(name);
      if (shownNames.indexOf(name) === -1) {
        buttonOf[name].style.display = 'none';
        return;
      }
      Object.assign(buttonOf[name].style, { display: 'flex', left: leftOfSlot(slot), top });
    });
    if (!shownNames.includes('html')) closeHtmlPopover();
    if (!shownNames.includes('ask')) closeAskPopover();
    if (!shownNames.includes('browser')) closeBrowserPopover();
  };

  const css = `
    #${TOGGLE_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; font-size: 18px; border-radius: 50%; opacity: .75; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 0 2px 8px #0008;
    }
    #${SEND_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; font-size: 20px; font-weight: 700; border-radius: 50%; opacity: .85; color: #fff;
      background: var(--color-accent, #5b4bd5); border: 2px solid var(--color-accent-bright, #8b7bff); box-shadow: 0 2px 8px #0008;
    }
    #${HTML_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; font-size: 18px; border-radius: 50%; opacity: .8; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 0 2px 8px #0008;
    }
    #${BMAD_ID}, #${ASK_ID}, #${BROWSER_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; font-size: 18px; border-radius: 50%; opacity: .8; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 0 2px 8px #0008;
    }
    #${BMAD_ID}:hover, #${BMAD_ID}[aria-expanded="true"], #${ASK_ID}:hover, #${ASK_ID}[aria-expanded="true"], #${BROWSER_ID}:hover, #${BROWSER_ID}[aria-expanded="true"] { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${HTML_ID}:hover, #${HTML_ID}[aria-expanded="true"] { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${HTML_POPOVER_ID}, #${ASK_POPOVER_ID}, #${BROWSER_POPOVER_ID} {
      position: fixed; z-index: 1000; width: 340px; display: flex; flex-direction: column; gap: 6px; padding: 8px; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; color: var(--color-text, #ffffffe6);
    }
    #${HTML_POPOVER_ID} textarea, #${ASK_POPOVER_ID} textarea, #${BROWSER_POPOVER_ID} textarea {
      resize: none; padding: 6px 8px; font: inherit; box-sizing: border-box; outline: none;
      background: var(--color-bg-dark, #181828); color: inherit; border: 1px solid var(--color-border, #4a4a6a);
    }
    #${HTML_POPOVER_ID} textarea:focus, #${ASK_POPOVER_ID} textarea:focus, #${BROWSER_POPOVER_ID} textarea:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${HTML_POPOVER_ID} button, #${ASK_POPOVER_ID} button, #${BROWSER_POPOVER_ID} button { cursor: pointer; padding: 6px 0; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-accent, #5b4bd5); }
    #${SEND_ID}:hover { opacity: 1; filter: brightness(1.15); }
    #${TOGGLE_ID}:hover { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${TOGGLE_ID}[aria-pressed="true"] { opacity: 1; background: #c4352f; border-color: #ff8a80; }
    #${CAPTION_ID} {
      position: fixed; z-index: 1002; left: 50%; bottom: 72px; transform: translateX(-50%); max-width: 70vw; padding: 6px 14px;
      font: 15px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008); pointer-events: none;
    }
    #${CAPTION_ID}[hidden] { display: none; }
  `;

  // 快捷鍵：在最前面（capture）攔，終端機有游標時也收得到（正在錄新的快捷鍵時不觸發）
  window.addEventListener(
    'keydown',
    (event) => {
      if (isRecording || !matches({ event, value: hotkey.value })) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      toggle();
    },
    true,
  );

  const init = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    window.__paEvery(() => {
      placeToggle();
      // 換到別的 agent、或沒有終端機顯示了：停止，免得把話貼進別人的輸入框
      if (state.recognition && (shownAgentId() !== state.agentId || !visibleXterm())) stop();
    }, WATCH_MS);
  };

  if (document.body) init();
  else document.addEventListener('DOMContentLoaded', init, { once: true });
})();
