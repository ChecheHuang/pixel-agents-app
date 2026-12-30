// 「開終端機」：在左下「+」旁邊多一顆「>_」，選資料夾後開一個普通 shell（Windows 是 Git Bash，沒有才用 PowerShell；
// Mac 是使用者的登入 shell），不跑 Claude，可以打 git、npm。
// pixel-agents 只會在 PTY 裡跑 `claude`：先呼叫 arm_shell_launch 留下一次性記號，再走官方的啟動流程，
// 由 claude shim 讀到記號改開 shell（見 main.rs、src/bin/claude-shim.rs）。開出來的仍算一個 agent，終端機、背景都照常可用，
// 辦公室裡也會有一個人物，自動取名「終端機」方便分辨。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 頭像欄最後一張卡片下面的「+」：在最近用的資料夾開 agent 或終端機
  const AVATAR_ADD_ID = 'pa-avatar-add';
  // 「+」下面的「💬」：一按就開新對話（不用打開選單再選）
  const AVATAR_CHAT_ID = 'pa-avatar-chat';
  const CHAT_NAME = '對話';
  const POPOVER_ID = 'pa-shell-popover';
  // 「+」的 title 會被 zh-tw.js 翻成中文，兩種都要認
  const SHELL_NAME = '終端機';
  // 等新的 agent 出現再取名；跟 shim 的記號有效時間一樣長
  const NAME_WAIT_MS = 15000;
  const NAME_POLL_MS = 300;

  const app = () => window.__pixelAgentsApp;

  // directories（資料夾清單）與 onLaunch（前端的啟動流程，會自動打開終端機）；app 還沒 render 完前拿不到，就回 null
  const toolbarProps = () => {
    const directories = window.__pixelAgents?.getState()?.directories;
    const onLaunch = window.__pixelAgents?.getActions()?.launch;
    return directories && onLaunch ? { directories, onLaunch } : null;
  };

  const css = `
    #${AVATAR_ADD_ID}, #${AVATAR_CHAT_ID} {
      flex: none; width: 68px; height: 48px; margin: 4px 0 8px; padding: 0; box-sizing: border-box; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 3px;
      cursor: pointer; user-select: none; pointer-events: auto; font: inherit; font-size: 22px; line-height: 1;
      border: 2px dashed var(--color-border, #4a4a6a); background: transparent; color: var(--color-text-muted, #ffffffb3);
    }
    #${AVATAR_ADD_ID}:hover, #${AVATAR_ADD_ID}[aria-expanded="true"], #${AVATAR_CHAT_ID}:hover { background: var(--color-panel-hover, #3a3a52); color: var(--color-text, #ffffffe6); }
    #${AVATAR_ADD_ID} small, #${AVATAR_CHAT_ID} small { font-family: var(--pa-font); font-size: 12px; line-height: 1; }
    /* 「+」跟「💬」上下緊貼成一組 */
    #${AVATAR_ADD_ID} { margin-bottom: 4px; }
    #${AVATAR_CHAT_ID} { margin-top: 0; font-size: 18px; }
    #${AVATAR_CHAT_ID}[aria-busy="true"] { opacity: .5; cursor: progress; }
    #${POPOVER_ID} {
      position: fixed; z-index: 1000; min-width: 220px; max-width: 400px; max-height: calc(100vh - 16px); overflow-y: auto; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size, 16px); display: flex; flex-direction: column;
    }
    /* 字型跟指令面板、對話清單一樣用 --pa-font（好讀的系統字型），不用像素字型 */
    #${POPOVER_ID}, #${POPOVER_ID} * { font-family: var(--pa-font) !important; }
    #${POPOVER_ID} .pa-shell-looks { display: flex; flex-wrap: wrap; gap: 4px; max-width: 300px; padding: 2px 10px 8px; }
    #${POPOVER_ID} .pa-shell-looks button { min-width: 40px; height: 40px; padding: 2px; cursor: pointer; background: transparent; color: inherit; border: 2px solid transparent; font: 12px var(--pa-font); }
    #${POPOVER_ID} .pa-shell-looks button[aria-pressed="true"] { border-color: var(--color-accent-bright, #8b7bff); background: var(--color-panel-hover, #3a3a52); }
    #${POPOVER_ID} .pa-shell-looks canvas { width: 32px; height: 32px; image-rendering: pixelated; }
    #${POPOVER_ID} .pa-shell-title { color: var(--color-text-muted, #ffffff80); font-size: var(--pa-font-size-small, 13px); padding: 2px 10px 6px; }
    #${POPOVER_ID} .pa-shell-item {
      display: block; width: 100%; padding: 7px 12px; box-sizing: border-box; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0; text-align: left;
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${POPOVER_ID} .pa-shell-item:hover { background: var(--color-panel-hover, #ffffff14); }
    /* 資料夾那一列：左邊名稱，右邊上次開 agent 是多久以前 */
    #${POPOVER_ID} .pa-shell-folder { display: flex; align-items: baseline; justify-content: space-between; gap: 16px; }
    #${POPOVER_ID} .pa-shell-folder small { flex: none; color: var(--color-text-muted, #ffffff80); }
    /* 可以開獨立分支的資料夾：右邊多一顆按鈕，跟資料夾本身是兩個動作 */
    #${POPOVER_ID} .pa-shell-row { display: flex; align-items: center; }
    #${POPOVER_ID} .pa-shell-row > .pa-shell-item { flex: 1; min-width: 0; }
    #${POPOVER_ID} .pa-shell-folder > span { overflow: hidden; text-overflow: ellipsis; }
    #${POPOVER_ID} .pa-shell-branch {
      flex: none; margin: 0 8px 0 0; padding: 2px 8px; cursor: pointer; font: inherit; font-size: var(--pa-font-size-small, 13px);
      background: transparent; color: var(--color-text-muted, #ffffffb3); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${POPOVER_ID} .pa-shell-branch:hover, #${POPOVER_ID} .pa-shell-branch:focus-visible { background: var(--color-accent, #5b4bd5); color: #fff; }
    /* 每一組的第一項上面畫分隔線：最近的資料夾／所有資料夾／其他動作 */
    #${POPOVER_ID} .pa-shell-group-start { border-top: 1px solid var(--color-border, #4a4a6a); margin-top: 4px; padding-top: 6px; }
    #${POPOVER_ID} .pa-shell-error { color: var(--color-status-error, #ff6b6b); font-size: 12px; padding: 4px 10px; }
  `;

  const closePopover = () => {
    document.getElementById(POPOVER_ID)?.remove();
    document.getElementById(AVATAR_ADD_ID)?.setAttribute('aria-expanded', 'false');
  };

  // 新開的 agent 出現後取名；等不到（啟動失敗）就算了
  const nameNewAgent = ({ before, name }) => {
    const deadline = Date.now() + NAME_WAIT_MS;
    const poll = () => {
      const agentId = app().terminalState().agentIds.find((id) => !before.has(id));
      if (agentId != null) return app().setAgentName?.({ agentId, name });
      if (Date.now() < deadline) setTimeout(poll, NAME_POLL_MS);
    };
    poll();
  };

  // 走官方啟動流程開一個不跑 Claude 的角色；kind 給 arm_shell_launch（沒給是 shell，'browser' 是內建瀏覽器）。
  // directory 沒給就用小程式資料夾。失敗會 throw，由呼叫端顯示
  const launchSpecial = async ({ kind, name, directory }) => {
    const props = toolbarProps();
    if (!props) throw new Error('找不到啟動按鈕');
    const appDir = await invoke('arm_shell_launch', { kind });
    nameNewAgent({ before: new Set(app().terminalState().agentIds), name });
    props.onLaunch(directory ?? { name, path: appDir });
  };
  app().launchSpecial = launchSpecial;

  // agent 開不起來，或一啟動就結束（server 的 agentLaunchFailed）：角色會直接消失，要說出原因。
  // 正在等新 agent 的 launchClaude 先認領，由它的呼叫端顯示；沒人認領的（接續對話、已經出現過才結束）在這裡顯示
  const LAUNCH_FAILED_MESSAGE = 'agentLaunchFailed';
  const pendingLaunches = new Set();
  const onLaunchFailed = ({ agentId = null, reason, output = [] }) => {
    const text = [reason, ...output].join('\n');
    const pending = [...pendingLaunches].find(({ before }) => agentId == null || !before.has(agentId));
    if (pending) return pending.fail(text);
    window.__paUi.notice({ title: '開不了 agent', lines: [text] });
  };
  app().onServerMessage((message) => {
    if (message.type === LAUNCH_FAILED_MESSAGE) onLaunchFailed(message);
  });

  // 開一個普通的 Claude agent（走官方啟動流程），等它出現後取名，回傳它的 agentId。給 BMAD 角色啟動器用
  // 這支程式開出來的 Claude 在哪個資料夾（不在「+」清單裡的資料夾，pixel-agents 那邊查不到）
  const launchedDirectories = new Map();
  app().launchedDirectoryOf = (agentId) => launchedDirectories.get(agentId) ?? null;
  const launchClaude = ({ directory, name, palette }) =>
    new Promise((resolve, reject) => {
      const props = toolbarProps();
      if (!props) return reject(new Error('找不到啟動按鈕'));
      const before = new Set(app().terminalState().agentIds);
      const refusal = { reason: null };
      const stopListening = app().onServerMessage((message) => {
        if (message.type === 'directoryRejected' && message.path === directory.path) refusal.reason = message.reason;
      });
      const pending = { before, fail: (reason) => (refusal.reason = reason) };
      const stopWaiting = () => {
        stopListening();
        pendingLaunches.delete(pending);
      };
      pendingLaunches.add(pending);
      props.onLaunch(directory, palette);
      const deadline = Date.now() + NAME_WAIT_MS;
      const poll = () => {
        // 先看失敗：一啟動就結束的 agent 可能還在清單上
        if (refusal.reason) {
          stopWaiting();
          return reject(new Error(refusal.reason));
        }
        const agentId = app().terminalState().agentIds.find((id) => !before.has(id));
        if (agentId != null) {
          app().setAgentName?.({ agentId, name: app().reserveAgentName?.(name) ?? name });
          launchedDirectories.set(agentId, directory.path);
          stopWaiting();
          return resolve(agentId);
        }
        if (Date.now() > deadline) {
          stopWaiting();
          return reject(new Error('等不到新的 agent 出現'));
        }
        setTimeout(poll, NAME_POLL_MS);
      };
      poll();
    });
  app().launchClaude = launchClaude;
  app().launchDirectories = () => toolbarProps()?.directories ?? [];

  const launchShell = async ({ directory, popover }) => {
    try {
      // 已經有「終端機」就接著編號：終端機 2、終端機 3…
      await launchSpecial({ name: app().reserveAgentName?.(SHELL_NAME) ?? SHELL_NAME, directory });
    } catch (error) {
      // 從資料夾面板的右鍵選單開的沒有這個選單可以寫
      if (!popover) return window.__paUi.notice({ title: '開不了終端機', lines: [String(error?.message ?? error)] });
      const message = document.createElement('div');
      message.className = 'pa-shell-error';
      message.textContent = `無法開終端機：${error}`;
      popover.append(message);
      return;
    }
    closePopover();
  };

  // 選好資料夾就開一個 Claude agent：選單馬上關起來（不必等新 agent 出現），要再開就再按一次「+」。失敗才跳說明
  // 「+」選單最上面挑的小人；沒挑是 undefined（自動分配），每次打開選單都回到自動
  const chosen = { palette: undefined };
  const launchAgent = ({ directory }) => {
    closePopover();
    launchClaude({ directory, name: nameOf(directory), palette: chosen.palette }).catch((error) => window.__paUi.notice({ title: '開不了 agent', lines: [String(error?.message ?? error)] }));
  };

  // ---- 資料夾名稱：跟左邊「依資料夾」同一個名字（pixel-agents 存的資料夾名稱，改名走 agent-info.js 的 renameDirectory） ----
  // 以前「+」選單右鍵改的是另一份只存在這裡的別名，兩邊會對不起來；舊別名在啟動時搬成資料夾名稱，搬成功就刪掉
  const LEGACY_ALIASES_KEY = 'pa-folder-aliases';
  const MIGRATE_RETRY_MS = 2000;
  const MIGRATE_MAX_TRIES = 30;
  const readLegacyAliases = () => {
    try {
      return JSON.parse(localStorage.getItem(LEGACY_ALIASES_KEY) ?? '{}');
    } catch {
      return {};
    }
  };
  // 還沒搬完前先照舊顯示別名，免得名字跳來跳去
  const nameOf = (directory) => readLegacyAliases()[directory.path] ?? directory.name;
  const migrateLegacyAliases = async (tries = 0) => {
    const aliases = readLegacyAliases();
    if (!Object.keys(aliases).length) return localStorage.removeItem(LEGACY_ALIASES_KEY);
    const directories = toolbarProps()?.directories;
    if (!directories || !app().renameDirectory) {
      if (tries < MIGRATE_MAX_TRIES) setTimeout(() => migrateLegacyAliases(tries + 1), MIGRATE_RETRY_MS);
      return;
    }
    // 依序改（server 一次處理一筆存檔比較穩）；資料夾已經不在清單裡的別名直接丟掉
    const remaining = await Object.entries(aliases).reduce(async (pending, [path, alias]) => {
      const rest = await pending;
      if (!directories.some((directory) => directory.path === path)) return rest;
      try {
        await app().renameDirectory({ path, name: alias });
        return rest;
      } catch (error) {
        console.warn('[pa] 搬舊的資料夾別名失敗', path, error);
        return { ...rest, [path]: alias };
      }
    }, Promise.resolve({}));
    if (Object.keys(remaining).length) localStorage.setItem(LEGACY_ALIASES_KEY, JSON.stringify(remaining));
    else localStorage.removeItem(LEGACY_ALIASES_KEY);
  };

  const EDGE_PX = 8;
  const POPOVER_GAP_PX = 6;
  // 這個選單只負責「快開」：列最近開過 agent 的幾個資料夾。新增、改名、分組、移除都在左邊的資料夾面板（frontend 的 ConversationList.tsx）
  const QUICK_FOLDER_COUNT = 5;
  const MINUTE_MS = 60000;
  const HOUR_MS = 60 * MINUTE_MS;
  const DAY_MS = 24 * HOUR_MS;
  const agoText = ({ at, now }) => {
    if (!at) return '';
    const ago = now - at;
    if (ago < MINUTE_MS) return '剛剛';
    if (ago < HOUR_MS) return `${Math.floor(ago / MINUTE_MS)} 分前`;
    return ago < DAY_MS ? `${Math.floor(ago / HOUR_MS)} 小時前` : `${Math.floor(ago / DAY_MS)} 天前`;
  };
  const quickFolders = (directories) => [...directories].sort((a, b) => app().folderUsedAt(b) - app().folderUsedAt(a)).slice(0, QUICK_FOLDER_COUNT);
  // 哪些資料夾是 git 專案要問 Rust（只看檔案，幾毫秒），選單先出來再補上按鈕
  const addBranchButtons = async ({ rows, directories, branch }) => {
    const available = await invoke('worktree_available', { dirs: directories.map(({ path }) => path) }).catch(() => []);
    rows.forEach((row, index) => {
      if (!available[index]) return;
      const button = Object.assign(document.createElement('button'), {
        type: 'button',
        className: 'pa-shell-branch',
        textContent: '獨立分支',
        title: '在自己的分支與資料夾開 Claude（git worktree），不會跟其他 agent 互相蓋掉；做完再合併回來',
      });
      button.setAttribute('role', 'menuitem');
      button.setAttribute('aria-label', `在「${nameOf(directories[index])}」開獨立分支`);
      button.addEventListener('click', () => {
        closePopover();
        branch({ directory: { ...directories[index], name: nameOf(directories[index]) } });
      });
      row.append(button);
    });
  };
  // 資料夾選單。anchor：按鈕；placement：'above' 開在按鈕上方（工具列在畫面底部）、'beside' 開在按鈕右邊（頭像欄在畫面左邊）；
  // launch：選好資料夾後做什麼；branch：給了的話，能開獨立分支的資料夾右邊多一顆「獨立分支」，按了做什麼；isListed：哪些資料夾要列出來；extras：排在最下面的其他動作（{ text, title, onClick }）。
  // 其他資料夾從「所有資料夾」去左邊的面板找
  // 一排小人：第一顆「自動」，點誰就框起來誰
  const lookPicker = () => {
    const row = Object.assign(document.createElement('div'), { className: 'pa-shell-looks' });
    const shots = window.__pixelAgents?.characterMugshots?.() ?? [];
    const choices = [undefined, ...shots.map((_, index) => index)];
    const buttons = choices.map((palette) => {
      const button = Object.assign(document.createElement('button'), { type: 'button', title: palette === undefined ? '自動分配' : `叫第 ${palette + 1} 個小人出來` });
      button.setAttribute('aria-label', button.title);
      button.setAttribute('aria-pressed', String(chosen.palette === palette));
      button.append(palette === undefined ? '自動' : shots[palette]);
      button.addEventListener('click', () => {
        chosen.palette = palette;
        buttons.forEach((each, index) => each.setAttribute('aria-pressed', String(choices[index] === palette)));
      });
      return button;
    });
    row.append(...buttons);
    return row;
  };

  const openPopover = ({ anchor, heading, placement, launch, branch = null, isListed, extras = [], looks = false }) => {
    const props = toolbarProps();
    if (!props) return;
    const popover = document.createElement('div');
    popover.id = POPOVER_ID;
    popover.dataset.owner = anchor.id;
    popover.setAttribute('role', 'menu');
    const title = document.createElement('div');
    title.className = 'pa-shell-title';
    title.textContent = heading;
    const extraItems = extras.map(({ text, title: tip, onClick }, index) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = index === 0 ? 'pa-shell-item pa-shell-group-start' : 'pa-shell-item';
      item.setAttribute('role', 'menuitem');
      item.textContent = text;
      item.title = tip;
      item.addEventListener('click', () => {
        closePopover();
        onClick();
      });
      return item;
    });
    const listed = quickFolders(props.directories.filter((directory) => isListed(directory) && !app().isFolderMissing?.(directory.path)));
    const items = listed.map((directory) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'pa-shell-item pa-shell-folder';
      item.setAttribute('role', 'menuitem');
      item.title = directory.path;
      item.append(
        Object.assign(document.createElement('span'), { textContent: nameOf(directory) }),
        Object.assign(document.createElement('small'), { textContent: agoText({ at: app().folderUsedAt(directory), now: Date.now() }) }),
      );
      item.addEventListener('click', () => launch({ directory, popover }));
      const row = Object.assign(document.createElement('div'), { className: 'pa-shell-row' });
      row.append(item);
      return row;
    });
    if (branch) addBranchButtons({ rows: items, directories: listed, branch });
    const showAll = document.createElement('button');
    showAll.type = 'button';
    showAll.className = items.length > 0 ? 'pa-shell-item pa-shell-group-start' : 'pa-shell-item';
    showAll.setAttribute('role', 'menuitem');
    showAll.textContent = '📁 所有資料夾…';
    showAll.title = '到左邊的資料夾面板：找其他資料夾、新增、分組、改名、移除';
    showAll.addEventListener('click', () => {
      closePopover();
      window.__pixelAgents?.getActions()?.showFolders();
    });
    popover.append(title, ...(looks ? [lookPicker()] : []), ...items, showAll, ...extraItems);
    document.body.append(popover);
    const rect = anchor.getBoundingClientRect();
    if (placement === 'above') {
      popover.style.left = `${rect.left}px`;
      popover.style.bottom = `${window.innerHeight - rect.top + POPOVER_GAP_PX}px`;
    } else {
      // 量過高度再定位，選單才不會超出畫面下緣
      popover.style.left = `${rect.right + POPOVER_GAP_PX}px`;
      popover.style.top = `${Math.max(EDGE_PX, Math.min(rect.top, window.innerHeight - popover.offsetHeight - EDGE_PX))}px`;
    }
    anchor.setAttribute('aria-expanded', 'true');
  };

  // 再按一次同一顆按鈕就收起來；選單是別顆按鈕開的就換成這顆的
  const togglePopover = (options) => {
    const isOwnOpen = document.getElementById(POPOVER_ID)?.dataset.owner === options.anchor.id;
    closePopover();
    if (!isOwnOpen) openPopover(options);
  };

  // 用本地時間當對話資料夾的名字，例如 2026-12-10-153012
  const chatFolderName = () => {
    const now = new Date();
    const pad = (value) => String(value).padStart(2, '0');
    return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  };
  // 新對話的資料夾是小程式剛建的空資料夾，Claude Code 還是會問「要不要信任這個資料夾」：
  // 看到這個問題就替使用者選「Yes, I trust this folder」，不用每次新對話都按一次。
  // 只用在新對話，使用者自己選的專案資料夾照舊讓他自己決定
  const TRUST_PROMPT = 'Yes, I trust this folder';
  const TRUST_DECLINE = 'No, exit';
  const TRUST_WAIT_MS = 20000;
  const TRUST_POLL_MS = 400;
  // 按完一個鍵後等這麼久才看下一次：Claude 重畫選單要一點時間，太快看會以為沒動而重複按
  const TRUST_KEY_GAP_MS = 1200;
  const visibleTerminalOf = (agentId) => {
    if (app().terminalState().shownAgentId !== agentId) return null;
    const xterm = [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null && !el.closest('.pa-shell-host'));
    return xterm ? app().terminalOf(xterm) : null;
  };
  const screenText = (terminal) => {
    const buffer = terminal.buffer.active;
    return Array.from({ length: buffer.length }, (_, row) => buffer.getLine(row)?.translateToString(true) ?? '').join('\n');
  };
  // 游標（❯）現在停在哪個選項：'yes'、'no'，看不出來是 null。選單會重畫、畫面上同一組選項會出現好幾次，所以從最下面往上找，用最後一次
  const SELECTED_MARKER = /^\s*[❯>]/;
  const trustChoiceOf = (screen) => {
    const lines = screen.split('\n');
    for (let row = lines.length - 1; row >= 0; row -= 1) {
      const isYes = lines[row].includes(TRUST_PROMPT);
      const isNo = lines[row].includes(TRUST_DECLINE);
      if ((isYes || isNo) && SELECTED_MARKER.test(lines[row])) return isYes ? 'yes' : 'no';
    }
    return null;
  };
  // 看一眼畫面再按一個鍵：游標在 Yes 才按 Enter；在 No, exit 就往下一格，下一次再看。
  // 不能「往下一格＋Enter」一氣呵成：Claude 剛畫出選單時可能還沒收按鍵，往下被吞掉，Enter 就選到預設的 No, exit，整段對話直接關掉
  const answerTrustPrompt = ({ terminal, state }) => {
    if (state.isAnswered || Date.now() - state.lastKeyAt < TRUST_KEY_GAP_MS) return;
    const choice = trustChoiceOf(screenText(terminal));
    if (choice === null) return;
    state.lastKeyAt = Date.now();
    if (choice === 'yes') {
      terminal.input('\r');
      state.isAnswered = true;
      return;
    }
    terminal.input('\x1b[B');
  };
  const acceptTrustPrompt = (agentId) => {
    const deadline = Date.now() + TRUST_WAIT_MS;
    const state = { isAnswered: false, lastKeyAt: 0 };
    const poll = () => {
      const terminal = visibleTerminalOf(agentId);
      if (terminal) answerTrustPrompt({ terminal, state });
      if (!state.isAnswered && Date.now() < deadline) setTimeout(poll, TRUST_POLL_MS);
    };
    poll();
  };
  // 在指定的對話資料夾開一個 Claude，等它準備好（中途問信任資料夾就替使用者答 Yes）再送第一句話。給設定面板的「上傳 HTML 模板」用
  const READY_MIN_MS = 3000;
  const READY_QUIET_MS = 1500;
  const READY_MAX_MS = 45000;
  const SUBMIT_DELAY_MS = 150;
  const waitUntilReady = (agentId) =>
    new Promise((resolve, reject) => {
      const startedAt = Date.now();
      const seen = { screen: '', changedAt: startedAt };
      const trust = { isAnswered: false, lastKeyAt: 0 };
      const poll = () => {
        const now = Date.now();
        const terminal = visibleTerminalOf(agentId);
        const screen = terminal ? screenText(terminal).trim() : '';
        if (screen !== seen.screen) Object.assign(seen, { screen, changedAt: now });
        if (terminal) {
          answerTrustPrompt({ terminal, state: trust });
          // 剛按了鍵，畫面還會變，不算安靜
          if (trust.lastKeyAt >= now) seen.changedAt = now;
        }
        const isQuiet = screen !== '' && !screen.includes(TRUST_PROMPT) && now - seen.changedAt >= READY_QUIET_MS && now - startedAt >= READY_MIN_MS;
        if (terminal && isQuiet) return resolve(terminal);
        if (now - startedAt > READY_MAX_MS) return reject(new Error('等不到 Claude 準備好'));
        setTimeout(poll, TRUST_POLL_MS);
      };
      poll();
    });
  app().launchChatWith = async ({ path, name, message, onLaunch }) => {
    const agentId = await launchClaude({ directory: { name: CHAT_NAME, path }, name });
    // 呼叫端要在送出第一句話之前就知道是哪個 agent（例如它一開始就可能問權限）
    onLaunch?.(agentId);
    const terminal = await waitUntilReady(agentId);
    await app().ensureClaude(agentId);
    terminal.paste(message);
    // 貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
    return agentId;
  };
  app().chatFolderName = chatFolderName;

  // 開一個新對話（空資料夾裡的 Claude），回傳 agentId；失敗會 throw
  const newChat = async () => {
    const path = await invoke('create_chat_folder', { name: chatFolderName() });
    const agentId = await launchClaude({ directory: { name: CHAT_NAME, path }, name: CHAT_NAME });
    acceptTrustPrompt(agentId);
    return agentId;
  };
  app().newChat = newChat;

  const startChat = async (button) => {
    if (button.getAttribute('aria-busy') === 'true') return;
    button.setAttribute('aria-busy', 'true');
    try {
      await newChat();
    } catch (error) {
      window.__paUi.notice({ title: '開不了新對話', lines: [String(error?.message ?? error)] });
    } finally {
      button.removeAttribute('aria-busy');
    }
  };
  // 兩顆按鈕由前端畫（frontend 的 WorkshopButtons.tsx），這裡只管按了要做什麼；用 id 認
  const shellMenu = (button) => ({ anchor: button, heading: '在哪個資料夾開終端機？', placement: 'beside', launch: launchShell, isListed: () => true });
  const openAgentMenu = (button) => {
    // 對話資料夾不列（對話從 💬 開，chat-tools.js）；終端機要再選資料夾，所以接著開第二層選單
    const shellItem = {
      text: '⌨ 終端機（不跑 Claude）',
      title: '開一個普通的終端機，可以打 git、npm',
      onClick: () => openPopover(shellMenu(button)),
    };
    // 還沒加過的資料夾：選了就直接在那裡開，順便放進清單（file-drop.js 的 directoryFor），不必先去左邊面板新增
    const otherFolderItem = {
      text: '📂 選電腦裡的資料夾…',
      title: '選電腦裡的資料夾，直接在那裡開 agent；資料夾會加進清單',
      onClick: async () => {
        try {
          const path = await app().pickFolder?.();
          if (!path) return;
          launchAgent({ directory: await window.__paEnsureDirectoryListed({ path }) });
        } catch (error) {
          window.__paUi.notice({ title: '開不了 agent', lines: [String(error?.message ?? error)] });
        }
      },
    };
    chosen.palette = undefined;
    togglePopover({ looks: true, anchor: button, heading: '在哪個資料夾開 agent？', placement: 'beside', launch: launchAgent, branch: window.__paWorktree?.launch, isListed: (directory) => !window.__paIsChatFolder?.(directory.path), extras: [otherFolderItem, shellItem] });
  };
  const BUTTON_ACTIONS = {
    [AVATAR_ADD_ID]: openAgentMenu,
    [AVATAR_CHAT_ID]: (button) => startChat(button),
  };
  const BUTTONS = Object.keys(BUTTON_ACTIONS).map((id) => `#${id}`).join(', ');
  const onButtonClick = (event) => {
    const button = event.target instanceof Element ? event.target.closest(BUTTONS) : null;
    if (button) BUTTON_ACTIONS[button.id](button);
  };

  const onPointerDown = (event) => {
    if (!(event.target instanceof Element)) return;
    if (event.target.closest(`#${POPOVER_ID}, #${AVATAR_ADD_ID}`)) return;
    closePopover();
  };
  const onKeyDown = (event) => {
    if (event.key === 'Escape') closePopover();
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener('click', onButtonClick);
    // 左邊資料夾面板右鍵的「在這裡開終端機」（conversation-delete.js）
    window.__paLaunchShell = launchShell;
    // 指令面板的「開終端機」：選單貼著頭像欄的「+」開
    window.__paOpenShellMenu = () => {
      const button = document.getElementById(AVATAR_ADD_ID);
      if (button) openPopover(shellMenu(button));
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown);
    migrateLegacyAliases();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
