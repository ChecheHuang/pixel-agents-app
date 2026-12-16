// 手機通知（Rust 在 src/phone_push.rs）：agent 做完一輪、或停下來等你回答／核准時，推到手機（LINE、ntfy）。
// - 做完一輪：agentStatus 從 active 變 waiting（跟 agent-link.js 同一個判斷）；在等你：notify.js 偵測到新的等待時呼叫 waiting()
// - 短時間內的幾則合併成一則再送（FLUSH_MS），免得連續做完洗版；要不要推（開關、人在不在電腦前）由 Rust 決定
// - 沒開任何管道時不排隊、不送；沒有計時器，只有事件
// - 設定面板一列「手機通知…」（settings-integration.js 呼叫 __paPhonePush.settingsRow）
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
      const failures = await invoke('phone_push_send', { items });
      if (failures.length) console.warn('手機通知沒送成功：', failures.join('；'));
    } catch (error) {
      console.warn('手機通知失敗：', error);
    }
  };

  const enqueue = ({ agentId, kind }) => {
    if (!state.isAnyChannelOn) return;
    state.queue = [...state.queue, { name: nameOf(agentId), kind }];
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
      width: min(460px, calc(100vw - 32px)); max-height: calc(100vh - 32px); overflow: auto; display: flex; flex-direction: column; gap: 10px; padding: 14px 16px;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size);
    }
    #${DIALOG_ID} h3 { margin: 0; font-size: var(--pa-font-size-title); }
    #${DIALOG_ID} p { margin: 0; line-height: 1.6; }
    #${DIALOG_ID} .pa-pp-hint { font-size: var(--pa-font-size-small); color: var(--color-text-muted, #ffffff99); overflow-wrap: anywhere; user-select: text; }
    #${DIALOG_ID} .pa-pp-input { width: 100%; padding: 6px 8px; color: inherit; background: #00000040; border: 1px solid var(--color-border, #4a4a6a); font: inherit; }
    #${DIALOG_ID} .pa-pp-error { padding: 8px 10px; line-height: 1.6; font-size: var(--pa-font-size-small); color: #ffd27a; background: color-mix(in srgb, #ffb020 14%, transparent); border-left: 3px solid #ffb020; }
    #${DIALOG_ID} .pa-pp-buttons { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  `;

  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);
  const close = () => document.getElementById(DIALOG_ID)?.remove();

  // 設定視窗：每個開關一按就存檔；config 是目前存檔的內容，存完用 Rust 回傳的（ntfy 主題會在這時自動產生）
  const render = ({ box, config, isLineReady, message = '' }) => {
    const save = async (change) => {
      const saved = await invoke('phone_push_save', { config: { ...config, ...change } });
      applyConfig(saved);
      render({ box, config: saved, isLineReady });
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

    const topicInput = make('input', { className: 'pa-pp-input', type: 'text', value: config.ntfyTopic, spellcheck: false, 'aria-label': 'ntfy 主題名稱' });
    topicInput.addEventListener('change', () => save({ ntfyTopic: topicInput.value }).catch((error) => render({ box, config, isLineReady, message: errorText(error) })));
    const ntfyDetail = config.isNtfyOn
      ? [
          topicInput,
          make('p', { className: 'pa-pp-hint', textContent: '手機裝 ntfy App（iOS、Android 都有），訂閱上面這個主題名稱。主題名稱就是密碼：知道的人都收得到、也能亂發，不要給別人。' }),
        ]
      : [];

    const test = async () => {
      try {
        const failures = await invoke('phone_push_test');
        render({ box, config, isLineReady, message: failures.length ? failures.join('\n') : '已送出測試通知，看一下手機有沒有收到。' });
      } catch (error) {
        render({ box, config, isLineReady, message: errorText(error) });
      }
    };
    const buttons = make('div', { className: 'pa-pp-buttons' });
    buttons.append(ui().button({ text: '傳測試通知', onClick: test }), ui().button({ text: '關閉視窗', isPrimary: true, onClick: close }));

    box.replaceChildren(
      make('h3', { textContent: '🔔 手機通知' }),
      make('p', { textContent: 'agent 做完一輪、或停下來等你回答／核准時，推一則通知到手機。短時間內的幾則會合併成一則。' }),
      toggle({ label: 'LINE（用你的 LINE 遙控 bot 推播）', title: '要先在「LINE 遙控」設定並綁定', key: 'isLineOn', isAllowed: isLineReady, blockedText: '還沒設定並綁定 LINE 遙控，先到設定的「LINE 遙控」完成' }),
      toggle({ label: 'ntfy（手機裝 ntfy App）', title: '免註冊的推播服務 ntfy.sh', key: 'isNtfyOn' }),
      ...ntfyDetail,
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
      const { config, isLineReady } = await invoke('phone_push_config');
      render({ box, config, isLineReady });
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

  window.__paPhonePush = { waiting, settingsRow, open };

  const start = () => app().onServerMessage(onAgentStatus);
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
