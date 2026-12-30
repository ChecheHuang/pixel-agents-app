// 指令面板（Ctrl+P 或 Ctrl+Shift+P，Mac 是 Cmd+P）：所有功能入口集中在一個可以搜尋的清單，打「錄影」「分享」「交接」就能直接執行。
// 功能本來散在表情符號按鈕、右鍵選單與快捷鍵裡，新同事找不到；這裡不取代那些按鈕，只是多一個找得到的地方。
// 也像 VS Code 的 Ctrl+P 能開檔：輸入檔名或路徑（相對、絕對、反斜線都行），列出目前 agent 專案資料夾裡的檔案（Rust 的 files_search），Enter 在檔案面板打開。
// - 指令大多是「按畫面上那顆既有的按鈕」：按鈕不在畫面上（例如沒開終端機時的 Git 切換）時照樣列出但變灰，
//   寫出要先做什麼（NEEDS），讓人知道有這個功能、在哪裡用
// - 另外動態列出：切到每個 agent、在「+」清單的每個資料夾開 agent
// - 「快捷鍵一覽」用同一份表產生，改快捷鍵只要改這裡的說明
// 用捕獲階段聽按鍵，終端機有焦點時也接得到；內建瀏覽器、頁面是另外的 webview，焦點在那裡時收不到（跟其他快捷鍵一樣）。
// - 常用的排前面：每個指令用了幾次只記在這台電腦的 localStorage（不送出去、沒有計時器），從面板執行或直接按畫面上那顆按鈕都算
// 測試：node --test src/command-palette.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  const MAX_RESULTS = 60;
  const usedTimes = ({ usage, command }) => usage[command.id] ?? 0;
  const bumpedUsage = ({ usage, id }) => ({ ...usage, [id]: (usage[id] ?? 0) + 1 });
  // 每個字（空白分開）都要出現在標題或關鍵字裡。排序：能用的在前 → 符合程度（標題開頭 > 標題裡有 > 只在關鍵字）→ 常用的 → 原本的順序
  const matchCommands = ({ commands, query, usage = {} }) => {
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const scoreOf = (command) => {
      // 沒打字時全部一樣分，只列現在能用的，清單才不會太長
      if (!words.length) return (command.isEnabled ?? true) ? 0 : -1;
      const title = command.title.toLowerCase();
      const haystack = `${title} ${command.keywords ?? ''} ${command.group}`.toLowerCase();
      if (!words.every((word) => haystack.includes(word))) return -1;
      if (title.startsWith(words[0])) return 3;
      return words.every((word) => title.includes(word)) ? 2 : 1;
    };
    return commands
      .map((command, index) => ({ command, score: scoreOf(command), index }))
      .filter(({ score }) => score >= 0)
      .sort(
        (a, b) =>
          Number(b.command.isEnabled ?? true) - Number(a.command.isEnabled ?? true) ||
          b.score - a.score ||
          usedTimes({ usage, command: b.command }) - usedTimes({ usage, command: a.command }) ||
          a.index - b.index,
      )
      .slice(0, MAX_RESULTS)
      .map(({ command }) => command);
  };
  if (typeof module === 'object' && module.exports) {
    module.exports = { matchCommands, bumpedUsage, MAX_RESULTS };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const ROOT_ID = 'pa-palette';
  const STYLE_ID = 'pa-palette-style';
  const IS_MAC = /Mac/.test(navigator.platform);
  const MOD = IS_MAC ? 'Cmd' : 'Ctrl';
  const PALETTE_KEY = `${MOD}+P`;
  const USAGE_KEY = 'pixel-agents-app:command-usage';

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;

  // 畫面上看得到的元素（position: fixed 的 offsetParent 是 null，所以用 getClientRects 判斷）
  const visible = (selector) => {
    const node = typeof selector === 'string' ? document.querySelector(selector) : selector;
    return node && !node.hidden && node.getClientRects().length > 0 ? node : null;
  };
  const nativeButton = (text) => [...document.querySelectorAll('button')].find((button) => button.textContent.trim() === text) ?? null;
  // 「按某顆按鈕」型的指令
  const clickOf = (selector) => ({ selector, isAvailable: () => Boolean(visible(selector)), run: () => visible(selector)?.click() });

  // 每個指令用了幾次（只在這台電腦）；讀不到、存不了就當沒有，不影響執行
  const readUsage = () => {
    try {
      const saved = JSON.parse(localStorage.getItem(USAGE_KEY) ?? '{}');
      return saved && typeof saved === 'object' ? saved : {};
    } catch {
      return {};
    }
  };
  const noteUsed = (id) => {
    try {
      localStorage.setItem(USAGE_KEY, JSON.stringify(bumpedUsage({ usage: readUsage(), id })));
    } catch {
      // 存不了只是排序不準
    }
  };
  const terminalShown = () => [...document.querySelectorAll('.xterm')].some((node) => node.getClientRects().length > 0);

  // 指令現在不能用時，告訴使用者要先做什麼（依類別）
  const NEEDS = {
    '這個 session': '先進一個 agent 的終端機',
    內建瀏覽器: '先開內建瀏覽器',
  };
  const needsOf = (command) => NEEDS[command.group] ?? '現在畫面上沒有這個入口';

  // group 只用來在清單右邊標示類別；shortcut 會出現在清單與「快捷鍵一覽」
  // 終端機正在顯示的那個，沒有就用辦公室裡選到的
  const currentAgentId = () => {
    const state = window.__pixelAgents?.getState();
    return state?.shownAgentId ?? state?.focusedAgentId ?? null;
  };

  const STATIC_COMMANDS = [
    { id: 'open-folder', group: '檔案', title: '用檔案總管打開這個 agent 的資料夾', keywords: 'explorer finder 資料夾 根目錄 開啟', isAvailable: () => currentAgentId() !== null && Boolean(window.__pixelAgentsApp?.openFolderOf), run: () => window.__pixelAgentsApp.openFolderOf(currentAgentId()) },
    { id: 'change-look', group: '外觀', title: '換造型（目前這個 agent 的小人）', keywords: 'character 角色 換角色 小人 造型 skin', isAvailable: () => currentAgentId() !== null, run: () => window.__pixelAgents.getActions()?.pickLook(currentAgentId()) },
    { id: 'shuffle-looks', group: '外觀', title: '🎲 全員隨機換裝', keywords: 'character 角色 換裝 造型 隨機 shuffle', isAvailable: () => currentAgentId() !== null, run: () => window.__pixelAgents.getActions()?.shuffleLooks() },
    { id: 'roster', group: '外觀', title: '角色名單（看全部角色、編輯）', keywords: 'character 角色 名冊 編輯 roster', isAvailable: () => Boolean(window.__pixelAgents?.getActions()), run: () => window.__pixelAgents.getActions()?.openCharacters() },
    { id: 'new-character', group: '外觀', title: '請 Claude 畫一個新角色', keywords: 'character 角色 素材 換角色 畫', isAvailable: () => Boolean(window.__paCharacterMaker), run: () => window.__paCharacterMaker.open() },
    { id: 'chat', group: '開新的', title: '新對話（不用選資料夾）', keywords: 'chat 聊天 💬', ...clickOf('#pa-avatar-chat') },
    { id: 'shell', group: '開新的', title: '開終端機（不跑 Claude）', keywords: 'shell bash powershell >_', isAvailable: () => Boolean(window.__paOpenShellMenu && visible('#pa-avatar-add')), run: () => window.__paOpenShellMenu() },
    { id: 'browser', group: '開新的', title: '打開瀏覽器視窗（開一個新分頁）', keywords: 'browser 網頁 chrome 分頁 🌐', isAvailable: () => Boolean(window.__paBrowserApi), run: () => window.__paBrowserApi.newTab().catch((error) => ui().notice({ title: '開不了瀏覽器', lines: [String(error)] })) },
    { id: 'new-window', group: '視窗', title: '開新視窗（同一批 agent）', keywords: 'window 多螢幕', shortcut: `${MOD}+Shift+N`, isAvailable: () => true, run: () => invoke('open_new_window').catch((error) => ui().notice({ title: '開不了新視窗', lines: [String(error)] })) },
    { id: 'lights', group: '視窗', title: '關燈下班／開燈（關燈前先看一眼還沒收的事）', keywords: 'light 燈 下班 關燈 開燈 睡覺 離開 commit', selector: '#pa-light-switch', isAvailable: () => Boolean(window.__pixelAgents?.getActions()?.toggleLights), run: () => window.__pixelAgents.getActions().toggleLights() },
    { id: 'inbox', group: '視窗', title: '收件匣（等你回答、全部 agent、LINE、Desktop 紀錄）', keywords: 'inbox 等待 總覽 agent 列表', ...clickOf('#pa-inbox') },
    { id: 'reload', group: '視窗', title: '重新載入視窗（Reload Window）', keywords: 'reload refresh 重新整理 重載 重新載入 畫面卡住', isAvailable: () => true, run: () => location.reload() },
    { id: 'settings', group: '視窗', title: '設定', keywords: 'settings 偏好 ⚙', isAvailable: () => Boolean(nativeButton('設定')), run: () => nativeButton('設定')?.click() },
    { id: 'appearance', group: '視窗', title: '外觀：主題與背景', keywords: 'theme 主題 背景 配色 🎨', ...clickOf('.pa-office-appearance') },
    { id: 'line', group: '視窗', title: 'LINE 遙控設定', keywords: 'line 手機 遙控', isAvailable: () => Boolean(window.__paLine?.open), run: () => window.__paLine.open() },
    { id: 'lan', group: '視窗', title: '手機連線（同一個 Wi‑Fi，掃 QR Code）', keywords: 'phone mobile 手機 區網 qr wifi', isAvailable: () => Boolean(window.__paLan?.open), run: () => window.__paLan.open() },
    { id: 'pure', group: '這個 session', title: '只看 Claude（收起檔案／Git 面板，終端機滿版）', keywords: 'pure claude ✦ 收起 關閉 close', isAvailable: () => Boolean(window.__paDock?.isOpen()), run: () => window.__paDock.close() },
    { id: 'files', group: '這個 session', title: '檔案', keywords: 'files 檔案樹 📁', ...clickOf('#pa-files-toggle') },
    { id: 'git', group: '這個 session', title: 'Git（變更、提交、分支圖）', keywords: 'git diff commit graph ⎇', ...clickOf('#pa-git-toggle') },
    { id: 'security', group: '這個 session', title: '🛡 資安檢查…（這次的改動、找 XSS、整個專案健檢）', keywords: 'security audit xss 安全 漏洞 弱點 健檢 review 🛡', isAvailable: () => terminalShown() && Boolean(window.__paSecurity?.canRun()), run: () => window.__paSecurity.pick(projectDir()) },
    { id: 'toggle-view', group: '這個 session', title: '收合／展開檢視（檔案內容、diff，終端機往上拉滿）', keywords: 'view 檢視 收合 展開 內容 diff 預覽', ...clickOf('.pa-git-viewtoggle') },
    { id: 'toggle-terminal', group: '這個 session', title: '顯示／隱藏終端機（檔案、Git 模式）', keywords: 'terminal 終端機', shortcut: 'Ctrl+`（滑鼠最後點在檔案／Git 面板或終端機時）', ...clickOf('.pa-git-btn[title^="顯示／隱藏終端機"]') },
    { id: 'session-shell', group: '這個 session', title: '在這個專案開 shell 分頁', keywords: 'shell 終端機 分頁', ...clickOf('#pa-shell-toggle') },
    { id: 'share', group: '這個 session', title: '分享目前的頁面（公開網址）', keywords: 'share 分享 公開 網址 tunnel 🔗', ...clickOf('.pa-pg-share') },
    {
      id: 'agent-images',
      group: '這個 session',
      title: '🖼 這個 agent 這一輪做的圖',
      keywords: 'image images 圖片 截圖 screenshot 縮圖 lightbox',
      isAvailable: () => (window.__paAgentImages?.countOf(app().terminalState().shownAgentId) ?? 0) > 0,
      run: () => window.__paAgentImages.open({ agentId: app().terminalState().shownAgentId }),
    },
    {
      id: 'compact',
      group: '這個 session',
      title: '🗜 壓縮這個對話（/compact）',
      keywords: 'compact 壓縮 context token 摘要',
      isAvailable: () => Boolean(window.__paCompact?.canRun(app().terminalState().shownAgentId)),
      run: () => window.__paCompact.run(app().terminalState().shownAgentId),
    },
    { id: 'ask-me', group: '這個 session', title: '請 Claude 把不確定的地方問我', keywords: 'ask me 問我 ❓', ...clickOf('#pa-ask-me') },
    { id: 'bmad-summon', group: '這個 session', title: '🎭 找 BMAD 角色一起討論（產品、UX、架構師…）', keywords: 'bmad 角色 圓桌 討論 party 產品 ux 叫 🎭', ...clickOf('#pa-bmad-ask') },
    { id: 'browser-ask', group: '這個 session', title: '請 Claude 用瀏覽器查（內建或我的 Chrome）', keywords: 'chrome browser 瀏覽器 查 網頁 搜尋 🔍', ...clickOf('#pa-browser-ask') },
    { id: 'pages-clean', group: '這個 session', title: '清理 HTML 頁面…（挑要清掉的，移到資源回收筒）', keywords: 'html 頁面 清理 刪除 clean 📄', isAvailable: () => Boolean(window.__paPages?.cleanUp), run: () => window.__paPages.cleanUp() },
    { id: 'html', group: '這個 session', title: '請 Claude 用 HTML 頁面回答', keywords: 'html 頁面 圖 📄', ...clickOf('#pa-html-ask') },
    { id: 'skills', group: '這個 session', title: '🧩 技能：列出這個資料夾能用的 skill，點了直接用（含 BMAD 角色）', keywords: 'skill 技能 bmad 角色 圓桌 🎭 🧩', isAvailable: () => terminalShown() && Boolean(app()?.dockSkills), run: () => app().dockSkills.open(app().terminalState().shownAgentId) },
    { id: 'voice', group: '這個 session', title: '語音輸入', keywords: 'voice mic 麥克風 🎤 語音', shortcut: () => {
      const key = window.__paVoice?.label();
      return key && key !== '未設定' ? `按住 ${key}` : '';
    }, ...clickOf('#pa-voice-fab') },
    { id: 'handoff', group: '這個 session', title: '傳訊息給另一個 agent（問一句、交接）…', keywords: 'handoff 交接 交給 傳給 傳訊息 message send 🤝 ➜', ...clickOf('#pa-send-pill') },
    // 開發版專用（window.__PA_DEV_REPO 只有開發版有值）：驗收完換正式版、發版
    { id: 'dev-swap', group: '開發版', title: '換成新版（編譯後替換桌面正式版，session 不中斷）', keywords: 'swap quick 換版 新版 更新 正式版', isAvailable: () => Boolean(window.__PA_DEV_REPO), run: () => invoke('dev_quick_swap').then((log) => ui().notice({ title: '開始編譯新版', lines: ['編好後會自動開新版、關舊版，過程約幾分鐘。', `紀錄：${log}`] })).catch((error) => ui().notice({ title: '換版失敗', lines: [String(error)] })) },
    { id: 'dev-release', group: '開發版', title: '發版（開一個 Claude 跑 /release）', keywords: 'release 發布 發版 打包', isAvailable: () => Boolean(window.__PA_DEV_REPO && app()?.launchChatWith), run: () => app().launchChatWith({ path: window.__PA_DEV_REPO, name: '發版', message: '/release' }).catch((error) => ui().notice({ title: '開不了發版的 Claude', lines: [String(error?.message ?? error)] })) },
    { id: 'shortcuts', group: '說明', title: '快捷鍵一覽', keywords: 'shortcut 快捷鍵 熱鍵 keyboard help', shortcut: `${PALETTE_KEY}（${MOD}+Shift+P 只看指令）`, isAvailable: () => true, run: () => showShortcuts() },
  ];

  // 不是指令、但值得知道的按鍵（只出現在快捷鍵一覽）
  const OTHER_SHORTCUTS = [
    { keys: '方向鍵', text: '辦公室裡選了人物後讓他走動（按住連續走）' },
    { keys: 'Enter', text: '辦公室裡選了人物後進他的終端機' },
    { keys: `${MOD}+V`, text: '剪貼簿只有圖片時，貼成 Claude 的圖片附件（Windows）' },
    { keys: `${MOD}+點路徑`, text: '終端機裡的檔案路徑在檔案面板打開、網址在瀏覽器打開' },
    { keys: 'Alt+放開', text: '拖檔案到終端機時改貼絕對路徑' },
    { keys: `${MOD}+Enter`, text: 'Git 提交訊息框裡直接提交' },
    { keys: `${MOD}+Z`, text: '截圖標註時復原上一筆' },
    { keys: `${MOD}+滾輪`, text: '整頁縮放' },
  ];

  const shortcutOf = (command) => (typeof command.shortcut === 'function' ? command.shortcut() : command.shortcut ?? '');

  const agentCommands = () => {
    const characters = [...(app().officeView?.()?.props.officeState.characters.values() ?? [])];
    return characters.map(({ id }) => {
      const name = app().agentNameOf?.(id) || `agent ${id}`;
      const folder = app().folderLabelOf?.(id) ?? '';
      const isExternal = app().isExternalAgent?.(id) ?? false;
      return {
        id: `agent-${id}`,
        group: 'agent',
        title: `切到 ${name}${folder ? `（${folder}）` : ''}${isExternal ? '　🔒 外部' : ''}`,
        keywords: `agent 切換 ${name} ${folder}`,
        isAvailable: () => true,
        run: () => (isExternal ? app().openExternalAgent?.(id) : app().activateAgent?.(id)),
      };
    });
  };

  const folderCommands = () =>
    (app().launchDirectories?.() ?? []).flatMap((directory) => [
      {
        id: `browse-${directory.path}`,
        group: '開新的',
        title: `瀏覽「${directory.name}」的檔案（不開 agent）`,
        keywords: `browse 瀏覽 看檔案 檔案樹 資料夾 ${directory.name} ${directory.path}`,
        isAvailable: () => Boolean(app().browseFolder),
        run: () => app().browseFolder(directory),
      },
      {
        id: `launch-${directory.path}`,
        group: '開新的',
        title: `在「${directory.name}」開 Claude`,
        keywords: `launch 開 agent 資料夾 專案 ${directory.name} ${directory.path}`,
        isAvailable: () => true,
        run: () => app().launchClaude({ directory, name: directory.name }),
      },
      ...(window.__paWorktree
        ? [{
            id: `launch-wt-${directory.path}`,
            group: '開新的',
            title: `在「${directory.name}」開 Claude（獨立分支 worktree）`,
            keywords: `worktree 分支 branch 獨立 ${directory.name}`,
            isAvailable: () => true,
            run: () => window.__paWorktree.launch({ directory }),
          }]
        : []),
    ]);

  // 能用的排前面；不能用的也留著（變灰、不能執行），搜尋時才找得到
  const allCommands = () =>
    [...STATIC_COMMANDS, ...(window.__paOfficeFun?.commands() ?? []), ...agentCommands(), ...folderCommands()]
      .map((command) => ({ ...command, isEnabled: command.isAvailable() }))
      .sort((a, b) => Number(b.isEnabled) - Number(a.isEnabled));

  // ---- 檔案：像 VS Code 的 Ctrl+P，輸入檔名或路徑就列出目前 agent 專案資料夾裡的檔案，Enter 在檔案面板打開 ----

  const SEARCH_DELAY_MS = 150;
  const projectDir = () => {
    const agentId = app().terminalState?.().shownAgentId;
    return agentId == null ? null : (app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId) ?? null);
  };
  // 輸入的可能是相對路徑、Windows 反斜線、整條絕對路徑或帶行號（a.js:12），都整理成 files_search 吃的相對路徑（用 /）
  const fileQueryOf = ({ text, dir }) => {
    const slashed = text.trim().replaceAll('\\', '/').replace(/:\d+(:\d+)?$/, '').replace(/^\.\//, '');
    const root = dir.replaceAll('\\', '/').replace(/\/+$/, '');
    return slashed.toLowerCase().startsWith(`${root.toLowerCase()}/`) ? slashed.slice(root.length + 1) : slashed;
  };
  // 像路徑或檔名（有斜線、或有副檔名）時，檔案排在指令前面，Enter 才會直接開檔案
  const isPathLike = (text) => /[\\/]/.test(text) || /\.\w+$/.test(text.trim());
  const fileCommand = ({ dir, path }) => {
    const slash = path.lastIndexOf('/');
    return {
      id: `file-${path}`,
      kind: 'file',
      group: slash < 0 ? '專案根目錄' : path.slice(0, slash),
      title: `📄 ${path.slice(slash + 1)}`,
      isEnabled: true,
      run: () => app().openInFiles(`${dir.replace(/[\\/]+$/, '')}/${path}`),
    };
  };

  const css = `
    #${ROOT_ID} { position: fixed; inset: 0; z-index: 2147483647; display: flex; justify-content: center; align-items: flex-start; padding-top: 12vh; background: #0005; }
    #${ROOT_ID}, #${ROOT_ID} * { font-family: var(--pa-font) !important; box-sizing: border-box; }
    #${ROOT_ID} .pa-pl-box {
      width: min(620px, calc(100vw - 32px)); max-height: 70vh; display: flex; flex-direction: column;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #${ROOT_ID} input {
      margin: 10px; padding: 8px 10px; font-size: var(--pa-font-size) !important; color: inherit;
      background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${ROOT_ID} input:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${ROOT_ID} ul { list-style: none; margin: 0; padding: 0 0 6px; overflow: auto; }
    #${ROOT_ID} li { display: flex; align-items: center; gap: 10px; padding: 6px 14px; cursor: pointer; font-size: var(--pa-font-size); }
    #${ROOT_ID} li[aria-selected="true"] { background: var(--color-accent, #5b4bd5); color: #fff; }
    #${ROOT_ID} li[aria-disabled="true"] { opacity: .55; cursor: default; }
    #${ROOT_ID} .pa-pl-title { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${ROOT_ID} .pa-pl-group { font-size: var(--pa-font-size-small) !important; opacity: .6; white-space: nowrap; max-width: 55%; overflow: hidden; text-overflow: ellipsis; }
    #${ROOT_ID} kbd { font-size: 12px !important; padding: 1px 6px; border: 1px solid currentColor; border-radius: 3px; opacity: .8; white-space: nowrap; }
    #${ROOT_ID} .pa-pl-empty { padding: 10px 14px 14px; opacity: .7; font-size: var(--pa-font-size-small); }
    #${ROOT_ID} table { margin: 0 14px 14px; border-collapse: collapse; font-size: var(--pa-font-size-small); }
    #${ROOT_ID} td { padding: 4px 10px 4px 0; vertical-align: top; }
    #${ROOT_ID} h3 { margin: 12px 14px 8px; font-size: var(--pa-font-size-title) !important; }
  `;
  const installStyle = () => document.getElementById(STYLE_ID) ?? document.head.append(Object.assign(document.createElement('style'), { id: STYLE_ID, textContent: css }));
  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);

  const state = { previousFocus: null };
  const close = () => {
    document.getElementById(ROOT_ID)?.remove();
    state.previousFocus?.focus?.();
    state.previousFocus = null;
  };
  const openOverlay = (box) => {
    installStyle();
    document.getElementById(ROOT_ID)?.remove();
    state.previousFocus = state.previousFocus ?? document.activeElement;
    const root = make('div', { id: ROOT_ID });
    root.addEventListener('mousedown', (event) => event.target === root && close());
    root.append(box);
    document.body.append(root);
  };

  const showShortcuts = () => {
    const rows = [
      ...STATIC_COMMANDS.filter((command) => shortcutOf(command)).map((command) => ({ keys: shortcutOf(command), text: command.title })),
      ...OTHER_SHORTCUTS,
    ];
    const table = make('table');
    rows.forEach(({ keys, text }) => {
      const tr = make('tr');
      tr.append(make('td').appendChild(make('kbd', { textContent: keys })).parentNode, make('td', { textContent: text }));
      table.append(tr);
    });
    const box = make('div', { className: 'pa-pl-box', tabIndex: -1 });
    box.setAttribute('role', 'dialog');
    box.append(make('h3', { textContent: '快捷鍵一覽' }), table);
    box.addEventListener('keydown', (event) => event.key === 'Escape' && (event.stopPropagation(), close()));
    openOverlay(box);
    box.focus();
  };

  // query 預設空白；Ctrl+Shift+P 帶 '>' 進來，跟 VS Code 一樣一開始就是「只看指令」
  const open = ({ query = '' } = {}) => {
    const commands = allCommands();
    const box = make('div', { className: 'pa-pl-box' });
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-label', '指令面板');
    const dir = projectDir();
    const input = make('input', { type: 'text', placeholder: `想做什麼？例如：錄影、分享、交接、Git、agent 名字${dir ? '，或檔名／路徑' : ''}…` });
    input.setAttribute('aria-label', '搜尋指令或檔案');
    const list = make('ul');
    list.setAttribute('role', 'listbox');
    box.append(input, list);
    // matched：符合的指令；files：符合的檔案，filesFor 是這批檔案對應的搜尋字（跟現在輸入的不同就表示還在搜）
    const view = { shown: commands, matched: commands, files: [], filesFor: '', fileError: '', selected: 0 };
    const search = { timer: null, isBusy: false, wanted: '' };
    // 開頭打 `>` 就是指令模式（跟 VS Code 一樣）：不搜檔案、只比對 `>` 後面的字
    const isCommandMode = () => input.value.trimStart().startsWith('>');
    const commandText = () => input.value.trimStart().replace(/^>/, '');
    const queryNow = () => (dir && !isCommandMode() ? fileQueryOf({ text: input.value, dir }) : '');
    const showFilesFirst = () => !isCommandMode() && isPathLike(input.value);
    const refreshShown = () => {
      view.shown = showFilesFirst() ? [...view.files, ...view.matched] : [...view.matched, ...view.files];
      view.selected = Math.min(view.selected, Math.max(0, view.shown.length - 1));
    };

    // 同時只跑一次；跑的時候輸入又變了，做完再搜最新的。面板關掉就停
    const flushSearch = async () => {
      if (search.isBusy) return;
      search.isBusy = true;
      try {
        while (search.wanted !== view.filesFor && box.isConnected) {
          const query = search.wanted;
          const outcome = await invoke('files_search', { dir, query }).then(
            (paths) => ({ paths, error: '' }),
            (error) => ({ paths: [], error: `檔案搜尋失敗：${String(error)}` }),
          );
          Object.assign(view, { files: outcome.paths.map((path) => fileCommand({ dir, path })), filesFor: query, fileError: outcome.error });
          refreshShown();
          render();
        }
      } finally {
        search.isBusy = false;
      }
    };
    const scheduleSearch = () => {
      clearTimeout(search.timer);
      const query = queryNow();
      search.wanted = query;
      if (!query) {
        Object.assign(view, { files: [], filesFor: '', fileError: '' });
        return;
      }
      search.timer = setTimeout(flushSearch, SEARCH_DELAY_MS);
    };

    const runSelected = (index) => {
      const command = view.shown[index];
      if (!command?.isEnabled) return;
      // 檔案清單還是上一個搜尋字的結果時不開，免得 Enter 開到舊的檔案
      if (command.kind === 'file' && view.filesFor !== queryNow()) return;
      close();
      // 檔案不算（每個檔一個 id，會越記越多）
      if (command.kind !== 'file') noteUsed(command.id);
      Promise.resolve()
        .then(() => command.run())
        .catch((error) => ui().notice({ title: '沒有執行成功', lines: [String(error?.message ?? error)] }));
    };
    const render = () => {
      const items = view.shown.map((command, index) => {
        const item = make('li');
        item.setAttribute('role', 'option');
        item.setAttribute('aria-selected', String(index === view.selected));
        item.setAttribute('aria-disabled', String(!command.isEnabled));
        const shortcut = shortcutOf(command);
        const group = command.isEnabled ? command.group : `${command.group}・${needsOf(command)}`;
        item.append(make('span', { className: 'pa-pl-title', textContent: command.title }), make('span', { className: 'pa-pl-group', textContent: group }), ...(shortcut ? [make('kbd', { textContent: shortcut })] : []));
        item.addEventListener('mousemove', () => {
          if (view.selected === index) return;
          view.selected = index;
          render();
        });
        item.addEventListener('click', () => runSelected(index));
        return item;
      });
      const notes = [
        ...(view.fileError ? [make('div', { className: 'pa-pl-empty', textContent: view.fileError })] : []),
        ...(items.length || view.fileError ? [] : [make('div', { className: 'pa-pl-empty', textContent: dir ? '找不到符合的指令或檔案。' : '找不到符合的指令。' })]),
      ];
      list.replaceChildren(...items, ...notes);
      list.children[view.selected]?.scrollIntoView?.({ block: 'nearest' });
    };
    input.addEventListener('input', () => {
      view.matched = matchCommands({ commands, query: commandText(), usage: readUsage() });
      view.selected = 0;
      scheduleSearch();
      refreshShown();
      render();
    });
    input.addEventListener('keydown', (event) => {
      if (event.isComposing) return;
      const moves = { ArrowDown: 1, ArrowUp: -1 };
      if (event.key in moves && view.shown.length) {
        event.preventDefault();
        view.selected = (view.selected + moves[event.key] + view.shown.length) % view.shown.length;
        return render();
      }
      if (event.key === 'Enter') return void (event.preventDefault(), runSelected(view.selected));
      if (event.key === 'Escape') return void (event.preventDefault(), event.stopPropagation(), close());
    });
    input.value = query;
    view.matched = matchCommands({ commands, query: commandText(), usage: readUsage() });
    refreshShown();
    render();
    openOverlay(box);
    input.focus();
  };

  window.__paPalette = { open, showShortcuts, matchCommands };

  // 直接按畫面上那顆按鈕也算一次（只在真的點擊時跑；面板自己代按的 click 不是 isTrusted，已經在 runSelected 算過）
  const CLICK_COMMANDS = STATIC_COMMANDS.filter(({ selector }) => typeof selector === 'string');
  document.addEventListener(
    'click',
    (event) => {
      if (!event.isTrusted) return;
      const command = CLICK_COMMANDS.find(({ selector }) => event.target.closest?.(selector));
      if (command) noteUsed(command.id);
    },
    true,
  );

  window.addEventListener(
    'keydown',
    (event) => {
      const isModifier = IS_MAC ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (!isModifier || event.altKey || event.code !== 'KeyP' || event.repeat) return;
      // 終端機裡也攔：Ctrl+P 原本的「上一筆歷史」請改用上方向鍵
      event.preventDefault();
      event.stopPropagation();
      if (document.getElementById(ROOT_ID)) return close();
      open({ query: event.shiftKey ? '>' : '' });
    },
    true,
  );
})();
