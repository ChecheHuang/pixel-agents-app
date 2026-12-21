// LINE 遙控（Rust 在 src/line/）：
// - 設定面板多一列「LINE 遙控…」（settings-integration.js 呼叫 __paLine.settingsRow），點開是設定視窗：
//   建 bot 的步驟、填金鑰（存在系統認證管理員）、登入 Dev Tunnels、選 LINE agent 的專案資料夾、開關、綁定本人
// - 監看 LINE 專用 agent：它從「沒在等」變成「在等你」（問問題、等權限）時呼叫 line_agent_waiting，
//   Rust 把畫面上的選單推到 LINE。這個要用 setInterval：視窗最小化、人不在電腦前正是最需要推播的時候
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const WATCH_MS = 1000;
  // 跟 notify.js 一樣：偵測偶爾漏一兩次，離開等待超過這段時間才當作這次等待結束
  const GRACE_MS = 3000;
  const DIALOG_REFRESH_MS = 2000;
  const DIALOG_ID = 'pa-line-dialog';
  const STYLE_ID = 'pa-line-style';
  const LINKS = {
    entry: 'https://entry.line.biz/form/entry/unverified',
    manager: 'https://manager.line.biz/',
    developers: 'https://developers.line.biz/console/',
  };

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);

  // ---- 監看 LINE agent ----
  const watch = { agentId: null, lastSeenAt: new Map() };
  const scan = () => {
    if (watch.agentId == null || typeof app()?.waitingAgents !== 'function') return;
    const now = Date.now();
    const waiting = app().waitingAgents().filter(({ agentId }) => agentId === watch.agentId);
    const keyOf = ({ agentId, kind }) => `${agentId}:${kind}`;
    const fresh = waiting.filter((item) => !watch.lastSeenAt.has(keyOf(item)));
    waiting.forEach((item) => watch.lastSeenAt.set(keyOf(item), now));
    [...watch.lastSeenAt].filter(([, seenAt]) => now - seenAt > GRACE_MS).forEach(([key]) => watch.lastSeenAt.delete(key));
    fresh.forEach(({ agentId, kind }) => invoke('line_agent_waiting', { agentId, kind }).catch((error) => console.warn('[line] 通知等待失敗', error)));
  };
  const syncAgent = async () => {
    const status = await invoke('line_status').catch(() => null);
    watch.agentId = status?.agentId ?? null;
    return status;
  };

  // ---- 收件匣（開了「先收件匣」時，LINE 傳來的文字存在 Rust，這裡只留一份給 inbox.js 畫）----
  // 不輪詢：啟動時問一次，之後有新的由 Rust 呼叫 inboxChanged
  const inbox = { items: [] };
  const DISPATCH_AGENT_NAME = 'LINE 派工';
  const loadInbox = () => invoke('line_inbox').then((items) => (inbox.items = items)).catch(() => {});
  const removeFromInbox = async (id) => {
    inbox.items = await invoke('line_inbox_remove', { itemId: id });
  };
  // agentId 是 null 就用 LINE 設定選的專案資料夾新開一個 agent。送成功才從收件匣拿掉，失敗訊息留著
  // 派送中的訊息 id：連點「派送」不能派出兩次（等的是 launchChatWith，要好幾秒）
  const dispatching = new Set();
  const dispatchItem = async ({ item, agentId }) => {
    if (dispatching.has(item.id)) return;
    dispatching.add(item.id);
    try {
      if (agentId == null) {
        const status = await invoke('line_status');
        if (!status.projectPath) throw new Error('還沒選專案資料夾：到「設定 → LINE 遙控」的 ④ 選一個');
        await app().launchChatWith({ path: status.projectPath, name: app().reserveAgentName?.(DISPATCH_AGENT_NAME) ?? DISPATCH_AGENT_NAME, message: item.text });
      } else {
        await invoke('agent_handoff_send', { to: agentId, text: item.text });
        app().activateAgent?.(agentId);
      }
    } catch (error) {
      dispatching.delete(item.id);
      return ui().notice({ title: '沒派出去', lines: [errorText(error), '訊息還留在收件匣。'] });
    }
    // 已經派出去了：從收件匣拿掉失敗不能說「沒派出去」（使用者會重派、變成送兩次）
    try {
      await removeFromInbox(item.id);
    } catch (error) {
      ui().notice({ title: '已派出去，但收件匣沒清掉', lines: [errorText(error), '這則已經送出，不用再派一次，可以手動刪掉。'] });
    } finally {
      dispatching.delete(item.id);
    }
  };
  const dismissItem = async (item) => {
    const isSure = await ui().confirm({ title: '不要這則了？', lines: [item.text], okText: '刪除' });
    if (isSure) await removeFromInbox(item.id).catch((error) => ui().notice({ title: '刪不掉', lines: [errorText(error)] }));
  };

  // ---- 設定視窗 ----
  const css = `
    #${DIALOG_ID} { position: fixed; inset: 0; z-index: 2000; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${DIALOG_ID} .pa-line-box {
      width: min(560px, calc(100vw - 32px)); max-height: calc(100vh - 48px); overflow: auto; display: flex; flex-direction: column; gap: 12px;
      padding: 14px 16px; box-sizing: border-box; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #${DIALOG_ID}, #${DIALOG_ID} * { font-family: var(--pa-font) !important; font-size: var(--pa-font-size); }
    #${DIALOG_ID} h3 { margin: 0; font-size: var(--pa-font-size-title) !important; }
    #${DIALOG_ID} h4 { margin: 0 0 6px; font-weight: 700; }
    #${DIALOG_ID} .pa-line-step { padding: 10px 12px; border: 1px solid var(--color-border, #4a4a6a); display: flex; flex-direction: column; gap: 6px; }
    #${DIALOG_ID} .pa-line-text { line-height: 1.6; white-space: pre-wrap; overflow-wrap: anywhere; }
    #${DIALOG_ID} .pa-line-muted { color: var(--color-text-muted, #ffffff99); font-size: var(--pa-font-size-small) !important; }
    #${DIALOG_ID} .pa-line-warning { padding: 6px 10px; line-height: 1.6; font-size: var(--pa-font-size-small) !important; color: #ffd27a; background: color-mix(in srgb, #ffb020 14%, transparent); border-left: 3px solid #ffb020; white-space: pre-wrap; }
    #${DIALOG_ID} .pa-line-row { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
    #${DIALOG_ID} .pa-line-input, #${DIALOG_ID} select {
      min-height: 28px; padding: 4px 8px; box-sizing: border-box; color: inherit; width: 100%;
      background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${DIALOG_ID} .pa-line-code { font-size: 28px !important; font-weight: 700; letter-spacing: 6px; }
    #${DIALOG_ID} .pa-line-ok { color: #8be39b; }
    #${DIALOG_ID} .pa-line-bad { color: #ff9b8f; }
  `;
  const installStyle = () => {
    if (document.getElementById(STYLE_ID)) return;
    document.head.append(Object.assign(document.createElement('style'), { id: STYLE_ID, textContent: css }));
  };
  const make = ({ tag = 'div', className = '', text = '' }) => Object.assign(document.createElement(tag), { className, textContent: text });
  const button = ({ text, onClick, isPrimary = false }) => ui().button({ text, isPrimary, onClick });
  const step = ({ title, children }) => {
    const box = make({ className: 'pa-line-step' });
    box.append(make({ tag: 'h4', text: title }), ...children);
    return box;
  };
  const row = (children) => {
    const node = make({ className: 'pa-line-row' });
    node.append(...children);
    return node;
  };
  const text = (value, className = 'pa-line-text') => make({ className, text: value });

  // 對話框開著時才有的狀態；關掉就丟掉
  const dialog = { node: null, timer: null, lastKey: '', busy: '', devtunnel: null, login: null, inputs: null };

  // 設定面板那一列的尾巴：沒設定金鑰、已設定但沒開、開著還沒綁定、開著且已綁定
  const statusText = (status) => (!status.hasSecrets ? '未設定' : !status.isEnabled ? '已關閉' : status.isBound ? '已開啟' : '待綁定');
  const refreshRows = async () => {
    const status = await invoke('line_status').catch(() => null);
    if (status) document.querySelectorAll('[data-pa-line]').forEach((row) => window.__paUi?.setRowTail({ row, status: statusText(status) }));
  };

  const closeDialog = () => {
    clearInterval(dialog.timer);
    const wasOpen = Boolean(dialog.node);
    dialog.node?.remove();
    Object.assign(dialog, { node: null, timer: null, lastKey: '', busy: '', login: null, inputs: null });
    if (wasOpen) refreshRows();
  };

  // 在內建瀏覽器開連結：瀏覽器疊在頁面上面，先把設定視窗收起來，設定好再從設定面板打開
  const openLink = async (url) => {
    closeDialog();
    await invoke('clipboard_set_text', { text: url }).catch(() => {});
    try {
      if (!window.__paShare?.openInBrowser) throw new Error('沒有內建瀏覽器');
      await window.__paShare.openInBrowser(url);
    } catch {
      ui().notice({ title: '請自己打開這個網址', lines: [url, '（已複製到剪貼簿）'] });
    }
  };

  const run = async ({ label, work }) => {
    dialog.busy = label;
    await refresh({ isForced: true });
    try {
      await work();
    } catch (error) {
      ui().notice({ title: `${label}失敗`, lines: [errorText(error)] });
    } finally {
      dialog.busy = '';
      await syncAgent();
      await refresh({ isForced: true });
    }
  };

  const secretInputs = () => {
    if (dialog.inputs) return dialog.inputs;
    const input = (placeholder) => Object.assign(make({ tag: 'input', className: 'pa-line-input' }), { type: 'password', placeholder, autocomplete: 'off', spellcheck: false });
    dialog.inputs = { secret: input('Channel secret'), token: input('Channel access token（long-lived）') };
    return dialog.inputs;
  };

  const loginDevTunnels = () =>
    run({
      label: '登入 Dev Tunnels',
      work: async () => {
        const { url, code } = await invoke('devtunnel_login_start');
        await invoke('clipboard_set_text', { text: code }).catch(() => {});
        dialog.login = { url, code };
        await refresh({ isForced: true });
        const user = await invoke('devtunnel_login_wait');
        dialog.login = null;
        dialog.devtunnel = { loggedIn: true, user };
      },
    });

  // 引導設定：開一個新對話（左邊 Claude），它開網頁時內建瀏覽器出現在右邊；資料夾裡的 CLAUDE.md 是步驟（src/line/guide.md）
  const GUIDE_AGENT_NAME = 'LINE 設定';
  const GUIDE_FIRST_MESSAGE = '請開始帶我設定 LINE 遙控。';
  const startGuide = async () => {
    if (!app()?.launchChatWith || !app()?.chatFolderName) return ui().notice({ title: '開不了引導', lines: ['工坊還沒準備好，稍等一下再試。'] });
    try {
      const path = await invoke('line_guide_prepare', { name: app().chatFolderName() });
      closeDialog();
      await app().launchChatWith({ path, name: GUIDE_AGENT_NAME, message: GUIDE_FIRST_MESSAGE });
    } catch (error) {
      ui().notice({ title: '開不了引導', lines: [errorText(error)] });
    }
  };

  const stepGuide = () =>
    step({
      title: '🤖 最簡單：讓 Claude 帶你設定',
      children: [
        text('開一個新對話，左邊是 Claude、右邊是瀏覽器。你只要登入 LINE 和 GitHub、用手機掃碼，其他步驟 Claude 來操作，送出前會先問你。金鑰由工坊自己從頁面讀取，不會出現在對話裡。'),
        row([button({ text: '讓 Claude 帶我設定', isPrimary: true, onClick: startGuide })]),
        text('想自己來就照下面的 ①～⑥。', 'pa-line-muted'),
      ],
    });

  const stepCreateBot = () =>
    step({
      title: '① 建立自己的 LINE bot（只要做一次）',
      children: [
        text(
          [
            '1. 申請一個 LINE 官方帳號（免費方案就夠）。',
            '2. 到官方帳號管理後台：設定 → Messaging API → 啟用，選或建一個 Provider。',
            '3. 同一個後台：設定 → 回應設定，「聊天」關掉、「Webhook」打開，「自動回應訊息」關掉。',
            '4. 到 LINE Developers 找到這個 channel：Basic settings 複製 Channel secret；Messaging API 分頁最下面 Issue 一個 Channel access token。',
          ].join('\n'),
        ),
        row([
          button({ text: '申請官方帳號', onClick: () => openLink(LINKS.entry) }),
          button({ text: '官方帳號管理後台', onClick: () => openLink(LINKS.manager) }),
          button({ text: 'LINE Developers', onClick: () => openLink(LINKS.developers) }),
        ]),
        text('免費方案每個月能主動推播的則數有限；這裡只有「Claude 停下來問你」時才推播，其他都用不算額度的回覆。', 'pa-line-muted'),
      ],
    });

  const stepSecrets = (status) => {
    const { secret, token } = secretInputs();
    const save = () =>
      run({
        label: '儲存金鑰',
        work: async () => {
          const bot = await invoke('line_save_secrets', { channelSecret: secret.value, accessToken: token.value });
          secret.value = '';
          token.value = '';
          ui().notice({ title: '金鑰已存好', lines: [`bot：${bot.botName}（${bot.botBasicId}）`, '金鑰存在系統的認證管理員，不會留在檔案裡。'] });
        },
      });
    const clear = async () => {
      const isSure = await ui().confirm({ title: '刪除 LINE 金鑰？', lines: ['會一起關掉 LINE 遙控、解除綁定。換一個 bot 時再用。'], okText: '刪除' });
      if (isSure) await run({ label: '刪除金鑰', work: () => invoke('line_clear_secrets') });
    };
    const saved = status.hasSecrets
      ? [text(`✓ 已存${status.botName ? `（bot：${status.botName} ${status.botBasicId ?? ''}）` : ''}`, 'pa-line-text pa-line-ok'), text('要換就填新的再按儲存。', 'pa-line-muted')]
      : [];
    return step({
      title: '② 填入 bot 的金鑰',
      children: [...saved, secret, token, row([button({ text: '儲存', isPrimary: true, onClick: save }), ...(status.hasSecrets ? [button({ text: '刪除金鑰', onClick: clear })] : [])])],
    });
  };

  const stepDevTunnels = () => {
    const dev = dialog.devtunnel;
    const children = (() => {
      if (dialog.login) {
        return [
          text('在打開的 GitHub 頁面貼上這組代碼（已複製）按 Continue：'),
          text(dialog.login.code, 'pa-line-code'),
          row([button({ text: '打開登入頁', onClick: () => openLink(dialog.login.url) })]),
        ];
      }
      if (!dev) return [text('檢查中…', 'pa-line-muted')];
      if (dev.loggedIn) return [text(`✓ 已登入：${dev.user ?? ''}`, 'pa-line-text pa-line-ok')];
      const note = dev.installed ? '' : '（第一次會先下載微軟的 devtunnel，約 25 MB）';
      return [text(`LINE 要透過微軟 Dev Tunnels 把訊息送進這台電腦，需要用 GitHub 帳號登入一次${note}。`), row([button({ text: '用 GitHub 登入', isPrimary: true, onClick: loginDevTunnels })])];
    })();
    return step({ title: '③ 登入 Dev Tunnels', children });
  };

  const stepProject = (status) => {
    const projects = window.__paDesktop?.projects() ?? [];
    const select = make({ tag: 'select' });
    const options = [{ name: '（還沒選）', path: '' }, ...projects];
    // 存的資料夾不在「+」清單裡也要顯示出來
    const all = status.projectPath && !projects.some(({ path }) => path === status.projectPath) ? [...options, { name: status.projectPath, path: status.projectPath }] : options;
    select.append(...all.map(({ name, path }) => Object.assign(make({ tag: 'option', text: path ? `${name} — ${path}` : name }), { value: path })));
    select.value = status.projectPath ?? '';
    select.addEventListener('change', () => run({ label: '選專案資料夾', work: () => invoke('line_set_project', { projectPath: select.value || null }) }));
    return step({
      title: '④ LINE 專用 Claude 在哪個資料夾工作',
      children: [select, text('第一次收到訊息時會在這裡開一個名叫「LINE」的 agent，之後的訊息都進同一段對話。清單是「+」選單裡的專案。', 'pa-line-muted')],
    });
  };

  const stepSwitch = (status) => {
    const toggle = () => run({ label: status.isEnabled ? '關閉 LINE 遙控' : '啟用 LINE 遙控', work: () => invoke('line_set_enabled', { isEnabled: !status.isEnabled }) });
    const state = (() => {
      if (status.isTunnelLost) return text('● 通道斷了（網路斷太久或 Dev Tunnels 登出）：關掉再打開', 'pa-line-text pa-line-bad');
      if (status.isRunning) return text('● 執行中：LINE 傳來的訊息會送進來', 'pa-line-text pa-line-ok');
      if (status.isEnabled) return text('● 已啟用，但沒有接上（看下面的原因）', 'pa-line-text pa-line-bad');
      return text('● 關閉中', 'pa-line-muted');
    })();
    const warnings = [
      ...(status.isRunning && status.isWebhookActive === false ? ['LINE 後台的 Webhook 還沒打開：官方帳號管理後台 → 設定 → 回應設定，把「Webhook」打開。'] : []),
      ...(status.error ? [status.error] : []),
    ];
    return step({
      title: '⑤ 開關',
      children: [
        state,
        row([button({ text: status.isEnabled ? '關閉' : '啟用', isPrimary: !status.isEnabled, onClick: toggle })]),
        ...(status.webhookUrl ? [text(`Webhook 網址（已自動設到 LINE 後台）：\n${status.webhookUrl}`, 'pa-line-muted')] : []),
        ...warnings.map((warning) => text(warning, 'pa-line-warning')),
        text('開著的時候會多一支 devtunnel 在背景；工坊關掉就一起關，下次開會自動接上。', 'pa-line-muted'),
      ],
    });
  };

  const stepInboxMode = (status) => {
    const toggle = () => run({ label: '切換收訊方式', work: () => invoke('line_set_inbox_mode', { isInboxMode: !status.isInboxMode }) });
    return step({
      title: '收到訊息後',
      children: [
        text(status.isInboxMode ? '● 先收件匣：訊息先放在工坊上方的「收件匣」，你選好派給哪個 agent 才送出' : '● 直接送：訊息立刻送進 LINE 專用 agent', 'pa-line-text'),
        row([button({ text: status.isInboxMode ? '改成直接送' : '改成先收件匣', onClick: toggle })]),
      ],
    });
  };

  const stepBind = (status) => {
    const start = () => run({ label: '產生綁定碼', work: () => invoke('line_bind_start') });
    const unbind = async () => {
      const isSure = await ui().confirm({ title: '解除綁定？', lines: ['解除後 LINE 傳來的訊息都不會處理，要重新綁定才會。'], okText: '解除' });
      if (isSure) await run({ label: '解除綁定', work: () => invoke('line_unbind') });
    };
    const friendUrl = status.botBasicId ? `https://line.me/R/ti/p/${encodeURIComponent(status.botBasicId)}` : null;
    const children = (() => {
      if (status.bindCode) {
        const minutes = Math.ceil((status.bindSecondsLeft ?? 0) / 60);
        return [
          text(`用手機加 bot 好友${friendUrl ? `（${friendUrl}）` : ''}，把這 6 碼傳給它（${minutes} 分鐘內有效）：`),
          text(status.bindCode, 'pa-line-code'),
          text(status.isRunning ? '收到後這裡會變成「已綁定」。' : '要先在 ⑤ 啟用，bot 才收得到。', status.isRunning ? 'pa-line-muted' : 'pa-line-warning'),
        ];
      }
      if (status.isBound) return [text('✓ 已綁定你的 LINE：只有你傳的訊息會交給 Claude', 'pa-line-text pa-line-ok'), row([button({ text: '重新綁定', onClick: start }), button({ text: '解除綁定', onClick: unbind })])];
      return [text('還沒綁定：誰傳訊息都不會處理。'), row([button({ text: '產生綁定碼', isPrimary: true, onClick: start })])];
    })();
    return step({ title: '⑥ 綁定你的 LINE', children });
  };

  const stepUsage = () =>
    step({
      title: '怎麼用',
      children: [
        text(
          [
            '・直接傳文字：預設交給 LINE 專用的 Claude，bot 回「已交給 Claude」；改成「先收件匣」就是先收著，到工坊上方的收件匣選要派給誰。',
            '・Claude 停下來問你或要權限：bot 會把選單傳給你，回數字就是選那一項。',
            '・回「取消」：按 Esc（關掉選單，或中斷 Claude 正在做的事）。',
            '・做完的結果回工坊看。',
          ].join('\n'),
        ),
      ],
    });

  async function refresh({ isForced = false } = {}) {
    if (!dialog.node) return;
    const status = await syncAgent();
    if (!dialog.node || !status) return;
    const key = JSON.stringify([status, dialog.busy, dialog.devtunnel, dialog.login]);
    // 內容沒變就不重畫（輸入框是同一個節點，重畫也不會清掉已經打的字）
    if (!isForced && key === dialog.lastKey) return;
    dialog.lastKey = key;
    const box = dialog.node.querySelector('.pa-line-box');
    box.replaceChildren(
      make({ tag: 'h3', text: '📱 LINE 遙控：用手機 LINE 傳訊息給 Claude' }),
      ...(dialog.busy ? [text(`${dialog.busy}中…`, 'pa-line-warning')] : []),
      ...(status.isBound && status.isEnabled ? [] : [stepGuide()]),
      stepCreateBot(),
      stepSecrets(status),
      stepDevTunnels(),
      stepProject(status),
      stepSwitch(status),
      stepInboxMode(status),
      stepBind(status),
      stepUsage(),
      row([button({ text: '關閉', onClick: closeDialog })]),
    );
  }

  const openDialog = () => {
    installStyle();
    closeDialog();
    const node = make({});
    node.id = DIALOG_ID;
    const box = make({ className: 'pa-line-box' });
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    box.setAttribute('aria-label', 'LINE 遙控');
    node.append(box);
    node.addEventListener('pointerdown', (event) => event.target === node && closeDialog());
    node.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      closeDialog();
    });
    document.body.append(node);
    dialog.node = node;
    refresh({ isForced: true });
    // devtunnel_status 會跑一次 devtunnel，只在打開時問一次
    invoke('devtunnel_status')
      .then((dev) => {
        dialog.devtunnel = dev;
        refresh();
      })
      .catch(() => {});
    // 等綁定碼被收到、啟動完成這類由手機或背景觸發的變化；只在視窗開著時跑
    dialog.timer = setInterval(() => refresh(), DIALOG_REFRESH_MS);
  };

  // 設定面板的一列（樣式複製面板裡既有的列，同 settings-integration.js）
  const settingsRow = (template) => {
    const node = template.cloneNode(false);
    node.setAttribute('data-pa-line', 'true');
    node.title = '用手機 LINE 傳訊息給工坊裡的 Claude';
    node.append(Object.assign(document.createElement('span'), { textContent: 'LINE 遙控…' }));
    node.addEventListener('click', openDialog);
    refreshRows();
    return node;
  };

  window.__paLine = {
    settingsRow,
    open: openDialog,
    inboxItems: () => inbox.items,
    inboxChanged: (items) => {
      inbox.items = items;
    },
    dispatchItem,
    dismissItem,
    // Rust 那邊狀態變了（綁定成功、開了新的 LINE agent）
    changed: () => {
      syncAgent();
      refresh();
    },
  };

  const start = () => {
    syncAgent();
    loadInbox();
    setInterval(scan, WATCH_MS);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
