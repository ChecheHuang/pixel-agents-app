// 左側對話清單（最近、依資料夾）右鍵 →「刪除對話」：確認後把對話紀錄移到資源回收筒（見 conversations.rs）。
// 正在跑的 agent 的對話不給刪。刪完請前端馬上從清單拿掉那一列（不等 server 下一次重讀）。
// 「依資料夾」裡 💬 開頭的是「💬 新對話」的資料夾（見 chat-tools.js）：右鍵整段刪掉（資料夾和紀錄一起，見 chats.rs 的 chat_delete）。
// 一般專案資料夾右鍵：「開新 agent」「在獨立分支開」「在檔案總管顯示」「編輯標籤」（清單依標籤分組）、「重新命名」（只改清單裡顯示的名稱）、「從清單移除」（取消 pixel-agents 的登記，檔案和對話紀錄都不動，之後可以再加回來）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const ROW = '[data-testid="conversation-row"]';
  const MENU_ID = 'pa-conversation-menu';
  // 「依資料夾」每個資料夾一個 section，標題按鈕的 title 是資料夾路徑
  const FOLDER_HEAD = 'section > button[title][aria-expanded]';

  const app = () => window.__pixelAgentsApp;

  // 這一列是哪段對話：sessionId、title，跑著的 agent 會有 agentId
  const conversationOf = (row) => window.__pixelAgents?.getElementData(row)?.conversation ?? null;

  // 刪掉的對話／資料夾：告訴前端馬上從清單拿掉並重讀（frontend 的 forgottenConversations.ts）；
  // 同一個對話可能同時出現在「最近」和資料夾底下，前端會一起拿掉
  const forget = (what) => window.__pixelAgents?.forgetConversations(what);
  const folderKey = (path) => (path ?? '').replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

  const MORE_CLASS = 'pa-row-more';
  const css = `
    ${ROW}, ${FOLDER_HEAD} { position: relative; }
    .${MORE_CLASS} {
      position: absolute; right: 4px; top: 50%; transform: translateY(-50%); padding: 0 6px; line-height: 1.4;
      opacity: 0; cursor: pointer; color: var(--color-text, #fff);
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    ${ROW}:hover > .${MORE_CLASS}, ${FOLDER_HEAD}:hover > .${MORE_CLASS} { opacity: .9; }
    .${MORE_CLASS}:hover { opacity: 1 !important; background: var(--color-panel-hover, #3a3a52); }
    #${MENU_ID} {
      position: fixed; z-index: 1000; min-width: 200px; max-width: 320px; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: system-ui, sans-serif; font-size: 13px;
    }
    #${MENU_ID} .pa-menu-title {
      padding: 2px 10px 6px; color: var(--color-text-muted, #ffffff80);
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${MENU_ID} button {
      display: block; width: 100%; padding: 5px 10px; text-align: left; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0;
    }
    #${MENU_ID} button:hover { background: var(--color-panel-hover, #ffffff14); }
    #${MENU_ID} button.pa-danger { color: var(--color-status-error, #ff6b6b); }
    #${MENU_ID} .pa-menu-note { padding: 4px 10px; color: var(--color-text-muted, #ffffff80); white-space: normal; }
  `;

  const closeMenu = () => document.getElementById(MENU_ID)?.remove();

  const menuItem = ({ text, isDanger = false, onClick }) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = text;
    if (isDanger) button.className = 'pa-danger';
    button.addEventListener('click', onClick);
    return button;
  };

  const note = (text) => {
    const el = document.createElement('div');
    el.className = 'pa-menu-note';
    el.textContent = text;
    return el;
  };

  const remove = async ({ menu, conversation }) => {
    menu.replaceChildren(note('刪除中…'));
    try {
      await invoke('delete_conversation', { sessionId: conversation.sessionId });
      forget({ sessionIds: [conversation.sessionId] });
      closeMenu();
    } catch (error) {
      menu.replaceChildren(note(`刪除失敗：${window.__paUi.friendlyError(error)}`), menuItem({ text: '關閉', onClick: closeMenu }));
    }
  };

  // 第二步：確認
  const confirmDelete = ({ menu, conversation }) =>
    menu.replaceChildren(
      note('確定要刪除這個對話？紀錄檔會移到資源回收筒，刪錯了可以從那裡還原。'),
      menuItem({ text: '🗑 刪除', isDanger: true, onClick: () => remove({ menu, conversation }) }),
      menuItem({ text: '取消', onClick: closeMenu }),
    );

  const openMenu = ({ conversation, x, y }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    menu.setAttribute('role', 'menu');
    const title = document.createElement('div');
    title.className = 'pa-menu-title';
    title.textContent = conversation.title ?? '';
    const isRunning = conversation.agentId !== undefined;
    menu.append(
      title,
      isRunning
        ? note('這個對話的 agent 還在跑，先關掉 agent 才能刪除。')
        : menuItem({ text: '🗑 刪除對話…', isDanger: true, onClick: () => confirmDelete({ menu, conversation }) }),
    );
    document.body.append(menu);
    menu.style.left = `${Math.min(x, window.innerWidth - menu.offsetWidth - 8)}px`;
    menu.style.top = `${Math.min(y, window.innerHeight - menu.offsetHeight - 8)}px`;
  };

  // ---- 💬 對話資料夾 ----

  const removeChat = async ({ menu, path }) => {
    menu.replaceChildren(note('刪除中…'));
    try {
      await invoke('chat_delete', { directory: path });
      // 從 pixel-agents 的資料夾登記拿掉，清單才不會再列出來
      app().sendToServer?.({ type: 'removeDirectory', path });
      forget({ folders: [path] });
      closeMenu();
    } catch (error) {
      menu.replaceChildren(note(`刪除失敗：${window.__paUi.friendlyError(error)}`), menuItem({ text: '關閉', onClick: closeMenu }));
    }
  };

  // 這個資料夾裡有 agent 開著就不給刪（Claude 還在寫紀錄）
  const hasRunningAgent = (path) =>
    app()
      .terminalState()
      .agentIds.some((agentId) => folderKey(app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId)) === folderKey(path));

  const openChatMenu = ({ path, title, x, y }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    menu.setAttribute('role', 'menu');
    const heading = document.createElement('div');
    heading.className = 'pa-menu-title';
    heading.textContent = title;
    const confirm = () =>
      menu.replaceChildren(
        note('確定要刪除這段對話？對話資料夾和紀錄會移到資源回收筒，刪錯了可以從那裡還原。'),
        menuItem({ text: '🗑 刪除', isDanger: true, onClick: () => removeChat({ menu, path }) }),
        menuItem({ text: '取消', onClick: closeMenu }),
      );
    menu.append(
      heading,
      hasRunningAgent(path)
        ? note('這段對話的 agent 還開著，先關掉 agent 才能刪除。')
        : menuItem({ text: '🗑 刪除對話…', isDanger: true, onClick: confirm }),
    );
    document.body.append(menu);
    menu.style.left = `${Math.min(x, window.innerWidth - menu.offsetWidth - 8)}px`;
    menu.style.top = `${Math.min(y, window.innerHeight - menu.offsetHeight - 8)}px`;
  };

  // ---- 一般專案資料夾：從清單移除 ----

  const unlistFolder = (path) => {
    app().sendToServer?.({ type: 'removeDirectory', path });
    forget({ folders: [path] });
    closeMenu();
  };

  // 改專案名稱：跟卡片改 agent 名字同一個小輸入框（agent-status.js 的 openNamePopover），送 saveDirectory（agent-info.js 的 renameDirectory）
  const PROJECT_NAME_MAX_LENGTH = 40;
  const renameFolder = ({ path, title, anchor }) => {
    closeMenu();
    app().openNamePopover?.({
      anchor,
      value: title,
      placeholder: '專案名稱',
      maxLength: PROJECT_NAME_MAX_LENGTH,
      hints: [`資料夾：${path}`, 'Enter 儲存、Esc 取消；清空就恢復成資料夾原名', '只改這裡顯示的名稱，硬碟上的資料夾不會改'],
      onSave: (name) => {
        if (name.trim() === title) return;
        app()
          .renameDirectory({ path, name: name.trim() })
          .catch((error) => window.__paUi.notice({ title: '改不了專案名稱', lines: [window.__paUi.friendlyError(error)] }));
      },
    });
  };

  // 標籤：同一個小輸入框，用逗號或頓號分開；清單依標籤分組（frontend 的 folderGroups.ts）
  const TAGS_MAX_LENGTH = 100;
  const listedDirectories = () => window.__pixelAgents?.getState()?.directories ?? [];
  const parseTags = (text) => [...new Set(text.split(/[,，、]/).map((tag) => tag.trim()).filter(Boolean))];
  const editTags = ({ path, anchor }) => {
    closeMenu();
    const directories = listedDirectories();
    const value = (directories.find((directory) => folderKey(directory.path) === folderKey(path))?.tags ?? []).join('、');
    const known = [...new Set(directories.flatMap((directory) => directory.tags ?? []))];
    app().openNamePopover?.({
      anchor,
      value,
      placeholder: '例如：工作、個人',
      maxLength: TAGS_MAX_LENGTH,
      hints: [...(known.length > 0 ? [`用過的標籤：${known.join('、')}`] : []), '用逗號或頓號分開；Enter 儲存、Esc 取消；清空就是拿掉標籤'],
      onSave: (text) => {
        if (text.trim() === value) return;
        app()
          .updateDirectory({ path, changes: { tags: parseTags(text) } })
          .catch((error) => window.__paUi.notice({ title: '改不了標籤', lines: [window.__paUi.friendlyError(error)] }));
      },
    });
  };

  const revealFolder = (path) => {
    closeMenu();
    invoke('files_reveal', { dir: path, path: '' }).catch((error) => window.__paUi.notice({ title: '打不開這個資料夾', lines: [window.__paUi.friendlyError(error)] }));
  };

  const browseFolder = (path) => {
    closeMenu();
    const directory = listedDirectories().find((entry) => folderKey(entry.path) === folderKey(path));
    app().browseFolder?.(directory ?? { path, name: path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() });
  };

  // 開 agent 要用清單裡的那一筆（帶預設角色）
  const launchItems = (path) => {
    const directory = listedDirectories().find((entry) => folderKey(entry.path) === folderKey(path));
    // 已經不在硬碟上：沒有地方可以開
    if (!directory || app().isFolderMissing(path)) return [];
    const run = (launch) => () => {
      closeMenu();
      launch();
    };
    return [
      menuItem({ text: '＋ 開新 agent', onClick: run(() => app().launchClaude({ directory, name: directory.name }).catch((error) => window.__paUi.notice({ title: '開不了 agent', lines: [String(error?.message ?? error)] }))) }),
      ...(window.__paLaunchShell ? [menuItem({ text: '⌨ 在這裡開終端機', onClick: run(() => window.__paLaunchShell({ directory })) })] : []),
      ...(window.__paWorktree ? [menuItem({ text: '⎇ 在獨立分支開 Claude…', onClick: run(() => window.__paWorktree.launch({ directory })) })] : []),
    ];
  };

  const openFolderMenu = ({ path, title, x, y, anchor }) => {
    closeMenu();
    const menu = document.createElement('div');
    menu.id = MENU_ID;
    menu.setAttribute('role', 'menu');
    const heading = document.createElement('div');
    heading.className = 'pa-menu-title';
    heading.textContent = title;
    menu.append(
      heading,
      ...launchItems(path),
      ...(app().isFolderMissing(path)
        ? []
        : [
            menuItem({ text: '📖 瀏覽檔案（不開 agent）', onClick: () => browseFolder(path) }),
            menuItem({ text: '📂 在檔案總管顯示', onClick: () => revealFolder(path) }),
            menuItem({ text: '🎭 固定角色…', onClick: () => { closeMenu(); window.__pixelAgents?.getActions()?.pickFolderLook(listedDirectories().find((entry) => folderKey(entry.path) === folderKey(path))?.path ?? path); } }),
          ]),
      menuItem({ text: '🏷 編輯標籤…', onClick: () => editTags({ path, anchor }) }),
      menuItem({ text: '✏️ 重新命名…', onClick: () => renameFolder({ path, title, anchor }) }),
      // 有 agent 開著也能移除：只是不列出來，開著的 agent 照常工作（以前會擋，「＋」剛開完就移不掉）
      menuItem({ text: '從清單移除', onClick: () => unlistFolder(path) }),
      note('只是不列在這裡，資料夾裡的檔案、對話紀錄和開著的 agent 都不會動；之後可以用上面的存檔圖示加回來。'),
    );
    document.body.append(menu);
    menu.style.left = `${Math.min(x, window.innerWidth - menu.offsetWidth - 8)}px`;
    menu.style.top = `${Math.min(y, window.innerHeight - menu.offsetHeight - 8)}px`;
  };

  const onFolderMenu = (event) => {
    const head = event.target instanceof Element ? event.target.closest(FOLDER_HEAD) : null;
    if (!head) return false;
    event.preventDefault();
    // 第一個 span 是名稱；後面還有「NOW」之類的標記、時間
    const target = { path: head.title, title: head.querySelector('span')?.textContent.trim() ?? '', x: event.clientX, y: event.clientY, anchor: head };
    if (window.__paIsChatFolder?.(head.title)) openChatMenu(target);
    else openFolderMenu(target);
    return true;
  };

  const onContextMenu = (event) => {
    if (onFolderMenu(event)) return;
    const row = event.target instanceof Element ? event.target.closest(ROW) : null;
    const conversation = row && conversationOf(row);
    if (!conversation?.sessionId) return;
    event.preventDefault();
    openMenu({ conversation, x: event.clientX, y: event.clientY });
  };

  // ---- 「⋯」：滑鼠移到列上才出現，點了跟按右鍵一樣（右鍵不好發現）----
  // 滑鼠第一次移到那一列時才加（閒置時不掃 DOM）；列是 pixel-agents 的按鈕，被重畫掉就下次移過去再加
  const addMoreButton = (event) => {
    const row = event.target instanceof Element ? event.target.closest(`${ROW}, ${FOLDER_HEAD}`) : null;
    if (!row || row.querySelector(`:scope > .${MORE_CLASS}`)) return;
    const more = document.createElement('span');
    more.className = MORE_CLASS;
    more.textContent = '⋯';
    more.title = '更多動作（也可以按右鍵）';
    more.setAttribute('aria-hidden', 'true');
    row.append(more);
  };

  // capture：要比列本身的點擊（開對話、展開資料夾）早攔下來
  const onMoreClick = (event) => {
    const more = event.target instanceof Element ? event.target.closest(`.${MORE_CLASS}`) : null;
    if (!more) return;
    event.preventDefault();
    event.stopPropagation();
    const rect = more.getBoundingClientRect();
    more.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: rect.left, clientY: rect.bottom }));
  };

  const onPointerDown = (event) => {
    if (event.target instanceof Element && event.target.closest(`#${MENU_ID}`)) return;
    closeMenu();
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener('contextmenu', onContextMenu);
    document.addEventListener('pointerover', addMoreButton);
    document.addEventListener('click', onMoreClick, true);
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') closeMenu();
    });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
