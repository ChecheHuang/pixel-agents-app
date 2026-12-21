// 手機通知（Rust 在 src/phone_push.rs）：agent 做完一輪、或停下來等你回答／核准時，推到手機（LINE、ntfy）。
// - 做完一輪：agentStatus 從 active 變 waiting（跟 agent-link.js 同一個判斷）；在等你：notify.js 偵測到新的等待時呼叫 waiting()
// - 短時間內的幾則合併成一則再送（FLUSH_MS），免得連續做完洗版；要不要推（開關、人在不在電腦前）由 Rust 決定
// - 沒開任何管道時不排隊、不送；沒有計時器，只有事件
// - 設定面板一列「手機通知…」（settings-integration.js 呼叫 __paPhonePush.settingsRow）
// - 開了 ntfy 時，設定視窗有三步驟教學：裝 App、掃 QR Code 訂閱主題、傳測試通知，每一步旁邊一張示意圖（SVG 畫的，不是真的截圖）
// - 手機連線的網頁也能打開 ntfy（lan.rs 的 /api/notify/enable），之後呼叫 __paPhonePush.reload() 重讀設定
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const FLUSH_MS = 8000;
  const DIALOG_ID = 'pa-phonepush-dialog';
  const STYLE_ID = 'pa-phonepush-style';

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);
  const nameOf = (agentId) => app()?.agentNameOf?.(agentId) || app()?.titleOf?.(agentId) || `Agent ${agentId}`;

  // 啟動時讀一次設定，之後只有設定視窗存檔時才更新；判斷「要不要排隊」不用再問 Rust
  const state = { isAnyChannelOn: false, channels: [], queue: [], timer: null, running: new Set() };
  // 設定面板那一列的尾巴：哪些管道開著（設定面板開著時存檔，也要跟著更新）
  const refreshRows = () =>
    document.querySelectorAll('[data-pa-phone-push]').forEach((row) => ui()?.setRowTail({ row, status: state.channels.length ? `已開 ${state.channels.join('、')}` : '未開' }));
  const applyConfig = (config) => {
    state.channels = [config.isLineOn && 'LINE', config.isNtfyOn && 'ntfy'].filter(Boolean);
    state.isAnyChannelOn = state.channels.length > 0;
    refreshRows();
  };
  invoke('phone_push_config')
    .then(({ config }) => applyConfig(config))
    .catch((error) => console.warn('讀不到手機通知設定：', error));

  const flush = async () => {
    const items = state.queue;
    state.queue = [];
    state.timer = null;
    if (!items.length) return;
    try {
      const detailed = await Promise.all(items.map(async ({ agentId, name, kind }) => ({ name, kind, detail: await fetchDetail({ agentId, kind }) })));
      const failures = await invoke('phone_push_send', { items: detailed });
      if (failures.length) console.warn('手機通知沒送成功：', failures.join('；'));
    } catch (error) {
      console.warn('手機通知失敗：', error);
    }
  };

  // 具體內容（做完 → 回覆開頭；問問題、等核准 → 問題或要執行的工具）：跟卡片氣泡同一個來源（agent_detail）。
  // 剛發生時對話紀錄可能還沒寫進去，所以等一下再試一次；還是讀不到就只推「某某做完了」，不擋通知
  const DETAIL_RETRY_MS = 2000;
  const fetchDetail = async ({ agentId, kind }) => {
    const sessionId = app()?.sessionOf?.(agentId) ?? null;
    const folder = app()?.directoryNameOf?.(agentId) ?? null;
    if (!sessionId && !folder) return null;
    const read = () => invoke('agent_detail', { sessionId, folder, kind }).catch(() => null);
    return (await read()) ?? (await new Promise((resolve) => setTimeout(resolve, DETAIL_RETRY_MS)), await read());
  };

  const enqueue = ({ agentId, kind }) => {
    if (!state.isAnyChannelOn) return;
    state.queue = [...state.queue, { agentId, name: nameOf(agentId), kind }];
    if (!state.timer) state.timer = setTimeout(flush, FLUSH_MS);
  };

  // notify.js 偵測到新的等待（question／permission）
  const waiting = ({ agentId, kind }) => enqueue({ agentId, kind });

  const onAgentStatus = (message) => {
    if (message.type !== 'agentStatus') return;
    const agentId = Number(message.id);
    if (message.status === 'active') state.running.add(agentId);
    else if (message.status === 'waiting' && state.running.delete(agentId)) enqueue({ agentId, kind: 'done' });
  };

  const css = `
    #${DIALOG_ID} { position: fixed; inset: 0; z-index: 2000; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${DIALOG_ID}, #${DIALOG_ID} * { font-family: var(--pa-font) !important; box-sizing: border-box; }
    #${DIALOG_ID} .pa-pp-box {
      width: min(540px, calc(100vw - 32px)); max-height: calc(100vh - 32px); overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 14px 16px;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size);
    }
    #${DIALOG_ID} h3 { margin: 0; font-size: var(--pa-font-size-title); }
    #${DIALOG_ID} p { margin: 0; line-height: 1.6; }
    #${DIALOG_ID} .pa-pp-hint { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff99); overflow-wrap: anywhere; user-select: text; }
    #${DIALOG_ID} .pa-pp-input { width: 100%; padding: 6px 8px; color: inherit; background: #00000040; border: 1px solid var(--color-border, #4a4a6a); font: inherit; }
    #${DIALOG_ID} .pa-pp-error { padding: 8px 10px; line-height: 1.6; font-size: var(--pa-font-size-small); color: #ffd27a; background: color-mix(in srgb, #ffb020 14%, transparent); border-left: 3px solid #ffb020; }
    #${DIALOG_ID} .pa-pp-buttons { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
    #${DIALOG_ID} .pa-pp-guide-note { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff99); }
    #${DIALOG_ID} .pa-pp-step { display: grid; grid-template-columns: 1fr 120px; gap: 12px; align-items: start; padding: 10px; background: #00000026; border: 1px solid var(--color-border, #4a4a6a); }
    #${DIALOG_ID} .pa-pp-step-text { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
    #${DIALOG_ID} .pa-pp-step-title { font-weight: 700; }
    #${DIALOG_ID} .pa-pp-shot svg { display: block; width: 120px; height: 210px; }
    #${DIALOG_ID} .pa-pp-qr { align-self: flex-start; padding: 6px; background: #fff; line-height: 0; }
    #${DIALOG_ID} .pa-pp-qr svg { width: 140px; height: 140px; }
  `;

  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);
  const close = () => document.getElementById(DIALOG_ID)?.remove();

  // ---- ntfy 教學的示意圖（不是真的截圖：手機畫面簡化畫成 SVG）----
  const escapeXml = (text) => String(text).replace(/[&<>"']/g, (ch) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&apos;' })[ch]);
  const phoneSvg = (screen) =>
    `<svg viewBox="0 0 120 210" width="120" height="210" role="img" aria-hidden="true" xmlns="http://www.w3.org/2000/svg">` +
    `<rect x="2" y="2" width="116" height="206" rx="16" fill="#101018" stroke="#5a5a78" stroke-width="2"/>` +
    `<rect x="44" y="8" width="32" height="5" rx="2.5" fill="#33334a"/>` +
    `<rect x="9" y="18" width="102" height="182" rx="6" fill="#f4f5f8"/>${screen}</svg>`;
  const bell = (x, y, size) =>
    `<g transform="translate(${x} ${y}) scale(${size / 24})"><path d="M12 22a2.5 2.5 0 0 0 2.4-2h-4.8A2.5 2.5 0 0 0 12 22zm7-6v-5a7 7 0 0 0-5.5-6.8V3a1.5 1.5 0 0 0-3 0v1.2A7 7 0 0 0 5 11v5l-2 2v1h18v-1z" fill="#ffffff"/></g>`;
  const ILLUSTRATIONS = {
    // 1. 商店裡的 ntfy
    store: () =>
      phoneSvg(
        `<rect x="9" y="18" width="102" height="18" fill="#e3e6ee"/><text x="16" y="31" font-size="8" fill="#555">🔍 ntfy</text>` +
          `<rect x="18" y="48" width="30" height="30" rx="7" fill="#338574"/>${bell(23, 53, 20)}` +
          `<text x="54" y="60" font-size="10" font-weight="700" fill="#222">ntfy</text><text x="54" y="72" font-size="6.5" fill="#777">免費・推播通知</text>` +
          `<rect x="18" y="88" width="84" height="18" rx="9" fill="#338574"/><text x="60" y="100" font-size="8" fill="#fff" text-anchor="middle">安裝</text>` +
          `<rect x="18" y="116" width="84" height="6" rx="3" fill="#dde0e8"/><rect x="18" y="128" width="64" height="6" rx="3" fill="#dde0e8"/>`,
      ),
    // 2. App 裡按 ＋ 訂閱主題
    subscribe: (topic) =>
      phoneSvg(
        `<rect x="9" y="18" width="102" height="18" fill="#338574"/><text x="16" y="31" font-size="8" fill="#fff" font-weight="700">ntfy</text>` +
          `<rect x="16" y="50" width="88" height="96" rx="6" fill="#ffffff" stroke="#cfd3dd"/>` +
          `<text x="24" y="66" font-size="8" font-weight="700" fill="#222">訂閱主題</text>` +
          `<rect x="24" y="74" width="72" height="16" rx="3" fill="#f1f3f7" stroke="#338574"/>` +
          `<text x="28" y="85" font-size="6" fill="#222">${escapeXml(topic.length > 18 ? `${topic.slice(0, 17)}…` : topic)}</text>` +
          `<text x="24" y="104" font-size="6" fill="#888">伺服器：ntfy.sh</text>` +
          `<text x="96" y="134" font-size="8" fill="#338574" font-weight="700" text-anchor="end">訂閱</text>` +
          `<circle cx="96" cy="182" r="10" fill="#338574"/><text x="96" y="186" font-size="12" fill="#fff" text-anchor="middle">＋</text>`,
      ),
    // 3. 手機收到通知
    notified: () =>
      phoneSvg(
        `<rect x="9" y="18" width="102" height="182" rx="6" fill="#2b3550"/><text x="60" y="58" font-size="20" fill="#fff" text-anchor="middle" font-weight="300">10:24</text>` +
          `<rect x="15" y="80" width="90" height="38" rx="8" fill="#ffffffe8"/>` +
          `<rect x="20" y="86" width="12" height="12" rx="3" fill="#338574"/>${bell(21, 87, 10)}` +
          `<text x="36" y="94" font-size="7" font-weight="700" fill="#222">工坊</text>` +
          `<text x="20" y="110" font-size="6.5" fill="#333">• 前端：做完了</text>`,
      ),
  };
  const illustration = ({ screen, topic = '' }) => {
    const holder = make('div', { className: 'pa-pp-shot' });
    holder.innerHTML = ILLUSTRATIONS[screen](topic);
    return holder;
  };
  const step = ({ number, title, children, picture }) => {
    const row = make('div', { className: 'pa-pp-step' });
    const text = make('div', { className: 'pa-pp-step-text' });
    text.append(make('div', { className: 'pa-pp-step-title', textContent: `${number}. ${title}` }), ...children);
    row.append(text, picture);
    return row;
  };

  // 設定視窗：每個開關一按就存檔；view 是 phone_push_config 回傳的（設定、LINE 能不能用、ntfy 訂閱網址與 QR Code）
  const render = ({ box, view, message = '' }) => {
    const { config, isLineReady } = view;
    const rerender = (next) => render({ box, ...next });
    // 存檔後重讀：ntfy 主題可能是剛產生的，QR Code 要跟著換
    const save = async (change) => {
      const saved = await invoke('phone_push_save', { config: { ...config, ...change } });
      applyConfig(saved);
      rerender({ view: await invoke('phone_push_config') });
    };
    const toggle = ({ label, title, key, isAllowed = true, blockedText = '' }) =>
      ui().checkRow({
        label,
        title,
        read: () => config[key],
        write: async (isOn) => {
          if (isOn && !isAllowed) throw new Error(blockedText);
          await save({ [key]: isOn });
        },
      });
    const test = async () => {
      try {
        const failures = await invoke('phone_push_test');
        rerender({ view, message: failures.length ? failures.join('\n') : '已送出測試通知，看一下手機有沒有收到。' });
      } catch (error) {
        rerender({ view, message: errorText(error) });
      }
    };

    const topicInput = make('input', { className: 'pa-pp-input', type: 'text', value: config.ntfyTopic, spellcheck: false, 'aria-label': 'ntfy 主題名稱' });
    topicInput.addEventListener('change', () => save({ ntfyTopic: topicInput.value }).catch((error) => rerender({ view, message: errorText(error) })));
    const copyTopic = ui().button({
      text: '複製主題名稱',
      onClick: async () => {
        await navigator.clipboard.writeText(config.ntfyTopic).catch(() => {});
        rerender({ view, message: '已複製主題名稱。' });
      },
    });
    const qr = make('div', { className: 'pa-pp-qr' });
    if (view.subscribeQr) qr.innerHTML = view.subscribeQr;
    const ntfyGuide = config.isNtfyOn
      ? [
          make('div', { className: 'pa-pp-guide-note', textContent: '照下面三步設定（右邊是示意圖，實際畫面依 App 版本可能略有不同）：' }),
          step({
            number: 1,
            title: '手機裝 ntfy App',
            children: [make('p', { className: 'pa-pp-hint', textContent: 'iPhone 到 App Store、Android 到 Google Play 搜尋「ntfy」，安裝。免費、不用註冊帳號。' })],
            picture: illustration({ screen: 'store' }),
          }),
          step({
            number: 2,
            title: '訂閱你的主題',
            children: [
              make('p', { className: 'pa-pp-hint', textContent: '用手機相機掃這個 QR Code，會打開訂閱頁，按「在 ntfy App 訂閱」就好。沒反應的話（iPhone 可能不支援），按那頁的「複製主題名稱」，到 ntfy App 按右下角「＋」貼上、伺服器用預設的 ntfy.sh，按「訂閱」。' }),
              ...(view.subscribeQr ? [qr] : []),
              make('p', { className: 'pa-pp-hint', textContent: '相機不給複製的話：打開手機連線的網頁（設定裡的「手機連線」），按 🔔 的「複製主題名稱」；或照下面這串自己輸入。' }),
              topicInput,
              copyTopic,
              make('p', { className: 'pa-pp-hint', textContent: '主題名稱就是密碼：知道的人都收得到、也能亂發，不要給別人。' }),
            ],
            picture: illustration({ screen: 'subscribe', topic: config.ntfyTopic }),
          }),
          step({
            number: 3,
            title: '傳一則測試',
            children: [make('p', { className: 'pa-pp-hint', textContent: '按下去，手機應該馬上跳一則「工坊」的通知。沒收到的話，確認第 2 步的主題名稱一字不差。' }), ui().button({ text: '傳測試通知', isPrimary: true, onClick: test })],
            picture: illustration({ screen: 'notified' }),
          }),
        ]
      : [];

    const buttons = make('div', { className: 'pa-pp-buttons' });
    buttons.append(...(config.isNtfyOn ? [] : [ui().button({ text: '傳測試通知', onClick: test })]), ui().button({ text: '關閉視窗', isPrimary: !config.isNtfyOn, onClick: close }));

    box.replaceChildren(
      make('h3', { textContent: '🔔 手機通知' }),
      make('p', { textContent: 'agent 做完一輪、或停下來等你回答／核准時，推一則通知到手機。短時間內的幾則會合併成一則。' }),
      toggle({ label: 'LINE（用你的 LINE 遙控 bot 推播）', title: '要先在「LINE 遙控」設定並綁定', key: 'isLineOn', isAllowed: isLineReady, blockedText: '還沒設定並綁定 LINE 遙控，先到設定的「LINE 遙控」完成' }),
      toggle({ label: 'ntfy（手機裝 ntfy App，免註冊）', title: '免註冊的推播服務 ntfy.sh', key: 'isNtfyOn' }),
      ...ntfyGuide,
      toggle({ label: '做完一輪就通知', key: 'onDone' }),
      toggle({ label: '在等你回答、核准權限時通知', key: 'onWaiting' }),
      toggle({ label: '電腦前有操作（2 分鐘內）就不推', title: '你人就在電腦前時，不用再打擾手機', key: 'skipWhenActive' }),
      ...(isLineReady ? [] : [make('p', { className: 'pa-pp-hint', textContent: 'LINE 還沒設定或綁定，所以不能選。' })]),
      ...(message ? [make('div', { className: 'pa-pp-error', textContent: message })] : []),
      buttons,
    );
  };

  const open = async () => {
    if (!document.getElementById(STYLE_ID)) document.head.append(make('style', { id: STYLE_ID, textContent: css }));
    close();
    const backdrop = make('div', { id: DIALOG_ID });
    const box = make('div', { className: 'pa-pp-box' });
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-label', '手機通知');
    backdrop.append(box);
    backdrop.addEventListener('mousedown', (event) => event.target === backdrop && close());
    backdrop.addEventListener('keydown', (event) => event.key === 'Escape' && (event.stopPropagation(), close()));
    document.body.append(backdrop);
    try {
      render({ box, view: await invoke('phone_push_config') });
    } catch (error) {
      box.replaceChildren(make('h3', { textContent: '🔔 手機通知' }), make('div', { className: 'pa-pp-error', textContent: errorText(error) }));
    }
  };

  const settingsRow = (template) => {
    const node = template.cloneNode(false);
    node.setAttribute('data-pa-phone-push', 'true');
    node.title = 'agent 做完或在等你時，推通知到手機（LINE、ntfy）';
    node.append(make('span', { textContent: '手機通知…' }));
    node.addEventListener('click', open);
    queueMicrotask(refreshRows);
    return node;
  };

  // 手機連線的網頁打開了 ntfy：重讀設定（不然以為還沒開任何管道，事件不會送出去）；設定視窗開著就跟著重畫
  const reload = async () => {
    const view = await invoke('phone_push_config');
    applyConfig(view.config);
    const box = document.querySelector(`#${DIALOG_ID} .pa-pp-box`);
    if (box) render({ box, view });
  };

  window.__paPhonePush = { waiting, settingsRow, open, reload };

  const start = () => app().onServerMessage(onAgentStatus);
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
