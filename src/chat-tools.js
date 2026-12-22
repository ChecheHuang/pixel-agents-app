// 「💬 新對話」的後續（Rust 端見 chats.rs）：
// - 在「💬」上按右鍵、或按旁邊的「▲」：列出以前的對話，點一下接著聊；每一段旁邊可以「搬到專案」
// - 「+」的資料夾選單不列對話（對話改從 ▲ 找），免得一長串對話把真正的專案擠到下面
// - 正在看的是一段對話時，上方多一顆「📁 搬到專案」：把這段對話搬到某個專案資料夾，在那裡接著聊
// 接著聊、搬過去之後重新打開，都用 pixel-agents 自己的「繼續對話」（resumeConversation），它會在新的資料夾找到紀錄。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const CHAT_BUTTON_ID = 'pa-chat-button';
  const MENU_ID = 'pa-chat-menu';
  const MOVE_PILL_ID = 'pa-chat-move';
  const PILLS_ID = 'pa-dock-pills';
  const CHECK_MS = 700;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）
  const PILL_IDLE_MS = 3000;
  const CLOSE_WAIT_MS = 8000;
  const REOPEN_WAIT_MS = 10000;
  const MAX_FIBER_NODES = 50000;

  const app = () => window.__pixelAgentsApp;

  const css = `
    #${MENU_ID} {
      position: fixed; z-index: 1000; width: min(420px, 90vw); max-height: 60vh; overflow: auto; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #${MENU_ID}, #${MENU_ID} * { font-family: var(--pa-font) !important; font-size: var(--pa-font-size); }
    #${MENU_ID} .pa-cm-title { padding: 2px 12px 6px; font-size: 12px !important; color: var(--color-text-muted, #ffffff80); }
    #${MENU_ID} .pa-cm-row { display: flex; align-items: center; gap: 6px; padding: 2px 8px 2px 12px; }
    #${MENU_ID} .pa-cm-row:hover { background: var(--color-panel-hover, #ffffff14); }
    #${MENU_ID} button { cursor: pointer; border: 0; background: transparent; color: inherit; text-align: left; padding: 5px 4px; }
    #${MENU_ID} .pa-cm-open { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${MENU_ID} .pa-cm-when { flex: none; font-size: 12px !important; color: var(--color-text-muted, #ffffff80); }
    #${MENU_ID} .pa-cm-move { flex: none; font-size: 12px !important; opacity: .75; }
    #${MENU_ID} .pa-cm-move:hover { opacity: 1; }
    #${MENU_ID} .pa-cm-empty { padding: 6px 12px; color: var(--color-text-muted, #ffffff80); }
  `;

  // ---- pixel-agents 內部：繼續對話、關閉 agent ----

  // 從 React 根節點往下找第一個 props 符合的元件（側欄收起來時也找得到）
  const findProps = (isMatch) => {
    const root = document.getElementById('root');
    const key = root && Object.keys(root).find((name) => name.startsWith('__reactContainer$'));
    const stack = key ? [root[key]] : [];
    for (let visited = 0; stack.length && visited < MAX_FIBER_NODES; visited++) {
      const fiber = stack.pop();
      if (fiber.memoizedProps && isMatch(fiber.memoizedProps)) return fiber.memoizedProps;
      if (fiber.sibling) stack.push(fiber.sibling);
      if (fiber.child) stack.push(fiber.child);
    }
    return null;
  };
  // pixel-agents 的正式接口（自己的 fork 才有）；官方版沒有，退回從 React 內部結構找
  const extensionActions = () => window.__pixelAgents?.getActions() ?? null;
  const resume = ({ sessionId, directory }) => {
    const actions = extensionActions();
    if (actions) return actions.resume(sessionId, directory);
    const props = findProps((p) => typeof p.onResume === 'function');
    if (!props) throw new Error('找不到「繼續對話」的功能');
    props.onResume(sessionId, directory);
  };
  const closeAgent = (agentId) =>
    new Promise((resolve, reject) => {
      const close = extensionActions()?.closeAgent ?? findProps((p) => typeof p.onCloseAgent === 'function')?.onCloseAgent;
      if (!close) return reject(new Error('找不到「關閉 agent」的功能'));
      close(agentId);
      const deadline = Date.now() + CLOSE_WAIT_MS;
      const poll = () => {
        if (!app().terminalState().agentIds.includes(agentId)) return resolve();
        if (Date.now() > deadline) return reject(new Error('關不掉這段對話'));
        setTimeout(poll, 200);
      };
      poll();
    });

  // ---- 選單 ----

  const closeMenu = () => document.getElementById(MENU_ID)?.remove();
  const make = ({ tag = 'div', className = '', text = '', title = '' }) => Object.assign(document.createElement(tag), { className, textContent: text, title });
  const button = ({ className, text, title = '', onClick }) => {
    const node = make({ tag: 'button', className, text, title });
    node.type = 'button';
    node.addEventListener('click', onClick);
    return node;
  };
  const openMenu = ({ anchor, children }) => {
    closeMenu();
    const menu = make({});
    menu.id = MENU_ID;
    menu.append(...children);
    document.body.append(menu);
    const rect = anchor.getBoundingClientRect();
    const left = Math.max(4, Math.min(rect.left, window.innerWidth - menu.offsetWidth - 4));
    const below = rect.bottom + 4 + menu.offsetHeight <= window.innerHeight;
    Object.assign(menu.style, { left: `${left}px`, top: below ? `${rect.bottom + 4}px` : `${Math.max(4, rect.top - menu.offsetHeight - 4)}px` });
  };

  const whenOf = (ms) => {
    const minutes = Math.round((Date.now() - ms) / 60000);
    if (minutes < 60) return `${Math.max(1, minutes)} 分鐘前`;
    const hours = Math.round(minutes / 60);
    return hours < 24 ? `${hours} 小時前` : new Date(ms).toLocaleDateString();
  };

  // 選要搬到哪個專案：「+」清單裡的資料夾，或瀏覽其他資料夾
  const chooseProject = ({ anchor, onChoose }) => {
    const folders = app().launchDirectories?.() ?? [];
    openMenu({
      anchor,
      children: [
        make({ className: 'pa-cm-title', text: '搬到哪個專案？（之後在那個專案接著聊）' }),
        ...folders.map((folder) => {
          const row = make({ className: 'pa-cm-row' });
          row.append(button({ className: 'pa-cm-open', text: folder.name, title: folder.path, onClick: () => onChoose(folder.path) }));
          return row;
        }),
        (() => {
          const row = make({ className: 'pa-cm-row' });
          row.append(
            button({
              className: 'pa-cm-open',
              text: '📂 瀏覽其他資料夾…',
              onClick: async () => {
                const path = await app().pickFolder?.();
                if (path) onChoose(path);
              },
            }),
          );
          return row;
        })(),
      ],
    });
  };

  // 彈窗用共用元件（ui-kit.js）
  const confirmDialog = ({ title, lines, warning, okText }) => window.__paUi.confirm({ title, lines, warning, okText });
  const noticeDialog = ({ title, lines }) => window.__paUi.notice({ title, lines });

  // Claude Code 存紀錄的資料夾名稱（跟 chats.rs 的 encode 一樣）：英文字母與數字以外都換成 -。
  // 所以只差在中文字的資料夾（桌面的「雪板」「爽文」）會對到同一份紀錄
  const transcriptKeyOf = (path) => path.replace(/[\\/]+$/, '').replace(/[^A-Za-z0-9]/g, '-').toLowerCase();
  const samePath = ({ a, b }) => a.replace(/[\\/]+$/, '').replaceAll('\\', '/').toLowerCase() === b.replace(/[\\/]+$/, '').replaceAll('\\', '/').toLowerCase();
  // 清單裡跟 to 對到同一份紀錄的其他資料夾名稱
  const collidingNames = ({ to, folders }) =>
    folders.filter((folder) => transcriptKeyOf(folder.path) === transcriptKeyOf(to) && !samePath({ a: folder.path, b: to })).map((folder) => folder.name);

  // 等 pixel-agents 開出新的 agent；它拒絕「繼續對話」時不會回報，只能看有沒有多出來
  const waitForNewAgent = (before) =>
    new Promise((resolve) => {
      const deadline = Date.now() + REOPEN_WAIT_MS;
      const poll = () => {
        if (app().terminalState().agentIds.some((agentId) => !before.has(agentId))) return resolve(true);
        if (Date.now() > deadline) return resolve(false);
        setTimeout(poll, 200);
      };
      poll();
    });

  // 搬一段對話：開著的先關掉（同一段對話不能同時開兩個），搬紀錄，資料夾加進清單，再在專案裡打開
  const moveChat = async ({ sessionId, from, to, agentId = null }) => {
    closeMenu();
    const folderName = app().folderNameOf?.(to) ?? to;
    const collisions = collidingNames({ to, folders: app().launchDirectories?.() ?? [] });
    // 選好資料夾就直接搬、直接接著聊，不再多問一次。只有資料夾名稱會撞到別的資料夾的紀錄時才停下來確認（搬了會混在一起）
    if (collisions.length) {
      const isConfirmed = await confirmDialog({
        title: `把這段對話搬到「${folderName}」？`,
        lines: ['之後它就屬於那個專案，不會再出現在「以前的對話」裡。'],
        warning: `「${folderName}」跟清單裡的「${collisions.join('」「')}」在 Claude Code 會存進同一個紀錄資料夾（名稱只差在中文字時會撞在一起）：對話清單會混在一起，Claude 上方的標頭也可能顯示成別的資料夾。資料夾名稱加上英文或數字（例如「${folderName}-1」）就不會撞。`,
        okText: '搬過去',
      });
      if (!isConfirmed) return;
    }
    try {
      if (agentId != null) await closeAgent(agentId);
      await invoke('chat_move', { sessionId, from, to });
    } catch (error) {
      return noticeDialog({ title: '搬不過去', lines: [String(error.message ?? error)] });
    }
    // 不在清單裡的資料夾（從「瀏覽其他資料夾」選的）加進去，之後才看得到它的對話；加不進去也照樣打開
    await window.__paEnsureDirectoryListed?.({ path: to });
    const before = new Set(app().terminalState().agentIds);
    try {
      resume({ sessionId, directory: to });
    } catch (error) {
      return noticeDialog({ title: `紀錄已經搬到「${folderName}」，但打不開`, lines: [String(error.message ?? error)] });
    }
    if (!(await waitForNewAgent(before))) noticeDialog({ title: `紀錄已經搬到「${folderName}」，但沒有自動打開`, lines: [`請從「${folderName}」的以前的對話裡打開它。`] });
  };

  const showRecent = async (anchor) => {
    const chats = await invoke('chat_list').catch(() => []);
    const open = new Set(app().terminalState().agentIds.map((agentId) => app().sessionOf?.(agentId)).filter(Boolean));
    const rows = chats.map((chat) => {
      const row = make({ className: 'pa-cm-row' });
      const isOpen = open.has(chat.sessionId);
      row.append(
        button({
          className: 'pa-cm-open',
          text: `${isOpen ? '● ' : ''}${chat.title || '（沒有標題）'}`,
          title: isOpen ? '這段對話已經開著了' : '接著聊這段對話',
          onClick: () => {
            closeMenu();
            if (!isOpen) resume({ sessionId: chat.sessionId, directory: chat.directory });
          },
        }),
        make({ className: 'pa-cm-when', text: whenOf(chat.updatedAt) }),
        button({
          className: 'pa-cm-move',
          text: '📁 搬到專案',
          onClick: () => chooseProject({ anchor, onChoose: (to) => moveChat({ sessionId: chat.sessionId, from: chat.directory, to }) }),
        }),
      );
      return row;
    });
    openMenu({
      anchor,
      children: [make({ className: 'pa-cm-title', text: '以前的對話（點一下接著聊）' }), ...(rows.length ? rows : [make({ className: 'pa-cm-empty', text: '還沒有聊過的對話。' })])],
    });
  };

  // ---- 「📁 搬到專案」：正在看一段對話時出現在上方那排按鈕裡 ----

  const chatsRootOf = (path) => /[\\/]pixel-agents-app[\\/]chats[\\/][^\\/]+$/.test(path ?? '');
  const placeMovePill = () => {
    const pills = document.getElementById(PILLS_ID);
    if (!pills) return;
    const agentId = app().terminalState().shownAgentId;
    const directory = agentId == null ? null : app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId);
    let pill = document.getElementById(MOVE_PILL_ID);
    if (!chatsRootOf(directory)) {
      if (pill) pill.style.display = 'none';
      return;
    }
    if (!pill) {
      pill = make({ tag: 'button', text: '📁 搬到專案', title: '把這段對話搬到某個專案資料夾，在那裡接著聊' });
      pill.id = MOVE_PILL_ID;
      pill.type = 'button';
      pill.addEventListener('click', async () => {
        const shownId = app().terminalState().shownAgentId;
        const from = app().launchedDirectoryOf?.(shownId) ?? app().directoryOf?.(shownId);
        // pixel-agents 不一定已經告訴我們這個 agent 的 sessionId：對不到就用這個對話資料夾裡最新的那段紀錄（一個對話資料夾只會有一段）
        const fromList = async () => (await invoke('chat_list').catch(() => [])).find((chat) => chat.directory === from)?.sessionId ?? null;
        const sessionId = app().sessionOf?.(shownId) ?? (await fromList());
        if (!sessionId) return noticeDialog({ title: '還沒有紀錄可以搬', lines: ['先跟 Claude 聊一句，這段對話才有紀錄可以搬。'] });
        chooseProject({ anchor: pill, onChoose: (to) => moveChat({ sessionId, from, to, agentId: shownId }) });
      });
    }
    if (pill.parentElement !== pills) pills.append(pill);
    pill.style.display = '';
  };

  // ---- 把最近聊過的對話登記成資料夾：這樣左側的「最近」清單也看得到 ----
  // 左側清單是 pixel-agents 的 server 讀「登記過的資料夾」，💬 新對話每段都是獨立資料夾，不登記就不會出現。
  // 只登記最近 MAX_LISTED_CHATS 段，更舊的從登記移除（紀錄還在，右鍵 💬 的清單找得到），清單才不會越積越長。

  const MAX_LISTED_CHATS = 20;
  const SYNC_MS = 180000;
  const normalizeDir = (path) => (path ?? '').replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
  const lastSegment = (path) => normalizeDir(path).split('/').pop();
  const sync = { isRunning: false };

  const syncChatFolders = async () => {
    // pixel-agents 還沒準備好（沒有清單、沒有登記功能）就等下一次
    if (sync.isRunning || !app()?.launchDirectories || !window.__paEnsureDirectoryListed) return;
    sync.isRunning = true;
    try {
      // 讀不到就整輪跳過：不能把失敗當成「沒有任何對話」，不然下面會把所有對話資料夾從清單移除
      const chats = await invoke('chat_list').catch(() => null);
      if (!chats) return;
      const wanted = chats.slice(0, MAX_LISTED_CHATS);
      const wantedKeys = new Set(wanted.map((chat) => normalizeDir(chat.directory)));
      const listed = app().launchDirectories();
      listed.filter((folder) => chatsRootOf(folder.path) && !wantedKeys.has(normalizeDir(folder.path))).forEach((folder) => app().sendToServer({ type: 'removeDirectory', path: folder.path }));
      const listedKeys = new Set(listed.map((folder) => normalizeDir(folder.path)));
      const usedNames = new Set(listed.map((folder) => folder.name));
      // 一個一個登記：server 名稱重複會拒絕，等上一個回覆再送下一個
      for (const chat of wanted.filter((chat) => !listedKeys.has(normalizeDir(chat.directory)))) {
        const base = `💬 ${chat.title || lastSegment(chat.directory)}`;
        const name = usedNames.has(base) ? `${base}（${lastSegment(chat.directory)}）` : base;
        usedNames.add(name);
        await window.__paEnsureDirectoryListed({ path: chat.directory, name });
      }
    } finally {
      sync.isRunning = false;
    }
  };

  // ---- 「+」的資料夾選單藏起對話 ----
  // 對話為了出現在左側「最近」而登記成資料夾（上面的 syncChatFolders），pixel-agents 的「+」選單也會把它們列出來。
  // 選單是 pixel-agents 的元件，這裡只把對話那幾列藏起來（用路徑認：對話資料夾都在 chats 底下）；登記照舊，左側「最近」不受影響
  const hideChatRows = () => {
    document.querySelectorAll('[data-testid="directory-row"]').forEach((row) => {
      const isChat = chatsRootOf(row.querySelector('span[title]')?.getAttribute('title'));
      if (isChat && row.style.display !== 'none') row.style.display = 'none';
    });
  };

  // ---- 左側「依資料夾」：💬 對話收成一組，排在專案後面 ----
  // 清單是 pixel-agents 的 React 元件，不能搬它的節點：容器改成 flex 直排，用 order 把對話排到專案後面，
  // 再插一列自己的「💬 對話（N）」當開關，收起來時用 CSS 藏掉那些 section
  const GROUP_ID = 'pa-chat-group';
  const GROUP_ATTR = 'data-pa-chat-group';
  const COLLAPSED_ATTR = 'data-pa-chats-collapsed';
  const SECTION_ATTR = 'data-pa-chat-section';
  const COLLAPSED_KEY = 'pa-chats-collapsed';
  const FOLDER_HEAD = 'section > button[title][aria-expanded]';
  const groupCss = `
    [${GROUP_ATTR}] { display: flex !important; flex-direction: column; }
    [${GROUP_ATTR}] > * { flex-shrink: 0; }
    [${GROUP_ATTR}] > #${GROUP_ID} { order: 1; }
    [${GROUP_ATTR}] > [${SECTION_ATTR}] { order: 2; margin-left: 18px; }
    [${COLLAPSED_ATTR}] > [${SECTION_ATTR}] { display: none !important; }
    #${GROUP_ID} button { width: 100%; }
  `;
  const isCollapsed = () => {
    try {
      return localStorage.getItem(COLLAPSED_KEY) !== '0';
    } catch {
      return true;
    }
  };

  const groupChatFolders = () => {
    const heads = [...document.querySelectorAll(FOLDER_HEAD)];
    const chatHeads = heads.filter((head) => chatsRootOf(head.title));
    const header = document.getElementById(GROUP_ID);
    if (chatHeads.length === 0) return header?.remove();
    const box = chatHeads[0].parentElement.parentElement;
    if (!box.hasAttribute(GROUP_ATTR)) box.setAttribute(GROUP_ATTR, '');
    if (box.hasAttribute(COLLAPSED_ATTR) !== isCollapsed()) box.toggleAttribute(COLLAPSED_ATTR, isCollapsed());
    chatHeads.forEach((head) => head.parentElement.hasAttribute(SECTION_ATTR) || head.parentElement.setAttribute(SECTION_ATTR, ''));
    // 跟專案資料夾的標題列長得一樣：抄它的 class（沒有專案就用對話的）
    const sample = heads.find((head) => !chatsRootOf(head.title)) ?? chatHeads[0];
    const group = header ?? Object.assign(document.createElement('section'), { id: GROUP_ID });
    if (group.parentElement !== box) {
      group.className = sample.parentElement.className;
      const button = document.createElement('button');
      button.type = 'button';
      button.addEventListener('click', () => {
        localStorage.setItem(COLLAPSED_KEY, isCollapsed() ? '0' : '1');
        groupChatFolders();
      });
      group.replaceChildren(button);
      box.append(group);
    }
    const button = group.firstElementChild;
    if (button.className !== sample.className) button.className = sample.className;
    const text = `${isCollapsed() ? '▸' : '▾'} 💬 對話（${chatHeads.length}）`;
    if (button.textContent !== text) button.textContent = text;
    button.setAttribute('aria-expanded', String(!isCollapsed()));
    // title 放在 section 上：按鈕帶 title 會被當成資料夾標題（FOLDER_HEAD），右鍵選單會把它當資料夾
    group.title = isCollapsed() ? '展開「💬 新對話」開過的對話' : '收起對話';
  };

  const start = () => {
    // 給 shell-terminal.js 的「▲」按鈕：打開以前的對話清單
    window.__paChatHistory = showRecent;
    // 給 shell-terminal.js 頭像欄的「+」：資料夾選單不列對話資料夾
    window.__paIsChatFolder = chatsRootOf;
    // 給 session-restore.js：重開工坊時接回上次開著的對話
    window.__paResumeConversation = resume;
    // 選單打開時（還有開啟動畫期間）DOM 會一直變：回呼用 requestAnimationFrame 合併成一次
    let isHideScheduled = false;
    new MutationObserver(() => {
      if (isHideScheduled) return;
      isHideScheduled = true;
      requestAnimationFrame(() => {
        isHideScheduled = false;
        hideChatRows();
        groupChatFolders();
      });
    }).observe(document.documentElement, { childList: true, subtree: true });
    // 給其他腳本（外部 agent、卡片）關掉 agent
    app().closeAgent = closeAgent;
    document.head.append(Object.assign(document.createElement('style'), { textContent: `${css}\n${groupCss}\n    #${MOVE_PILL_ID} { height: 26px; padding: 0 10px; cursor: pointer; font: 13px system-ui, sans-serif; color: var(--color-text, #ffffffe6); opacity: .85; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }\n    #${MOVE_PILL_ID}:hover { opacity: 1; background: var(--color-panel-hover, #3a3a52); }` }));
    // 「💬」按右鍵：以前的對話
    document.addEventListener(
      'contextmenu',
      (event) => {
        const chatButton = event.target instanceof Element ? event.target.closest(`#${CHAT_BUTTON_ID}`) : null;
        if (!chatButton) return;
        event.preventDefault();
        showRecent(chatButton);
      },
      true,
    );
    document.addEventListener('pointerdown', (event) => {
      if (event.target instanceof Element && !event.target.closest(`#${MENU_ID}`)) closeMenu();
    }, true);
    document.addEventListener('keydown', (event) => event.key === 'Escape' && closeMenu());
    window.__paOnUiChange({ task: placeMovePill, pollMs: CHECK_MS, idleMs: PILL_IDLE_MS });
    // 視窗看不到時不跑；查的是磁碟上的對話紀錄，不必太頻繁
    window.__paEvery(() => syncChatFolders().catch((error) => console.warn('登記最近對話失敗', error)), SYNC_MS);
    setTimeout(() => syncChatFolders().catch((error) => console.warn('登記最近對話失敗', error)), 8000);
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
