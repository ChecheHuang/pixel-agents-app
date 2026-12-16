// 手機連線（同一個 Wi‑Fi，Rust 在 src/lan.rs）：
// - 設定面板多一列「手機連線…」（settings-integration.js 呼叫 __paLan.settingsRow），指令面板也有；點開是開關＋QR Code
// - 右上角「☰」左邊固定一顆 📱，直接打開同一個視窗；手機連線開著時亮起來
// - snapshot：手機要看的 agent 清單（名字、狀態跟畫面上一樣），Rust 收到手機的請求時才來問，不定時跑
// - folders／launch／closeAgent：手機開新 agent、關掉 agent（Rust 收到手機的請求時才呼叫）
// - 視窗開著時每 2 秒問一次狀態，看手機綁定了沒（視窗關掉就停）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const DIALOG_ID = 'pa-lan-dialog';
  const STYLE_ID = 'pa-lan-style';
  const BUTTON_ID = 'pa-lan-button';
  // 📱 貼在收件匣「☰」（inbox.js）左邊；☰ 本身每秒才對一次位置，這裡也每秒對一次就跟得上
  const INBOX_ID = 'pa-inbox';
  const PLACE_MS = 1000;
  const GAP_PX = 8;
  const EDGE_PX = 12;

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);

  const snapshot = () => {
    const withTerminal = new Set(app()?.terminalState?.().agentIds ?? []);
    return (app()?.agentSummaries?.() ?? []).map((agent) => ({
      ...agent,
      folder: app().directoryNameOf?.(agent.agentId) ?? '',
      sessionId: app().sessionOf?.(agent.agentId) ?? null,
      hasTerminal: withTerminal.has(agent.agentId),
    }));
  };

  const normalizePath = (path) => String(path).replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
  const folders = () => (app()?.launchDirectories?.() ?? []).map(({ name, path }) => ({ name, path }));

  // 只能開「+」清單裡有的資料夾：手機不能指定任意路徑
  const launch = async ({ path, name }) => {
    const directory = (app()?.launchDirectories?.() ?? []).find((listed) => normalizePath(listed.path) === normalizePath(path));
    if (!directory) throw new Error('這個資料夾不在「+」的清單裡');
    const agentId = await app().launchClaude({ directory, name: String(name ?? '').trim() || directory.name });
    return { agentId };
  };

  const closeAgent = (agentId) => {
    const close = app()?.officeView?.()?.props.onCloseAgent;
    if (!close) throw new Error('找不到關閉 agent 的功能');
    close(agentId);
    return { ok: true };
  };

  const css = `
    #${DIALOG_ID} { position: fixed; inset: 0; z-index: 2000; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${DIALOG_ID}, #${DIALOG_ID} * { font-family: var(--pa-font) !important; box-sizing: border-box; }
    #${DIALOG_ID} .pa-lan-box {
      width: min(460px, calc(100vw - 32px)); max-height: calc(100vh - 32px); overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 14px 16px;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size);
    }
    #${DIALOG_ID} h3 { margin: 0; font-size: var(--pa-font-size-title); }
    #${DIALOG_ID} p { margin: 0; line-height: 1.6; }
    #${DIALOG_ID} .pa-lan-qr { align-self: center; padding: 10px; background: #fff; line-height: 0; }
    #${DIALOG_ID} .pa-lan-qr svg { width: 220px; height: 220px; }
    #${DIALOG_ID} .pa-lan-url { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff99); overflow-wrap: anywhere; user-select: text; }
    #${DIALOG_ID} .pa-lan-warning { padding: 8px 10px; line-height: 1.6; font-size: var(--pa-font-size-small); color: #ffd27a; background: color-mix(in srgb, #ffb020 14%, transparent); border-left: 3px solid #ffb020; }
    #${DIALOG_ID} .pa-lan-buttons { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
    /* 樣式與 z-index 跟收件匣「☰」一樣（在跳出視窗的遮罩底下） */
    #${BUTTON_ID} {
      position: fixed; z-index: 49; display: flex; align-items: center; gap: 4px; height: 28px; min-width: 28px; padding: 0 6px; box-sizing: border-box; cursor: pointer;
      font-size: var(--pa-font-size-small); color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    #${BUTTON_ID} .pa-lan-icon { opacity: .5; }
    #${BUTTON_ID} .pa-lan-dot { display: none; width: 8px; height: 8px; border-radius: 50%; background: #ffb020; }
    #${BUTTON_ID}[data-state="waiting"] .pa-lan-icon, #${BUTTON_ID}[data-state="paired"] .pa-lan-icon { opacity: 1; }
    #${BUTTON_ID}[data-state="waiting"] .pa-lan-dot, #${BUTTON_ID}[data-state="paired"] .pa-lan-dot { display: block; }
    #${BUTTON_ID}[data-state="paired"] .pa-lan-dot { background: #4ade80; }
    #${BUTTON_ID}[data-state="waiting"] { border-color: #ffb020; }
    #${BUTTON_ID}[data-state="paired"] { border-color: #4ade80; }
  `;

  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);

  const PAIR_CHECK_MS = 2000;
  // 綁定成功後讓使用者看到「已連上」這一下再關
  const PAIRED_CLOSE_MS = 1200;
  // 設定面板那一列的尾巴：目前是未開、等手機、還是已綁定
  const statusText = (status) => (!status.isRunning ? '未開' : status.isPaired ? '已綁定手機' : '等手機掃描');
  const stateOf = (status) => (!status.isRunning ? 'off' : status.isPaired ? 'paired' : 'waiting');
  const showButtonState = (status) => {
    const button = document.getElementById(BUTTON_ID);
    const state = stateOf(status);
    if (!button || button.dataset.state === state) return;
    button.dataset.state = state;
    button.title = `手機連線（同一個 Wi‑Fi）：${statusText(status)}`;
  };
  const refreshRows = async () => {
    const status = await invoke('lan_status').catch(() => null);
    if (!status) return;
    document.querySelectorAll('[data-pa-lan]').forEach((row) => ui()?.setRowTail({ row, status: statusText(status) }));
    showButtonState(status);
  };
  const close = () => {
    const dialog = document.getElementById(DIALOG_ID);
    dialog?.remove();
    if (dialog) refreshRows();
  };

  // 打開視窗時手機還沒綁定、之後綁定成功：顯示「已連上」一下就自己關掉（打開時就已經綁定的，是來看狀態或關連線的，不關）
  const closeBecausePaired = (box) => {
    box.dataset.isClosing = 'true';
    box.replaceChildren(make('h3', { textContent: '📱 手機連線（同一個 Wi‑Fi）' }), make('p', { textContent: '✅ 手機已連上' }));
    setTimeout(() => box.isConnected && close(), PAIRED_CLOSE_MS);
  };

  // 視窗開著才問（等手機掃描、看綁定了沒）；狀態沒變就不重畫，免得按鈕焦點跳掉
  const watchPairing = ({ box, wasPaired }) => {
    const timer = setInterval(async () => {
      if (!box.isConnected || box.dataset.isClosing === 'true') return clearInterval(timer);
      const status = await invoke('lan_status').catch(() => null);
      if (!status?.isRunning) return;
      showButtonState(status);
      if (status.isPaired && !wasPaired) return closeBecausePaired(box);
      const key = JSON.stringify({ isRunning: status.isRunning, isPaired: status.isPaired, url: status.url, error: '' });
      if (key !== box.dataset.key) render({ box, status });
    }, PAIR_CHECK_MS);
  };

  const render = ({ box, status, error = '' }) => {
    const buttons = make('div', { className: 'pa-lan-buttons' });
    const button = (props) => ui().button(props);
    const run = (action) => async () => {
      try {
        render({ box, status: await action() });
      } catch (failure) {
        render({ box, status, error: errorText(failure) });
      }
    };
    const body = status.isRunning
      ? [
          make('p', { textContent: '用手機相機掃這個 QR Code（手機要連同一個 Wi‑Fi）：' }),
          Object.assign(make('div', { className: 'pa-lan-qr' }), { innerHTML: status.qrSvg }),
          make('div', { className: 'pa-lan-url', textContent: status.url }),
          make('p', { className: 'pa-lan-paired', textContent: status.isPaired ? '✅ 已綁定一支手機。別台裝置掃這個 QR Code 也連不上；要換手機就關掉再打開。' : '⏳ 還沒有手機連上：第一支掃描的手機會被綁定，之後別台就連不上。' }),
          make('p', { textContent: '手機上可以看每個 agent 在做什麼、回答問題或核准權限、傳話（可附圖片、影片）、看終端機並直接按鍵、開新 agent 或關掉 agent。' }),
        ]
      : [
          make('p', { textContent: '打開後，同一個 Wi‑Fi 的手機掃 QR Code 就能看 agent 狀態、回答問題、核准權限、傳話給 agent。' }),
          make('p', { textContent: '每次打開都會換一組新的連線碼；關掉或結束小黑工作室就失效。第一次打開時 Windows 可能會問防火牆，請允許「私人網路」。' }),
        ];
    const warning = make('div', { className: 'pa-lan-warning', textContent: '只在家裡或公司這種信任的 Wi‑Fi 打開。區網連線不加密；綁定的手機可以直接操作 agent 的終端機，等於能叫 agent 做任何事。' });
    buttons.append(
      status.isRunning
        ? button({ text: '關掉手機連線', onClick: run(async () => (await invoke('lan_stop'), invoke('lan_status'))) })
        : button({ text: '打開手機連線', isPrimary: true, onClick: run(() => invoke('lan_start')) }),
      button({ text: '關閉視窗', onClick: close }),
    );
    box.dataset.key = JSON.stringify({ isRunning: status.isRunning, isPaired: status.isPaired, url: status.url, error });
    box.replaceChildren(make('h3', { textContent: '📱 手機連線（同一個 Wi‑Fi）' }), ...body, warning, ...(error ? [make('div', { className: 'pa-lan-warning', textContent: error })] : []), buttons);
  };

  const open = async () => {
    if (!document.getElementById(STYLE_ID)) document.head.append(make('style', { id: STYLE_ID, textContent: css }));
    close();
    const backdrop = make('div', { id: DIALOG_ID });
    const box = make('div', { className: 'pa-lan-box' });
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-label', '手機連線');
    backdrop.append(box);
    backdrop.addEventListener('mousedown', (event) => event.target === backdrop && close());
    backdrop.addEventListener('keydown', (event) => event.key === 'Escape' && (event.stopPropagation(), close()));
    document.body.append(backdrop);
    let wasPaired = false;
    try {
      const status = await invoke('lan_status');
      wasPaired = Boolean(status.isPaired);
      render({ box, status });
    } catch (error) {
      render({ box, status: { isRunning: false }, error: errorText(error) });
    }
    box.querySelector('button')?.focus();
    watchPairing({ box, wasPaired });
  };

  // 設定面板的一列（樣式複製面板裡既有的列，同 settings-integration.js）
  const settingsRow = (template) => {
    const node = template.cloneNode(false);
    node.setAttribute('data-pa-lan', 'true');
    node.title = '同一個 Wi‑Fi 的手機掃 QR Code，就能看 agent 狀態、回答問題、核准權限';
    node.append(make('span', { textContent: '手機連線（同一個 Wi‑Fi）…' }));
    node.addEventListener('click', open);
    refreshRows();
    return node;
  };

  // 位置沒變就不寫樣式（每秒都會跑到這裡）
  const placeButton = (button) => {
    const rect = document.getElementById(INBOX_ID)?.getBoundingClientRect();
    const wanted = rect?.width
      ? { top: `${rect.top + (rect.height - button.offsetHeight) / 2}px`, left: `${rect.left - button.offsetWidth - GAP_PX}px`, right: '' }
      : { top: `${EDGE_PX}px`, right: `${EDGE_PX}px`, left: '' };
    Object.entries(wanted).filter(([key, value]) => button.style[key] !== value).forEach(([key, value]) => (button.style[key] = value));
  };

  const start = () => {
    if (!document.getElementById(STYLE_ID)) document.head.append(make('style', { id: STYLE_ID, textContent: css }));
    const button = make('button', { id: BUTTON_ID, type: 'button', title: '手機連線（同一個 Wi‑Fi）' });
    button.setAttribute('aria-label', '手機連線');
    button.append(make('span', { className: 'pa-lan-icon', textContent: '📱' }), make('span', { className: 'pa-lan-dot' }));
    button.addEventListener('click', open);
    document.body.append(button);
    placeButton(button);
    refreshRows();
    window.__paEvery(() => placeButton(button), PLACE_MS);
  };

  window.__paLan = { open, snapshot, settingsRow, folders, launch, closeAgent };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
