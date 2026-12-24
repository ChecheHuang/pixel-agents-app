// 共用的介面元件：彈窗（取代瀏覽器的 alert／confirm／prompt）、按鈕、勾選列、字型與字級。
// 49 支注入腳本以前各自長出自己的彈窗與按鈕，外觀不一致；新功能一律用這裡的，才不會再多一種樣式。
// 用法：window.__paUi.notice / confirm / ask / askFields / button / checkRow（都是具名參數）。
// 要在 theme.js 之後、其他功能腳本之前注入（main.rs），其他腳本執行時 __paUi 就已經在了。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const STYLE_ID = 'pa-ui-style';
  const DIALOG_ID = 'pa-ui-dialog';
  // 點擊區至少這麼大：之前收合按鈕太小、不好按
  const MIN_HIT_PX = 28;

  const css = `
    :root {
      --pa-font: "Segoe UI Variable Text", "Segoe UI", "SF Pro Text", -apple-system, "PingFang TC", "Microsoft JhengHei UI", "Noto Sans TC", system-ui, sans-serif;
      --pa-font-size: 14px;
      --pa-font-size-small: 13px;
      --pa-font-size-title: 16px;
    }
    /* 前端的樣式把像素字型直接套在「每一個」元素上（index.css 的 * 規則）：外框設了字型，裡面的字也繼承不到；像素字型又沒有中文，
       同一行就變成中文正常、英數字很小。#root 以外都是注入腳本自己的彈窗與提示：外框預設用好讀的字型，裡面的跟著外框。
       :where 讓這兩條的優先順序最低，各腳本自己設的字型（例如等寬字）照舊 */
    :where(body > :not(#root)) { font-family: var(--pa-font); }
    :where(body > :not(#root) *) { font-family: inherit; }
    .pa-ui-button {
      min-height: ${MIN_HIT_PX}px; min-width: ${MIN_HIT_PX}px; padding: 4px 14px; box-sizing: border-box; cursor: pointer;
      font-family: var(--pa-font) !important; font-size: var(--pa-font-size) !important; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    .pa-ui-button:hover { background: var(--color-panel-hover, #3a3a52); }
    .pa-ui-button:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    .pa-ui-button.pa-ui-primary { color: #fff; background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); }
    .pa-ui-button:disabled { opacity: .5; cursor: default; }
    #${DIALOG_ID} { position: fixed; inset: 0; z-index: 2000; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${DIALOG_ID} .pa-ui-box {
      width: min(480px, calc(100vw - 32px)); display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; box-sizing: border-box;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #${DIALOG_ID}, #${DIALOG_ID} * { font-family: var(--pa-font) !important; font-size: var(--pa-font-size); }
    #${DIALOG_ID} h3 { margin: 0; font-size: var(--pa-font-size-title) !important; }
    #${DIALOG_ID} .pa-ui-text { line-height: 1.6; white-space: pre-wrap; overflow-wrap: anywhere; max-height: 50vh; overflow: auto; }
    #${DIALOG_ID} .pa-ui-warning { padding: 8px 10px; line-height: 1.6; font-size: var(--pa-font-size-small) !important; color: #ffd27a; background: color-mix(in srgb, #ffb020 14%, transparent); border-left: 3px solid #ffb020; }
    #${DIALOG_ID} .pa-ui-input {
      min-height: ${MIN_HIT_PX}px; padding: 4px 8px; box-sizing: border-box; color: inherit;
      background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${DIALOG_ID} .pa-ui-input:focus { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: -1px; }
    #${DIALOG_ID} .pa-ui-buttons { display: flex; gap: 8px; justify-content: flex-end; margin-top: 4px; }
    /* chooseMany：勾選清單，太長就在清單裡捲動 */
    #${DIALOG_ID} .pa-ui-checks { display: flex; flex-direction: column; max-height: 50vh; overflow: auto; }
    #${DIALOG_ID} .pa-ui-checks label { display: flex; align-items: center; gap: 8px; min-height: ${MIN_HIT_PX}px; cursor: pointer; line-height: 1.4; }
    #${DIALOG_ID} .pa-ui-checks input { width: 16px; height: 16px; flex: none; margin: 0; accent-color: var(--color-accent, #5b4bd5); }
    /* choose：一個選項一行，取消放最下面 */
    #${DIALOG_ID} .pa-ui-buttons[data-choices] { flex-direction: column-reverse; align-items: stretch; }
    .pa-ui-check { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: ${MIN_HIT_PX}px; cursor: pointer; user-select: none; font-family: var(--pa-font) !important; font-size: var(--pa-font-size); }
    .pa-ui-check-box {
      width: 14px; height: 14px; flex: none; display: flex; align-items: center; justify-content: center; line-height: 1;
      font-size: 11px; color: #fff; border: 2px solid #ffffff80;
    }
    .pa-ui-check[aria-checked="true"] .pa-ui-check-box { background: var(--color-accent, #5b4bd5); }
    .pa-ui-field { display: flex; flex-direction: column; gap: 4px; }
    .pa-ui-row-tail { margin-left: auto; padding-left: 12px; white-space: nowrap; opacity: .6; font-size: var(--pa-font-size-small); }
    .pa-ui-check:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
  `;

  const installStyle = () => {
    if (document.getElementById(STYLE_ID)) return;
    const style = Object.assign(document.createElement('style'), { id: STYLE_ID, textContent: css });
    (document.head ?? document.documentElement).append(style);
  };

  const make = ({ tag = 'div', className = '', text = '' }) => Object.assign(document.createElement(tag), { className, textContent: text });

  const button = ({ text, title = '', isPrimary = false, onClick }) => {
    installStyle();
    const node = make({ tag: 'button', className: isPrimary ? 'pa-ui-button pa-ui-primary' : 'pa-ui-button', text });
    node.type = 'button';
    node.title = title;
    node.addEventListener('click', onClick);
    return node;
  };

  // 回傳按下的按鈕的 value；按 Esc 或點外面＝null。input 給了就多一個輸入框，Enter＝按主要按鈕，
  // 這時回傳 { value, text }（彈窗關掉後輸入框就不在了，要在關之前把文字帶出來）。
  // fields 給了就多好幾個輸入框（[{ label, value, placeholder }]），回傳 { value, texts }（順序一樣）
  // checks 給了就多一串勾選框（[{ text, isChecked }]），回傳 { value, checked: 勾著的索引 }
  // 同時只有一個彈窗：新的取代舊的時，舊的要當成取消（Promise 結束、鍵盤監聽解除），不能讓等它的呼叫端永遠卡著
  const openDialog = { finish: null };
  const showDialog = ({ title, lines = [], warning = '', input = null, fields = null, checks = null, buttons, isList = false }) =>
    new Promise((resolve) => {
      installStyle();
      openDialog.finish?.(null);
      document.getElementById(DIALOG_ID)?.remove();
      const backdrop = make({});
      backdrop.id = DIALOG_ID;
      const box = make({ className: 'pa-ui-box' });
      box.setAttribute('role', 'dialog');
      box.setAttribute('aria-modal', 'true');
      box.setAttribute('aria-label', title);
      const textBoxes = (input ? [input] : (fields ?? [])).map(({ value = '', placeholder = '' }) => Object.assign(make({ tag: 'input', className: 'pa-ui-input' }), { type: 'text', value, placeholder }));
      const textNodes = fields
        ? textBoxes.map((textBox, index) => {
            const label = make({ tag: 'label', className: 'pa-ui-field' });
            label.append(make({ tag: 'span', text: fields[index].label }), textBox);
            return label;
          })
        : textBoxes;
      const checkInputs = (checks ?? []).map(({ isChecked = false }) => Object.assign(document.createElement('input'), { type: 'checkbox', checked: isChecked }));
      const checkList = checks
        ? (() => {
            const list = make({ className: 'pa-ui-checks' });
            list.append(
              ...checks.map(({ text }, index) => {
                const label = make({ tag: 'label' });
                label.append(checkInputs[index], make({ tag: 'span', text }));
                return label;
              }),
            );
            return list;
          })()
        : null;
      const primary = buttons.find((choice) => choice.isPrimary);
      const finish = (value) => {
        if (openDialog.finish === finish) openDialog.finish = null;
        document.removeEventListener('keydown', onKey, true);
        backdrop.remove();
        if (input) return resolve({ value, text: textBoxes[0].value });
        if (fields) return resolve({ value, texts: textBoxes.map((textBox) => textBox.value) });
        if (checks) return resolve({ value, checked: checkInputs.flatMap((box, index) => (box.checked ? [index] : [])) });
        resolve(value);
      };
      // 捕獲階段處理，避免 Esc／Enter 漏到底下的終端機或 pixel-agents 的快捷鍵
      const onKey = (event) => {
        if (event.key === 'Escape') {
          event.stopPropagation();
          return finish(null);
        }
        if (event.key === 'Enter' && textBoxes.includes(event.target) && primary && !event.isComposing) {
          event.preventDefault();
          event.stopPropagation();
          finish(primary.value);
        }
      };
      const buttonRow = make({ className: 'pa-ui-buttons' });
      if (isList) buttonRow.dataset.choices = 'true';
      buttonRow.append(...buttons.map(({ text, value, isPrimary = false }) => button({ text, isPrimary, onClick: () => finish(value) })));
      box.append(
        make({ tag: 'h3', text: title }),
        ...lines.map((line) => make({ className: 'pa-ui-text', text: line })),
        ...textNodes,
        ...(checkList ? [checkList] : []),
        ...(warning ? [make({ className: 'pa-ui-warning', text: warning })] : []),
        buttonRow,
      );
      backdrop.append(box);
      backdrop.addEventListener('pointerdown', (event) => event.target === backdrop && finish(null));
      document.addEventListener('keydown', onKey, true);
      openDialog.finish = finish;
      document.body.append(backdrop);
      (textBoxes[0] ?? buttonRow.querySelector('.pa-ui-primary'))?.focus();
      textBoxes[0]?.select();
    });

  const OK = '知道了';
  const notice = ({ title, lines = [] }) => showDialog({ title, lines, buttons: [{ text: OK, value: true, isPrimary: true }] }).then(() => undefined);
  // 按確定＝true；取消、Esc、點外面＝false
  const confirm = ({ title, lines = [], warning = '', okText = '確定', cancelText = '取消' }) =>
    showDialog({ title, lines, warning, buttons: [{ text: cancelText, value: false }, { text: okText, value: true, isPrimary: true }] }).then((value) => value === true);
  // 從幾個選項挑一個（一個選項一行）：回傳選到的 value；取消、Esc、點外面＝null
  const choose = ({ title, lines = [], options }) =>
    showDialog({ title, lines, isList: true, buttons: [{ text: '取消', value: null }, ...options.map(({ text, value }) => ({ text, value }))] });
  // 回傳輸入的文字（前後空白去掉）；取消＝null，空白＝null（isEmptyAllowed 時空白回 ''，用在「可不填」的欄位）
  const ask = ({ title, lines = [], value = '', placeholder = '', okText = '確定', isEmptyAllowed = false }) =>
    showDialog({ title, lines, input: { value, placeholder }, buttons: [{ text: '取消', value: null }, { text: okText, value: 'ok', isPrimary: true }] }).then((result) =>
      result.value === 'ok' ? result.text.trim() || (isEmptyAllowed ? '' : null) : null,
    );

  // 一次問好幾格（fields：[{ label, value, placeholder }]）：回傳每格的文字（前後空白去掉）；取消、Esc、點外面＝null
  const askFields = ({ title, lines = [], fields, okText = '確定' }) =>
    showDialog({ title, lines, fields, buttons: [{ text: '取消', value: null }, { text: okText, value: 'ok', isPrimary: true }] }).then((result) =>
      result.value === 'ok' ? result.texts.map((text) => text.trim()) : null,
    );

  // 勾選列：文字＋右邊方塊，勾起來是 accent 底加勾勾（跟設定面板原生的勾選列同一個樣子；設定面板裡請沿用 settings-integration.js 複製原生列的做法）。
  // read：讀目前狀態（可以是 Promise）；write：存新狀態，失敗就 throw，畫面維持原狀
  const checkRow = ({ label, title = '', read, write }) => {
    installStyle();
    const row = make({ className: 'pa-ui-check' });
    row.setAttribute('role', 'checkbox');
    row.tabIndex = 0;
    row.title = title;
    const box = make({ className: 'pa-ui-check-box' });
    const show = (isOn) => {
      row.setAttribute('aria-checked', String(isOn));
      box.textContent = isOn ? '✓' : '';
    };
    const isOn = () => row.getAttribute('aria-checked') === 'true';
    row.append(make({ tag: 'span', text: label }), box);
    show(false);
    Promise.resolve(read()).then((saved) => show(Boolean(saved)));
    const toggle = async () => {
      const next = !isOn();
      try {
        await write(next);
        show(next);
      } catch (error) {
        notice({ title: '設定沒有存起來', lines: [String(error?.message ?? error)] });
      }
    };
    row.addEventListener('click', toggle);
    row.addEventListener('keydown', (event) => {
      if (event.key !== ' ' && event.key !== 'Enter') return;
      event.preventDefault();
      toggle();
    });
    return row;
  };

  // 設定面板列尾的小字：狀態文字加「›」（點了會開視窗的列用，讓人分得出跟勾選列、直接動作列的差別）。沒變就不寫
  const setRowTail = ({ row, status = '' }) => {
    installStyle();
    const tail = row.querySelector('.pa-ui-row-tail') ?? row.appendChild(make({ tag: 'span', className: 'pa-ui-row-tail' }));
    const text = status ? `${status}　›` : '›';
    if (tail.textContent !== text) tail.textContent = text;
  };

  // 錯誤訊息給人看：Rust 那邊多半已經是中文，但有些是系統原文（「(os error 32)」、回收筒的英文說明）。
  // 常見的幾種換成「發生什麼事＋可以怎麼做」，其他的拿掉錯誤碼尾巴照原文顯示
  const ERROR_HINTS = [
    { pattern: /0x80270027|os error 32|being used by another process|in use by another process|另一個程序正在使用/i, text: '檔案或資料夾正被別的程式使用（例如開著的 agent、終端機或編輯器），關掉之後再試一次' },
    { pattern: /os error 5\b|access is denied|存取被拒/i, text: '沒有權限動這個檔案或資料夾（可能是唯讀，或被別的程式鎖住）' },
    { pattern: /os error [23]\b|cannot find the (file|path)|系統找不到指定的/i, text: '找不到這個檔案或資料夾，可能已經被移走或刪掉了' },
    { pattern: /os error 112\b|not enough space|磁碟空間不足/i, text: '磁碟空間不夠了' },
  ];
  const friendlyError = (error) => {
    const raw = String(error?.message ?? error ?? '');
    const hint = ERROR_HINTS.find(({ pattern }) => pattern.test(raw));
    if (hint) return hint.text;
    return raw.replace(/\s*\(os error \d+\)/g, '').trim() || '發生未知的錯誤';
  };

  // 勾選幾項（options：[{ text, isChecked }]）：按確定回傳勾著的索引陣列；取消、Esc、點外面＝null
  const chooseMany = ({ title, lines = [], options, okText = '確定', cancelText = '取消' }) =>
    showDialog({ title, lines, checks: options, buttons: [{ text: cancelText, value: false }, { text: okText, value: true, isPrimary: true }] }).then((result) =>
      result?.value === true ? result.checked : null,
    );

  window.__paUi = Object.freeze({ notice, confirm, ask, askFields, choose, chooseMany, button, checkRow, setRowTail, friendlyError });

  // ---- 右上角那排按鈕（電腦操作 desktop-panel.js、🌐 browser.js、📱 lan.js、☰ inbox.js、🎨 外觀 terminal-bg.js）----
  // 放在同一個容器裡，彼此的間距由 CSS 排；整排固定在畫面右上角，辦公室與終端機畫面都在同一個位置。
  // 右邊有瀏覽器右欄時（browser.js 把 #root 縮窄）以 #root 的右緣為準，不然會被右欄的網頁蓋住
  const TOPBAR_ID = 'pa-topbar';
  const TOPBAR_GAP_PX = 8;
  const TOPBAR_EDGE_PX = 12;
  const topbarElement = () =>
    document.getElementById(TOPBAR_ID) ??
    (() => {
      const bar = Object.assign(document.createElement('div'), { id: TOPBAR_ID });
      Object.assign(bar.style, { position: 'fixed', zIndex: '49', display: 'flex', alignItems: 'center', gap: `${TOPBAR_GAP_PX}px` });
      document.body.append(bar);
      return bar;
    })();
  // 位置沒變就不寫樣式
  const placeTopbar = () => {
    const bar = document.getElementById(TOPBAR_ID);
    if (!bar) return;
    const rootRight = document.getElementById('root')?.getBoundingClientRect().right || window.innerWidth;
    const wanted = { top: `${TOPBAR_EDGE_PX}px`, right: `${TOPBAR_EDGE_PX + Math.max(0, window.innerWidth - rootRight)}px` };
    Object.entries(wanted).filter(([key, value]) => bar.style[key] !== value).forEach(([key, value]) => (bar.style[key] = value));
  };
  const topbarTimer = { isStarted: false };
  // 標籤字用 ::after 加在按鈕內容後面：各按鈕自己會改 textContent（例如收件匣的數字），不會蓋掉它
  const TOPBAR_LABEL_ATTRIBUTE = 'data-pa-topbar-label';
  const ensureTopbarLabelStyle = () => {
    if (document.getElementById('pa-topbar-label-style')) return;
    const style = Object.assign(document.createElement('style'), {
      id: 'pa-topbar-label-style',
      textContent: `
        #${TOPBAR_ID} > [${TOPBAR_LABEL_ATTRIBUTE}] { width: auto !important; padding: 0 8px !important; gap: 4px; }
        #${TOPBAR_ID} > [${TOPBAR_LABEL_ATTRIBUTE}]::after {
          content: attr(${TOPBAR_LABEL_ATTRIBUTE}); font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small, 13px); font-weight: 400; white-space: nowrap;
        }
      `,
    });
    document.head.append(style);
  };
  window.__paTopbar = Object.freeze({
    // order：由左到右的順序（數字小的在左）；label：圖示後面的短字（只有圖示時看不出是什麼，收件匣就因此一直沒被發現）
    add: ({ button, order, label }) => {
      button.style.order = String(order);
      if (label) button.setAttribute(TOPBAR_LABEL_ATTRIBUTE, label);
      ensureTopbarLabelStyle();
      topbarElement().append(button);
      placeTopbar();
      if (topbarTimer.isStarted) return;
      topbarTimer.isStarted = true;
      // #root 的寬度變了（視窗大小、瀏覽器右欄開關與拖寬）才重對，不輪詢
      const root = document.getElementById('root');
      const replace = () => requestAnimationFrame(placeTopbar);
      window.addEventListener('resize', replace);
      if (root) new ResizeObserver(replace).observe(root);
    },
    place: placeTopbar,
  });

  // 擋掉瀏覽器內建的右鍵選單（上一頁、重新整理、列印、檢查）：按到「重新整理」整個介面會重載，開著的畫面狀態全沒了。
  // 掛在 window 的冒泡階段，各功能自己的右鍵選單（document 上、已經 preventDefault）先跑完才輪到這裡。
  // 留給內建選單的：輸入框（貼上）、有選取文字（複製）
  const keepsNativeMenu = (target) =>
    target instanceof Element && Boolean(target.closest('input, textarea, [contenteditable=""], [contenteditable="true"]'));
  window.addEventListener('contextmenu', (event) => {
    if (event.defaultPrevented || keepsNativeMenu(event.target)) return;
    if (String(window.getSelection?.() ?? '').trim()) return;
    event.preventDefault();
  });
  // 字型變數（--pa-font）其他腳本的樣式一開始就在用，不能等到第一次開彈窗才裝
  if (document.head) installStyle();
  else document.addEventListener('DOMContentLoaded', installStyle, { once: true });
})();
