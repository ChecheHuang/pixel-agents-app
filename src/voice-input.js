// 語音輸入（所有 agent 通用）：終端機右下角的「🎤」（離輸入框近）按一下開始／停止聽，或「按住」快捷鍵（預設右 Alt）說話、放開結束，旁邊的「⏎」按鈕等於按 Enter 送出，說的話轉成文字（固定正體中文），
// 貼進目前正在顯示的終端機的輸入框，但不按 Enter —— 語音辨識常有錯字（尤其是英文詞），讓使用者看過、改過再自己送出。
// 用瀏覽器內建的語音辨識（SpeechRecognition）：要連網、第一次可能會問麥克風權限；環境不支援時整顆按鈕不出現。
// 按住說話鍵游標在輸入框（📄 彈窗、網址列、頁面對話列…，見 voice-field.js）裡時，是對那個輸入框說話，不貼進終端機。
// 按住說話鍵可以自訂（左下「設定」面板的「按住說話鍵」，記在 localStorage，預設右 Alt，也可以清掉不設）；只收右側修飾鍵與 F 鍵，一般字元鍵會讓打字觸發語音。
// 麥克風旁還有一顆「📄」：請這個 Claude 用內建的 answer-me-with-html skill 直接做一頁 HTML（見 askForHtml）。
// 「❓」：請這個 Claude 用內建的 ask-me skill，把不確定的地方拿出來問你（見 askForQuestions）。
// 「🎭」：勾選幾個 BMAD 角色，叫他們出來一起討論（見 summonRoles）。
// 說話中的暫時結果顯示在畫面下方的小字幕，辨識完成的句子才貼進終端機。換到別的 agent 就自動停止，免得貼錯地方。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const Recognition = window.__paSpeechRecognition ?? window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;
  if (!Recognition) return;

  // 儲存名稱換過：舊版存的是 Ctrl+Shift+M 這種組合鍵格式，沿用同一個名稱會被誤讀成單一按鍵
  const HOTKEY_KEY = 'pixel-agents-app:voice-hold-key';
  const DEFAULT_HOTKEY = { code: 'AltRight' };
  const TOGGLE_ID = 'pa-voice-fab';
  const SEND_ID = 'pa-voice-send';
  const HTML_ID = 'pa-html-ask';
  const ASK_ID = 'pa-ask-me';
  const ASK_POPOVER_ID = 'pa-ask-me-pop';
  const BMAD_ID = 'pa-bmad-ask';
  // 圓桌討論的 skill 與角色 skill 的名稱開頭（BMAD 裝出來的名字）
  const PARTY_SKILL = 'bmad-party-mode';
  const ROLE_SKILL_PREFIX = 'bmad-agent-';
  // 上次叫了哪幾個角色（skill 名稱）：下次打開先幫你勾好
  const LAST_ROLES_KEY = 'pixel-agents-app:bmad-last-roles';
  const ASK_SKILL_COMMAND = '/pixel-agents-app:ask-me';
  // 輸入框留白時，請 Claude 問的事
  const DEFAULT_ASK_REQUEST = '針對剛剛的內容，有不確定的地方都拿出來問我';
  const HTML_POPOVER_ID = 'pa-html-ask-pop';
  const BROWSER_ID = 'pa-browser-ask';
  const CHROME_ID = 'pa-chrome-ask';
  const CHROME_POPOVER_ID = 'pa-chrome-ask-pop';
  const BROWSER_POPOVER_ID = 'pa-browser-ask-pop';
  const BROWSER_SKILL_COMMAND = '/pixel-agents-app:app-browser';
  const CHROME_SKILL_COMMAND = '/pixel-agents-app:connect-browser';
  const DEFAULT_CHROME_REQUEST = '針對剛剛的內容，用我的 Chrome 幫我查';
  // 狀態重新檢查的間隔：只是讀個檔、連一下本機埠，很便宜；視窗看不到時 __paEvery 不會跑
  const CHROME_STATUS_MS = 15000;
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
  const ERROR_HINTS = {
    'not-allowed': '（沒有麥克風權限：Windows 設定 → 隱私權與安全性 → 麥克風，允許桌面應用程式存取）',
    network: '（連不上語音辨識服務）',
    'service-not-allowed': '（語音辨識服務不可用：Windows 需要有 Microsoft Edge）',
    'audio-capture': '（找不到可用的麥克風）',
  };
  const TOAST_MS = 3000;

  const app = () => window.__pixelAgentsApp;
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;
  const shownAgentId = () => app()?.terminalState?.().shownAgentId ?? null;

  const state = { recognition: null, agentId: null };

  // ---- 工具列按鈕要不要出現（左下「設定」面板的「工具列按鈕」，記在 localStorage，預設全部出現）----

  // 預設在畫面上由右往左的順序（Claude 專用的按鈕在不是 Claude 的畫面不佔位）；使用者可以在設定裡自訂，見 orderedToolbarButtons
  const TOOLBAR_BUTTONS = [
    { name: 'voice', label: '🎤 語音輸入', isClaudeOnly: false },
    { name: 'send', label: '⏎ 送出', isClaudeOnly: false },
    { name: 'html', label: '📄 HTML 頁面', isClaudeOnly: true },
    { name: 'ask', label: '❓ 問我', isClaudeOnly: true },
    { name: 'bmad', label: '🎭 找 BMAD 角色一起討論', isClaudeOnly: true },
    { name: 'browser', label: '🔍 用內建瀏覽器查', isClaudeOnly: true },
    { name: 'chrome', label: '我的 Chrome（用你登入的瀏覽器）', isClaudeOnly: true },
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
    // 把 name 挪到 target 現在的位置（move 一次只能挪一格）
    moveTo: ({ name, target }) => {
      const steps = toolbarOrder.names.indexOf(target) - toolbarOrder.names.indexOf(name);
      Array.from({ length: Math.abs(steps) }).forEach(() => moveToolbarButton({ name, delta: Math.sign(steps) }));
    },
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

  // 只收右側修飾鍵與 F 鍵：左側修飾鍵天天在按組合鍵，一般字元鍵會讓打字觸發語音
  const HOLD_KEY_NAMES = { ControlRight: '右 Ctrl', AltRight: '右 Alt', ShiftRight: '右 Shift', MetaRight: '右 Win' };
  // 這些修飾鍵按住時不擋預設行為（擋了怕影響跟別的鍵的組合）；Alt 要擋：Windows 在 Alt 單獨按下又放開時會喚起視窗選單
  const PASS_THROUGH_CODES = /^(Control|Shift|Meta)(Left|Right)$/;
  const FUNCTION_KEY_CODES = /^F([1-9]|1\d|2[0-4])$/;
  const isAllowedHoldKey = (code) => code in HOLD_KEY_NAMES || FUNCTION_KEY_CODES.test(code);
  const labelOf = (value) => (value ? HOLD_KEY_NAMES[value.code] ?? value.code : '未設定');
  const isHoldKey = (event) => Boolean(hotkey.value) && event.code === hotkey.value.code;

  // 設定面板用：等使用者按下一個鍵，回傳 { label, note }；Esc 取消（不變）、Backspace 清掉
  let isRecording = false;
  const record = () =>
    new Promise((resolve) => {
      isRecording = true;
      const onKey = (event) => {
        event.preventDefault();
        event.stopImmediatePropagation();
        if (event.code === 'Escape') return finish({ hotkey: hotkey.value, note: '已取消' });
        if (event.code === 'Backspace') return finish({ hotkey: null, note: '已清除，不設按住說話鍵' });
        if (!isAllowedHoldKey(event.code)) return void say({ text: '只能用右側的 Ctrl／Alt／Shift／Win，或 F1～F24' });
        finish({ hotkey: { code: event.code }, note: '' });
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
    if (button) button.title = `語音輸入${hotkey.value ? `（按住 ${labelOf(hotkey.value)} 說話）` : ''}：說的話會貼進終端機的輸入框，不會自動送出`;
  };
  // stop 給 voice-field.js 用：輸入框那邊開始聽時，終端機這邊要停掉
  window.__paVoice = { label: () => labelOf(hotkey.value), record, stop: () => stop(), errorHint: (code) => ERROR_HINTS[code] ?? '' };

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

  // 按住中又按了別的鍵（例如右 Alt+Tab）：那是組合鍵不是要說話，直接丟掉這次的辨識（abort 不會再送結果回來）
  const cancel = () => {
    const { recognition } = state;
    state.recognition = null;
    recognition?.abort();
    updateToggle();
    say({ text: '' });
  };

  const start = ({ stopHint = '再按一次停止' } = {}) => {
    const agentId = shownAgentId();
    if (agentId == null || !visibleXterm()) return say({ text: '先進到一個 agent 的終端機，才能用語音輸入' });
    // 輸入框那套（voice-field.js）也停掉，免得兩邊同時在聽
    window.__paVoiceField?.stop();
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
      if (state.recognition === recognition) say({ text: interimText ? `🎤 ${interimText}` : `🎤 聆聽中…（${stopHint}）`, isSticky: true });
    };
    // 失敗時 onend 緊接著會來，不能再把字幕清掉，不然使用者只看到「一閃就結束」、看不到原因
    const failure = { isFailed: false };
    recognition.onerror = (event) => {
      // no-speech：一陣子沒人說話，辨識自己結束，不算錯誤
      if (event.error === 'no-speech' || event.error === 'aborted') return;
      failure.isFailed = true;
      say({ text: `語音輸入失敗：${event.error}${ERROR_HINTS[event.error] ?? ''}`, isSticky: true });
      setTimeout(() => !state.recognition && say({ text: '' }), TOAST_MS * 2);
    };
    recognition.onend = () => {
      if (state.recognition !== recognition) return;
      if (!failure.isFailed) return stop();
      state.recognition = null;
      updateToggle();
    };
    state.recognition = recognition;
    state.agentId = agentId;
    try {
      recognition.start();
      updateToggle();
      say({ text: `🎤 聆聽中…（${stopHint}）`, isSticky: true });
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

  // 值沒變就不寫：placeToggle 每半秒會叫到下面三個 close（不是 Claude 的畫面、辦公室），每次都寫會一直叫醒整頁的監看器
  const markCollapsed = (id) => {
    const anchor = document.getElementById(id);
    if (anchor && anchor.getAttribute('aria-expanded') !== 'false') anchor.setAttribute('aria-expanded', 'false');
  };
  const closeHtmlPopover = () => {
    document.getElementById(HTML_POPOVER_ID)?.remove();
    markCollapsed(HTML_ID);
  };

  // 貼進目前顯示的 Claude 並送出
  const submitToShownClaude = async (text) => {
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return;
    try {
      await app().ensureClaude(shownAgentId());
    } catch (error) {
      return say({ text: error.message });
    }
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
    markCollapsed(BROWSER_ID);
  };

  // 叫 Claude 用內建瀏覽器查：斜線指令一定載入 app-browser skill，後面再明講不要用 Chrome（使用者全域設定可能寫別的做法）
  const askForBrowser = (request) => {
    submitToShownClaude(`${BROWSER_SKILL_COMMAND} 請用工坊的內建瀏覽器（pixel-agents 的 browser_* 工具）來做，不要用 Chrome：${request.trim() || DEFAULT_BROWSER_REQUEST}`);
    closeBrowserPopover();
  };

  // 叫 Claude 接上使用者自己開著的 Chrome（登入狀態、擴充功能都在）。按這顆就是同意用 Chrome，skill 不必再問一次
  const askForChrome = (request) => {
    submitToShownClaude(`${CHROME_SKILL_COMMAND} 我按了「我的 Chrome」，就是同意這次對話用我自己開著的 Chrome，不用再問要不要用、也不要改用內建瀏覽器。請用 pixel-agents 的 chrome_* 工具（chrome_open、chrome_read、chrome_click、chrome_type、chrome_screenshot、chrome_close_tab），不要用 browser_* 和 chrome-devtools。只在你自己開的分頁操作、不要動我開著的分頁，做完把自己開的分頁關掉：${request.trim() || DEFAULT_CHROME_REQUEST}`);
    closeChromePopover();
  };

  // ---- 我的 Chrome（獨立按鈕，跟內建瀏覽器的 🔍 分開）----
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  // off＝Chrome 沒開或沒開遠端除錯；ready＝可以連（第一次要在 Chrome 按允許）；connected＝已連上
  const chromeStatus = { state: 'off', isInstalled: true };
  const CHROME_TITLES = {
    off: '我的 Chrome（還沒連上）：點一下看怎麼開啟',
    ready: '我的 Chrome（可以連線）：請 Claude 用你自己登入的 Chrome 做事',
    connected: '我的 Chrome（已連上）：請 Claude 用你自己登入的 Chrome 做事',
  };
  const applyChromeStatus = () => {
    const button = document.getElementById(CHROME_ID);
    if (!button) return;
    if (button.dataset.state !== chromeStatus.state) button.dataset.state = chromeStatus.state;
    const title = CHROME_TITLES[chromeStatus.state];
    if (button.title !== title) button.title = title;
  };
  // 值變了才更新畫面；彈窗開著就跟著重畫
  const refreshChromeStatus = async () => {
    if (!invoke) return;
    const next = await invoke('chrome_status').catch(() => null);
    if (!next || (next.state === chromeStatus.state && next.isInstalled === chromeStatus.isInstalled)) return;
    Object.assign(chromeStatus, next);
    applyChromeStatus();
    const popover = document.getElementById(CHROME_POPOVER_ID);
    if (popover) renderChromePopover(popover);
  };

  const closeChromePopover = () => {
    document.getElementById(CHROME_POPOVER_ID)?.remove();
    markCollapsed(CHROME_ID);
  };

  const chromeNote = (text) => Object.assign(document.createElement('div'), { className: 'pa-chrome-note', textContent: text });
  const chromeButton = ({ text, secondary = false, onClick }) => {
    const button = Object.assign(document.createElement('button'), { type: 'button', className: secondary ? 'pa-secondary' : '', textContent: text });
    button.addEventListener('click', onClick);
    return button;
  };

  const renderChromePopover = (popover) => {
    if (!chromeStatus.isInstalled) return popover.replaceChildren(chromeNote('找不到 Google Chrome，請先安裝（要 144 以上的版本）。'));
    if (chromeStatus.state === 'off') {
      return popover.replaceChildren(
        chromeNote('要先讓 Chrome 開放遠端除錯（Chrome 144 以上）：\n① 按下面的按鈕，會在你的 Chrome 開啟設定頁\n② 把「Allow remote debugging」打開\n③ 回來按「重新檢查」'),
        chromeButton({ text: '在 Chrome 開啟設定頁', onClick: () => invoke?.('chrome_open_setup').catch((error) => say({ text: String(error) })) }),
        chromeButton({ text: '重新檢查', secondary: true, onClick: refreshChromeStatus }),
      );
    }
    const input = Object.assign(document.createElement('textarea'), { rows: 3, spellcheck: false, placeholder: '要用你的 Chrome 查什麼、做什麼？（留白＝針對剛剛的內容）　Enter 送出、Esc 取消' });
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape') {
        closeChromePopover();
        visibleXterm() && app().terminalOf(visibleXterm())?.focus();
      } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        askForChrome(input.value);
      }
    });
    const note = chromeStatus.state === 'ready' ? '第一次使用時，Chrome 會跳出「允許遠端除錯連線」的提示，請按「允許」。' : '已連上你的 Chrome。Claude 只會操作它自己開的分頁，不會碰你開著的分頁。';
    popover.replaceChildren(window.__paVoiceField?.withMic(input) ?? input, chromeButton({ text: '交給我的 Chrome', onClick: () => askForChrome(input.value) }), chromeNote(note));
    input.focus();
  };

  const openChromePopover = (anchor) => {
    if (document.getElementById(CHROME_POPOVER_ID)) return closeChromePopover();
    const popover = Object.assign(document.createElement('div'), { id: CHROME_POPOVER_ID });
    document.body.append(popover);
    renderChromePopover(popover);
    const rect = anchor.getBoundingClientRect();
    // 從按鈕左緣往右展開；超出視窗右邊就往左收
    const left = Math.max(GAP_PX, Math.min(rect.left, window.innerWidth - popover.offsetWidth - GAP_PX));
    Object.assign(popover.style, { left: `${left}px`, bottom: `${window.innerHeight - rect.top + GAP_PX}px` });
    anchor.setAttribute('aria-expanded', 'true');
    // 打開時馬上重新檢查：使用者可能剛在 Chrome 開好
    refreshChromeStatus();
  };

  const openBrowserPopover = (anchor) => {
    if (document.getElementById(BROWSER_POPOVER_ID)) return closeBrowserPopover();
    const popover = Object.assign(document.createElement('div'), { id: BROWSER_POPOVER_ID });
    const input = Object.assign(document.createElement('textarea'), { rows: 3, spellcheck: false, placeholder: '要用內建瀏覽器查什麼、做什麼？（留白＝針對剛剛的內容查）　Enter 送出、Esc 取消' });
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
    const go = Object.assign(document.createElement('button'), { type: 'button', textContent: '用內建瀏覽器' });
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
    markCollapsed(ASK_ID);
  };

  // 叫 Claude 用 ask-me 問你：斜線指令一定載入這個 skill，後面接要討論什麼（沒寫就是剛剛的內容）
  const askForQuestions = (request) => {
    submitToShownClaude(`${ASK_SKILL_COMMAND} ${request.trim() || DEFAULT_ASK_REQUEST}`);
    closeAskPopover();
  };

  // ---- 🎭 叫 BMAD 角色出來討論 ----

  // 角色在清單上顯示的名字。專案自己裝的 BMAD 說明可能是英文（專案的優先於個人的），所以認得的角色用固定的中文；
  // 不認得的（之後新增的角色）才取說明的開頭到第一個句號或冒號
  const ROLE_LABELS = {
    'bmad-agent-analyst': 'Mary，商業分析師',
    'bmad-agent-architect': 'Winston，系統架構師',
    'bmad-agent-dev': 'Amelia，開發者',
    'bmad-agent-pm': 'John，產品經理',
    'bmad-agent-po': 'Sofia，產品負責人（PO）',
    'bmad-agent-ux-designer': 'Sally，UX 設計師',
  };
  const roleLabelOf = (skill) => ROLE_LABELS[skill.name] ?? ((skill.description ?? '').split(/[。：:.]/)[0].trim() || skill.name);
  // 送給 Claude 的那句話（純計算）：斜線指令一定載入圓桌討論的 skill，後面說要找誰
  const summonRequest = ({ command, labels }) => `${command} 找 ${labels.join('、')} 一起討論剛剛的內容`;
  const readLastRoles = () => {
    try {
      return JSON.parse(localStorage.getItem(LAST_ROLES_KEY) ?? '[]');
    } catch {
      return [];
    }
  };
  const summonRoles = async () => {
    const agentId = shownAgentId();
    const dir = app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId);
    const skills = await invoke('skills_list', { dir }).catch(() => []);
    const party = skills.find((skill) => skill.name === PARTY_SKILL);
    const roles = skills.filter((skill) => skill.name?.startsWith(ROLE_SKILL_PREFIX));
    if (!party || roles.length === 0) return say({ text: '這個資料夾找不到 BMAD 的角色（工坊啟動時會自動安裝，重開一次試試）' });
    const last = readLastRoles();
    const picked = await window.__paUi.chooseMany({
      title: '🎭 找誰一起討論？',
      lines: ['勾起來的角色會用圓桌討論（party mode）加入，接著你們剛剛的內容討論。'],
      options: roles.map((skill) => ({ text: roleLabelOf(skill), isChecked: last.includes(skill.name) })),
      okText: '開始討論',
    });
    if (!picked || picked.length === 0) return;
    const chosen = picked.map((index) => roles[index]);
    try {
      localStorage.setItem(LAST_ROLES_KEY, JSON.stringify(chosen.map((skill) => skill.name)));
    } catch {
      // 存不進去就只是下次不會先勾好
    }
    submitToShownClaude(summonRequest({ command: party.command, labels: chosen.map(roleLabelOf) }));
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

  // 按住按鈕拖可以直接換順序（drag-lift.js）；每顆只掛一次
  const draggableButtons = new WeakSet();
  const makeButtonDraggable = ({ name, node, buttonOf }) => {
    if (draggableButtons.has(node) || !window.__paLiftDrag) return;
    draggableButtons.add(node);
    window.__paLiftDrag.attach({
      element: node,
      items: () => Object.values(buttonOf).filter((other) => other.style.display !== 'none'),
      move: (target) => {
        const [targetName] = Object.entries(buttonOf).find(([, other]) => other === target);
        window.__paToolbar.moveTo({ name, target: targetName });
        placeToggle();
      },
    });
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
    let askButton = document.getElementById(ASK_ID);
    if (!askButton) {
      askButton = Object.assign(document.createElement('button'), { id: ASK_ID, type: 'button', textContent: '❓', title: '請 Claude 用內建的 ask-me skill 把不確定的地方拿出來問你（可以先寫要討論什麼）' });
      askButton.addEventListener('mousedown', (event) => event.preventDefault());
      askButton.addEventListener('click', () => openAskPopover(askButton));
      document.body.append(askButton);
    }
    let bmadButton = document.getElementById(BMAD_ID);
    if (!bmadButton) {
      bmadButton = Object.assign(document.createElement('button'), { id: BMAD_ID, type: 'button', textContent: '🎭', title: '找 BMAD 角色一起討論（可以勾好幾個：產品、UX、架構師…）' });
      bmadButton.addEventListener('mousedown', (event) => event.preventDefault());
      bmadButton.addEventListener('click', summonRoles);
      document.body.append(bmadButton);
    }
    let browserButton = document.getElementById(BROWSER_ID);
    if (!browserButton) {
      browserButton = Object.assign(document.createElement('button'), { id: BROWSER_ID, type: 'button', textContent: '🔍', title: '請 Claude 用工坊的內建瀏覽器查（可以先寫要查什麼）。要用你自己登入的 Chrome 請按旁邊的 Chrome 按鈕' });
      browserButton.addEventListener('mousedown', (event) => event.preventDefault());
      browserButton.addEventListener('click', () => openBrowserPopover(browserButton));
      document.body.append(browserButton);
    }
    let chromeAskButton = document.getElementById(CHROME_ID);
    if (!chromeAskButton) {
      chromeAskButton = Object.assign(document.createElement('button'), { id: CHROME_ID, type: 'button' });
      chromeAskButton.addEventListener('mousedown', (event) => event.preventDefault());
      chromeAskButton.addEventListener('click', () => openChromePopover(chromeAskButton));
      document.body.append(chromeAskButton);
      applyChromeStatus();
    }
    const buttonOf = { voice: button, send: sendButton, html: htmlButton, ask: askButton, bmad: bmadButton, browser: browserButton, chrome: chromeAskButton };
    Object.entries(buttonOf).forEach(([name, node]) => makeButtonDraggable({ name, node, buttonOf }));
    // 瀏覽器角色的畫面有自己的對話列（browser-select.js），這幾顆按鈕會蓋住它，所以藏起來
    const isBrowserAgent = /^瀏覽器( \d+)?$/.test(app().agentNameOf?.(shownAgentId()) ?? '');
    // 檔案／Git 模式把終端機藏起來時（git-dock.js 設 visibility），檢視會拉到最底，按鈕會蓋住頁面對話列的「送出」
    const isTerminalHidden = xterm != null && getComputedStyle(xterm).visibility === 'hidden';
    if (!xterm || isBrowserAgent || isTerminalHidden) {
      Object.values(buttonOf).forEach((node) => (node.style.display = 'none'));
      closeHtmlPopover();
      closeAskPopover();
      closeBrowserPopover();
      closeChromePopover();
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
    if (!shownNames.includes('chrome')) closeChromePopover();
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
    #${ASK_ID}, #${BMAD_ID}, #${BROWSER_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; font-size: 18px; border-radius: 50%; opacity: .8; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 0 2px 8px #0008;
    }
    #${ASK_ID}:hover, #${ASK_ID}[aria-expanded="true"], #${BMAD_ID}:hover, #${BROWSER_ID}:hover, #${BROWSER_ID}[aria-expanded="true"] { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${HTML_ID}:hover, #${HTML_ID}[aria-expanded="true"] { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #${HTML_POPOVER_ID}, #${ASK_POPOVER_ID}, #${BROWSER_POPOVER_ID}, #${CHROME_POPOVER_ID} {
      position: fixed; z-index: 1000; width: 340px; display: flex; flex-direction: column; gap: 6px; padding: 8px; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; color: var(--color-text, #ffffffe6);
    }
    #${HTML_POPOVER_ID} textarea, #${ASK_POPOVER_ID} textarea, #${BROWSER_POPOVER_ID} textarea, #${CHROME_POPOVER_ID} textarea {
      resize: none; padding: 6px 8px; font: inherit; box-sizing: border-box; outline: none;
      background: var(--color-bg-dark, #181828); color: inherit; border: 1px solid var(--color-border, #4a4a6a);
    }
    #${HTML_POPOVER_ID} textarea:focus, #${ASK_POPOVER_ID} textarea:focus, #${BROWSER_POPOVER_ID} textarea:focus, #${CHROME_POPOVER_ID} textarea:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${CHROME_ID} {
      position: fixed; z-index: 60; display: none; align-items: center; justify-content: center; width: ${SIZE_PX}px; height: ${SIZE_PX}px; padding: 0;
      cursor: pointer; border-radius: 50%; opacity: .85; background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 2px 2px 8px #0008;
    }
    #${CHROME_ID}::before {
      content: ''; width: 22px; height: 22px; border-radius: 50%;
      background: radial-gradient(circle, #4285f4 0 27%, #fff 28% 38%, transparent 39%), conic-gradient(from -60deg, #ea4335 0 33.3%, #fbbc05 0 66.6%, #34a853 0);
    }
    #${CHROME_ID}::after {
      content: ''; position: absolute; right: -3px; top: -3px; width: 12px; height: 12px; border-radius: 50%;
      background: #7a7a8c; border: 2px solid var(--color-bg, #1e1e2e);
    }
    #${CHROME_ID}[data-state="ready"]::after { background: #ffb020; }
    #${CHROME_ID}[data-state="connected"]::after { background: #34c759; }
    #${CHROME_ID}:hover, #${CHROME_ID}[aria-expanded="true"] { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    .pa-chrome-note { font-size: 12px; line-height: 1.6; white-space: pre-line; opacity: .85; }
    #${BROWSER_POPOVER_ID} button.pa-secondary, #${CHROME_POPOVER_ID} button.pa-secondary { background: transparent; box-shadow: inset 0 0 0 2px var(--color-accent, #5b4bd5); }
    #${HTML_POPOVER_ID} button, #${ASK_POPOVER_ID} button, #${BROWSER_POPOVER_ID} button, #${CHROME_POPOVER_ID} button { cursor: pointer; padding: 6px 0; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-accent, #5b4bd5); }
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

  // 按住說話：在最前面（capture）攔，終端機有游標時也收得到（正在錄新的按鍵時不觸發）。
  // Ctrl／Shift／Win 不擋預設行為；Alt 與 F 鍵要擋，免得喚起視窗選單或同時觸發別的功能
  // field：按下去那一刻游標所在的語音輸入框（voice-field.js 登記的）；有就對它說話，沒有才貼進終端機
  const hold = { isDown: false, field: null };
  const swallowUnlessPassThrough = (event) => {
    if (PASS_THROUGH_CODES.test(event.code)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  // isCancel：按住中又按了別的鍵，丟掉這次；否則是正常放開，說的話留下來
  const endHold = ({ isCancel }) => {
    const { field } = hold;
    Object.assign(hold, { isDown: false, field: null });
    if (field) return isCancel ? window.__paVoiceField.cancel() : window.__paVoiceField.stop();
    // 啟動失敗時（例如沒有終端機）沒有辨識在跑，不要呼叫 stop，免得把剛顯示的錯誤提示清掉
    if (!state.recognition) return;
    return isCancel ? cancel() : stop();
  };
  window.addEventListener(
    'keydown',
    (event) => {
      if (isRecording) return;
      if (!isHoldKey(event)) {
        if (hold.isDown) endHold({ isCancel: true });
        return;
      }
      swallowUnlessPassThrough(event);
      // 長按時作業系統會一直重複送 keydown，只有第一次算
      if (event.repeat || hold.isDown) return;
      hold.isDown = true;
      hold.field = window.__paVoiceField?.fieldOf(document.activeElement) ?? null;
      if (hold.field) return window.__paVoiceField.start({ ...hold.field, isHold: true });
      if (!state.recognition) start({ stopHint: '放開結束' });
      focusTerminal();
    },
    true,
  );
  window.addEventListener(
    'keyup',
    (event) => {
      if (!isHoldKey(event) || !hold.isDown) return;
      swallowUnlessPassThrough(event);
      const wasField = hold.field !== null;
      endHold({ isCancel: false });
      if (!wasField) focusTerminal();
    },
    true,
  );
  // 視窗失焦（切去別的 webview、被系統搶走焦點）時收不到放開事件，不處理麥克風會一直開著
  window.addEventListener('blur', () => {
    if (hold.isDown) endHold({ isCancel: false });
  });

  const init = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    window.__paEvery(refreshChromeStatus, CHROME_STATUS_MS);
    window.__paEvery(() => {
      placeToggle();
      // 換到別的 agent、或沒有終端機顯示了：停止，免得把話貼進別人的輸入框
      if (state.recognition && (shownAgentId() !== state.agentId || !visibleXterm())) stop();
    }, WATCH_MS);
  };

  if (document.body) init();
  else document.addEventListener('DOMContentLoaded', init, { once: true });
})();
