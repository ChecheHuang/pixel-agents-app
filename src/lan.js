// 手機連線（同一個 Wi‑Fi，Rust 在 src/lan.rs）：
// - 設定面板多一列「手機連線…」（settings-integration.js 呼叫 __paLan.settingsRow），指令面板也有；點開是開關＋QR Code
// - snapshot：手機要看的 agent 清單（名字、狀態跟畫面上一樣），Rust 收到手機的請求時才來問，不定時跑
// - folders／launch／closeAgent：手機開新 agent、關掉 agent（Rust 收到手機的請求時才呼叫）
// - 視窗開著時每 2 秒問一次狀態，看手機綁定了沒（視窗關掉就停）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const DIALOG_ID = 'pa-lan-dialog';
  const STYLE_ID = 'pa-lan-style';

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
  `;

  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);

  const PAIR_CHECK_MS = 2000;
  // 綁定成功後讓使用者看到「已連上」這一下再關
  const PAIRED_CLOSE_MS = 1200;
  // 設定面板那一列的尾巴：目前是未開、等手機、還是已綁定
  const statusText = (status) => (!status.isRunning ? '未開' : status.isPaired ? '已綁定手機' : '等手機掃描');
  const refreshRows = async () => {
    const status = await invoke('lan_status').catch(() => null);
    if (status) document.querySelectorAll('[data-pa-lan]').forEach((row) => ui()?.setRowTail({ row, status: statusText(status) }));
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

  window.__paLan = { open, snapshot, settingsRow, folders, launch, closeAgent };
})();
