// 右上角的「電腦操作」🖥：總開關，加一個輸入框直接交代 agent 去操作電腦。
// - 開關：關著時所有 desktop_* 工具直接被擋下（pixel-agents-mcp 的 desktop.rs 讀 desktop-confirm.json 的 desktopEnabled）
// - 指令框：選一個 Claude agent、打一句話，加上「用 desktop_* 工具」的前綴後貼進它的終端機（browser-select.js 的 pasteToClaude）
// - 倒數秒數在每次提醒的 toast 上調（desktop-ops.js），不在這裡
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;
  // 電腦操作（desktop_* 工具）目前只有 Windows 版做得到：別的平台不放這顆按鈕，免得開了卻沒有工具可用
  if (!/Win/.test(navigator.platform)) return;

  const BUTTON_ID = 'pa-desktop-button';
  const PANEL_ID = 'pa-desktop-panel';
  // 跟 browser.js（1）、lan.js（2）、inbox.js（3）排在同一排，放最左邊
  const TOPBAR_ORDER = 0;
  const PANEL_TOP_PX = 52;
  const TASK_PREFIX = '請用 desktop_* 工具（先呼叫 desktop_help 看用法）幫我操作電腦：';

  const state = { isEnabled: true };
  const select = () => window.__paBrowserSelect;
  const app = () => window.__pixelAgentsApp;

  const css = `
    #${BUTTON_ID} {
      position: relative; display: flex; align-items: center; justify-content: center; height: 28px; min-width: 28px; padding: 0 6px; box-sizing: border-box;
      cursor: pointer; user-select: none; font-size: var(--pa-font-size-small); color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    /* 關閉時整顆變暗，一眼看得出 agent 現在不能動電腦 */
    #${BUTTON_ID}[data-enabled="false"] { opacity: .5; }
    #${PANEL_ID} {
      position: fixed; top: ${PANEL_TOP_PX}px; right: 16px; z-index: 3000; width: min(360px, 92vw); box-sizing: border-box;
      display: flex; flex-direction: column; gap: 8px; padding: 12px 14px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${PANEL_ID} .pa-dp-title { font-weight: 700; }
    #${PANEL_ID} .pa-dp-hint { font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-dp-switch { display: flex; align-items: center; justify-content: space-between; gap: 8px; cursor: pointer; user-select: none; }
    #${PANEL_ID} .pa-dp-box { width: 14px; height: 14px; display: flex; align-items: center; justify-content: center; font-size: 11px; color: #fff; border: 2px solid #ffffff80; }
    #${PANEL_ID} .pa-dp-switch[aria-checked="true"] .pa-dp-box { background: var(--color-accent, #5b4bd5); }
    #${PANEL_ID} select, #${PANEL_ID} textarea {
      box-sizing: border-box; width: 100%; padding: 4px 8px; color: inherit; font: inherit;
      background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${PANEL_ID} textarea { min-height: 64px; resize: vertical; }
    #${PANEL_ID} button.pa-dp-send { align-self: flex-end; cursor: pointer; padding: 6px 16px; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-accent, #5b4bd5); }
    #${PANEL_ID} button.pa-dp-send:disabled { opacity: .5; cursor: default; }
    #${PANEL_ID} .pa-dp-notice { min-height: 1.2em; font-size: 12px; }
  `;

  const loadSettings = () => invoke('desktop_confirm_settings');

  // 只改開關，其他設定照舊：先讀目前的再整份存回去
  const saveEnabled = async (isEnabled) => {
    const saved = await loadSettings();
    await invoke('set_desktop_confirm_settings', { notify: saved.notify, inDesktop: saved.inDesktop, sendToast: saved.sendToast, vetoSecs: saved.vetoSecs, desktopEnabled: isEnabled });
  };

  const make = ({ tag = 'div', className = '', text = '' } = {}) => Object.assign(document.createElement(tag), { className, textContent: text });

  const button = (() => {
    const node = make({ tag: 'button', text: '🖥' });
    node.id = BUTTON_ID;
    node.type = 'button';
    node.setAttribute('aria-label', '電腦操作');
    return node;
  })();

  // 值變了才寫 DOM
  const paintButton = () => {
    const key = String(state.isEnabled);
    if (button.dataset.enabled === key) return;
    button.dataset.enabled = key;
    button.title = state.isEnabled ? '電腦操作：開（agent 可以請求操作你的電腦，每次都會倒數提醒）' : '電腦操作：關（agent 的電腦操作全部被擋下）';
  };

  const closePanel = () => {
    document.getElementById(PANEL_ID)?.remove();
    document.removeEventListener('pointerdown', onOutside, true);
    document.removeEventListener('keydown', onKey, true);
  };
  const onOutside = (event) => {
    const panel = document.getElementById(PANEL_ID);
    if (panel && !panel.contains(event.target) && !button.contains(event.target)) closePanel();
  };
  const onKey = (event) => event.key === 'Escape' && closePanel();

  const agentOptions = () => {
    const agents = select()?.claudeAgents?.() ?? [];
    return agents.map((agentId) => Object.assign(document.createElement('option'), { value: String(agentId), textContent: app()?.agentNameOf?.(agentId) || `agent ${agentId}` }));
  };

  const openPanel = () => {
    if (document.getElementById(PANEL_ID)) return closePanel();
    const panel = make({});
    panel.id = PANEL_ID;
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-label', '電腦操作');

    const box = make({ className: 'pa-dp-box' });
    const label = make({ tag: 'span', text: '允許 agent 操作我的電腦' });
    const toggle = make({ className: 'pa-dp-switch' });
    toggle.setAttribute('role', 'switch');
    toggle.tabIndex = 0;
    toggle.append(label, box);

    const target = make({ tag: 'select' });
    target.setAttribute('aria-label', '交給哪個 agent');
    const task = make({ tag: 'textarea' });
    task.placeholder = '想請 agent 做什麼？例如：幫我截圖目前的 Chrome 視窗';
    const notice = make({ className: 'pa-dp-notice' });
    const send = make({ tag: 'button', className: 'pa-dp-send', text: '交給 agent' });
    send.type = 'button';

    const paintPanel = () => {
      toggle.setAttribute('aria-checked', String(state.isEnabled));
      box.textContent = state.isEnabled ? '✓' : '';
      send.disabled = !state.isEnabled;
      target.disabled = !state.isEnabled;
      task.disabled = !state.isEnabled;
      notice.textContent = state.isEnabled ? '' : '已關閉：agent 呼叫電腦操作會直接被擋下，這裡也不能交代。';
    };
    const flip = async () => {
      const next = !state.isEnabled;
      try {
        await saveEnabled(next);
        state.isEnabled = next;
      } catch (error) {
        notice.textContent = `切換失敗：${window.__paUi?.friendlyError?.(error) ?? error}`;
        return;
      }
      paintButton();
      paintPanel();
    };
    toggle.addEventListener('click', flip);
    toggle.addEventListener('keydown', (event) => (event.key === ' ' || event.key === 'Enter') && (event.preventDefault(), flip()));

    const deliver = async () => {
      const text = task.value.trim();
      if (!text) return void (notice.textContent = '先打要做的事');
      const agentId = Number(target.value);
      if (!target.value) return void (notice.textContent = '找不到 Claude agent，先開一個 Claude 再交代');
      send.disabled = true;
      try {
        await select().pasteToClaude({ agentId, message: `${TASK_PREFIX}${text}` });
        task.value = '';
        notice.textContent = `✓ 已交給 ${target.selectedOptions[0]?.textContent ?? 'agent'}`;
      } catch (error) {
        notice.textContent = `送出失敗：${window.__paUi?.friendlyError?.(error) ?? error}`;
      } finally {
        send.disabled = !state.isEnabled;
      }
    };
    send.addEventListener('click', deliver);
    // Ctrl+Enter 送出；單獨 Enter 保留給換行
    task.addEventListener('keydown', (event) => event.key === 'Enter' && event.ctrlKey && (event.preventDefault(), deliver()));

    const options = agentOptions();
    target.append(...(options.length ? options : [Object.assign(document.createElement('option'), { value: '', textContent: '（沒有 Claude agent）' })]));
    const preferred = select()?.defaultTarget?.();
    if (preferred != null && options.some((option) => option.value === String(preferred))) target.value = String(preferred);

    panel.append(
      make({ className: 'pa-dp-title', text: '電腦操作' }),
      toggle,
      make({ className: 'pa-dp-hint', text: '開著時，每次操作前右上角會跳提醒倒數，可按「拒絕」；倒數秒數在提醒上用 −／＋ 調。' }),
      target,
      task,
      send,
      notice,
    );
    paintPanel();
    document.body.append(panel);
    document.addEventListener('pointerdown', onOutside, true);
    document.addEventListener('keydown', onKey, true);
    task.focus();
  };

  const start = async () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    button.addEventListener('click', openPanel);
    window.__paTopbar.add({ button, order: TOPBAR_ORDER, label: '電腦操作' });
    paintButton();
    // 啟動時讀一次設定，之後只有這裡會改它
    state.isEnabled = (await loadSettings().catch(() => ({ desktopEnabled: true }))).desktopEnabled !== false;
    paintButton();
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
