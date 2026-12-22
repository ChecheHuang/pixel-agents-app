// 「開終端機」：在左下「+」旁邊多一顆「>_」，選資料夾後開一個普通 shell（Windows 是 Git Bash，沒有才用 PowerShell；
// Mac 是使用者的登入 shell），不跑 Claude，可以打 git、npm。
// pixel-agents 只會在 PTY 裡跑 `claude`：先呼叫 arm_shell_launch 留下一次性記號，再走官方的啟動流程，
// 由 claude shim 讀到記號改開 shell（見 main.rs、src/bin/claude-shim.rs）。開出來的仍算一個 agent，終端機、背景都照常可用，
// 辦公室裡也會有一個人物，自動取名「終端機」方便分辨。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-shell-button';
  // 「💬 新對話」：不用選資料夾就開一個 Claude（跟 Claude Desktop 一樣直接聊）
  const CHAT_ID = 'pa-chat-button';
  // 💬 旁邊的「▲」：展開以前的對話（清單在 chat-tools.js）
  const HISTORY_ID = 'pa-chat-history';
  // 頭像欄最後一張卡片下面的「+」：再開一個 agent（資料夾選單跟下方的「+」一樣）
  const AVATAR_ADD_ID = 'pa-avatar-add';
  // 「+」下面的「💬」：一按就開新對話（不用打開選單再選）
  const AVATAR_CHAT_ID = 'pa-avatar-chat';
  // 頭像欄有「+」時 <html> 上的記號；官方「+」那一組（launchGroup）上的記號（CSS 靠它們收起下方重複的按鈕）
  const HAS_AVATAR_ADD_ATTRIBUTE = 'data-pa-avatar-add';
  const LAUNCH_GROUP_ATTRIBUTE = 'data-pa-launch-group';
  // 頭像卡片：agent-status.js 每 500ms 才把「Agent N」的 title 換成 data-pa-agent-id，
  // 只認後者的話，剛開啟時要等那一輪才換版面（會先看到原本的版面），所以原始 title 也要認
  const AVATAR_CARD = '[data-pa-agent-id], [title^="Agent "]';
  const CHAT_NAME = '對話';
  const POPOVER_ID = 'pa-shell-popover';
  // 「+」的 title 會被 zh-tw.js 翻成中文，兩種都要認
  const LAUNCH_BUTTON = 'button[title="Launch agent"], button[title="啟動 agent"]';
  const SHELL_NAME = '終端機';
  const MAX_FIBER_HOPS = 30;
  // 等新的 agent 出現再取名；跟 shim 的記號有效時間一樣長
  const NAME_WAIT_MS = 15000;
  const NAME_POLL_MS = 300;

  const app = () => window.__pixelAgentsApp;

  // 「+」那一列工具列元件：props 有 directories（資料夾清單）與 onLaunch（官方啟動流程，會自動打開終端機）
  const findUp = (fiber, hops = 0) =>
    !fiber || hops > MAX_FIBER_HOPS
      ? null
      : fiber.memoizedProps?.onLaunch && Array.isArray(fiber.memoizedProps.directories)
        ? fiber.memoizedProps
        : findUp(fiber.return, hops + 1);
  // 有接口時組出同樣形狀（只有這兩個欄位被用到）；接口在 app 還沒 render 完前拿不到，就回 null
  const toolbarProps = () => {
    const api = window.__pixelAgents;
    if (api) {
      const directories = api.getState()?.directories;
      const onLaunch = api.getActions()?.launch;
      return directories && onLaunch ? { directories, onLaunch } : null;
    }
    const launchButton = document.querySelector(LAUNCH_BUTTON);
    return launchButton ? findUp(app().fiberOf(launchButton)) : null;
  };

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover, #${BUTTON_ID}[aria-expanded="true"] { background: var(--color-panel-hover, #3a3a52); }
    #${CHAT_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center; cursor: pointer; user-select: none;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px;
    }
    #${CHAT_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${CHAT_ID}[aria-busy="true"] { opacity: .5; cursor: wait; }
    #${HISTORY_ID} {
      width: 28px; height: 52px; display: flex; align-items: center; justify-content: center; cursor: pointer; user-select: none;
      border: 2px solid var(--color-border, #4a4a6a); border-left: 0; background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6); font: inherit; font-size: 12px;
    }
    #${HISTORY_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    /* 頭像欄有「+」時，下方的「+」「💬」「▲」「>_」功能重複就收起來（元素還在，指令面板照樣點得到）；
       還沒有 agent 時頭像欄不存在，下方的「+」要留著，不然第一個 agent 沒地方開 */
    html[${HAS_AVATAR_ADD_ATTRIBUTE}] [${LAUNCH_GROUP_ATTRIBUTE}], html[${HAS_AVATAR_ADD_ATTRIBUTE}] #${CHAT_ID}, html[${HAS_AVATAR_ADD_ATTRIBUTE}] #${HISTORY_ID}, html[${HAS_AVATAR_ADD_ATTRIBUTE}] #${BUTTON_ID} { display: none !important; }
    #${AVATAR_ADD_ID}, #${AVATAR_CHAT_ID} {
      flex: none; width: 44px; height: 36px; margin: 4px 0 8px; display: flex; align-items: center; justify-content: center;
      cursor: pointer; user-select: none; pointer-events: auto; font: inherit; font-size: 22px; line-height: 1;
      border: 2px dashed var(--color-border, #4a4a6a); background: transparent; color: var(--color-text-muted, #ffffffb3);
    }
    #${AVATAR_ADD_ID}:hover, #${AVATAR_ADD_ID}[aria-expanded="true"], #${AVATAR_CHAT_ID}:hover { background: var(--color-panel-hover, #3a3a52); color: var(--color-text, #ffffffe6); }
    /* 「+」跟「💬」上下緊貼成一組 */
    #${AVATAR_ADD_ID} { margin-bottom: 4px; }
    #${AVATAR_CHAT_ID} { margin-top: 0; font-size: 18px; }
    #${AVATAR_CHAT_ID}[aria-busy="true"] { opacity: .5; cursor: progress; }
    #${POPOVER_ID} {
      position: fixed; z-index: 1000; min-width: 220px; max-width: 360px; max-height: calc(100vh - 16px); overflow-y: auto; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: var(--pa-font-size, 16px); display: flex; flex-direction: column;
    }
    /* 字型跟指令面板、對話清單一樣用 --pa-font（好讀的系統字型），不用像素字型 */
    #${POPOVER_ID}, #${POPOVER_ID} * { font-family: var(--pa-font) !important; }
    #${POPOVER_ID} .pa-shell-title { color: var(--color-text-muted, #ffffff80); font-size: var(--pa-font-size-small, 13px); padding: 2px 10px 6px; }
    #${POPOVER_ID} .pa-shell-item {
      display: block; width: 100%; padding: 7px 12px; box-sizing: border-box; cursor: pointer;
      background: transparent; color: inherit; font: inherit; border: 0; text-align: left;
      overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${POPOVER_ID} .pa-shell-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${POPOVER_ID} .pa-shell-lead { margin-bottom: 4px; padding-bottom: 6px; border-bottom: 1px solid var(--color-border, #4a4a6a); }
    #${POPOVER_ID} .pa-shell-browse { border-top: 1px solid var(--color-border, #4a4a6a); margin-top: 4px; padding-top: 6px; }
    #${POPOVER_ID} .pa-shell-error { color: var(--color-status-error, #ff6b6b); font-size: 12px; padding: 4px 10px; }
  `;

  const closePopover = () => {
    document.getElementById(POPOVER_ID)?.remove();
    [BUTTON_ID, AVATAR_ADD_ID].forEach((id) => document.getElementById(id)?.setAttribute('aria-expanded', 'false'));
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

  // 開一個普通的 Claude agent（走官方啟動流程），等它出現後取名，回傳它的 agentId。給 BMAD 角色啟動器用
  // 這支程式開出來的 Claude 在哪個資料夾（不在「+」清單裡的資料夾，pixel-agents 那邊查不到）
  const launchedDirectories = new Map();
  app().launchedDirectoryOf = (agentId) => launchedDirectories.get(agentId) ?? null;
  const launchClaude = ({ directory, name }) =>
    new Promise((resolve, reject) => {
      const props = toolbarProps();
      if (!props) return reject(new Error('找不到啟動按鈕'));
      const before = new Set(app().terminalState().agentIds);
      props.onLaunch(directory);
      const deadline = Date.now() + NAME_WAIT_MS;
      const poll = () => {
        const agentId = app().terminalState().agentIds.find((id) => !before.has(id));
        if (agentId != null) {
          app().setAgentName?.({ agentId, name: app().reserveAgentName?.(name) ?? name });
          launchedDirectories.set(agentId, directory.path);
          return resolve(agentId);
        }
        if (Date.now() > deadline) return reject(new Error('等不到新的 agent 出現'));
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
      const message = document.createElement('div');
      message.className = 'pa-shell-error';
      message.textContent = `無法開終端機：${error}`;
      popover.append(message);
      return;
    }
    closePopover();
  };

  // 選好資料夾就開一個 Claude agent：選單馬上關起來（不必等新 agent 出現），要再開就再按一次「+」。失敗才跳說明
  const launchAgent = ({ directory }) => {
    closePopover();
    launchClaude({ directory, name: nameOf(directory) }).catch((error) => window.__paUi.notice({ title: '開不了 agent', lines: [String(error?.message ?? error)] }));
  };

  // ---- 資料夾名稱：跟左邊「依資料夾」同一個名字（pixel-agents 存的資料夾名稱，改名走 agent-info.js 的 renameDirectory） ----
  // 以前「+」選單右鍵改的是另一份只存在這裡的別名，兩邊會對不起來；舊別名在啟動時搬成資料夾名稱，搬成功就刪掉
  const LEGACY_ALIASES_KEY = 'pa-folder-aliases';
  const NAME_MAX_LENGTH = 40;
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

  // 把選單項目換成輸入框：Enter 或點別處儲存、Esc 取消、清空＝還原成資料夾原本的名字
  const startRename = ({ item, directory }) => {
    const input = document.createElement('input');
    input.value = nameOf(directory);
    input.maxLength = NAME_MAX_LENGTH;
    input.placeholder = `${app().folderNameOf(directory.path)}（清空還原）`;
    input.title = '跟左邊「依資料夾」是同一個名字；只改顯示名稱，硬碟上的資料夾不動';
    input.style.cssText = 'display:block;width:100%;box-sizing:border-box;padding:6px 10px;font:inherit;color:inherit;background:var(--color-bg-dark,#181828);border:2px solid var(--color-accent-bright,#8060ff);outline:none;';
    const state = { isDone: false };
    const finish = async ({ isSave }) => {
      if (state.isDone) return;
      state.isDone = true;
      input.replaceWith(item);
      if (!isSave || input.value.trim() === nameOf(directory)) return;
      try {
        item.textContent = await app().renameDirectory({ path: directory.path, name: input.value.trim().slice(0, NAME_MAX_LENGTH) });
      } catch (error) {
        window.__paUi.notice({ title: '改名失敗', lines: [String(error?.message ?? error)] });
      }
    };
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter') finish({ isSave: true });
      if (event.key === 'Escape') finish({ isSave: false });
    });
    input.addEventListener('blur', () => finish({ isSave: true }));
    input.addEventListener('contextmenu', (event) => event.stopPropagation());
    item.replaceWith(input);
    input.focus();
    input.select();
  };

  const EDGE_PX = 8;
  const POPOVER_GAP_PX = 6;
  // 資料夾選單。anchor：按鈕；placement：'above' 開在按鈕上方（工具列在畫面底部）、'beside' 開在按鈕右邊（頭像欄在畫面左邊）；
  // launch：選好資料夾後做什麼；isListed：哪些資料夾要列出來；leading：排在資料夾前面的其他項目（{ text, title, onClick }）
  const openPopover = ({ anchor, heading, placement, launch, isListed, leading = [] }) => {
    const props = toolbarProps();
    if (!props) return;
    const popover = document.createElement('div');
    popover.id = POPOVER_ID;
    popover.dataset.owner = anchor.id;
    popover.setAttribute('role', 'menu');
    const title = document.createElement('div');
    title.className = 'pa-shell-title';
    title.textContent = heading;
    const leadingItems = leading.map(({ text, title: tip, onClick }) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'pa-shell-item pa-shell-lead';
      item.setAttribute('role', 'menuitem');
      item.textContent = text;
      item.title = tip;
      item.addEventListener('click', () => {
        closePopover();
        onClick();
      });
      return item;
    });
    const items = props.directories.filter(isListed).map((directory) => {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'pa-shell-item';
      item.setAttribute('role', 'menuitem');
      item.textContent = nameOf(directory);
      item.title = directory.path;
      item.addEventListener('click', () => launch({ directory, popover }));
      // 右鍵改名：跟左邊「依資料夾」的重新命名是同一個名字，磁碟上的資料夾不動
      item.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        startRename({ item, directory });
      });
      return item;
    });
    // 不在清單裡的資料夾：叫出系統的選資料夾視窗，選完直接開（不加進「+」的清單）
    const browse = document.createElement('button');
    browse.type = 'button';
    browse.className = 'pa-shell-item pa-shell-browse';
    browse.setAttribute('role', 'menuitem');
    browse.textContent = '📂 瀏覽其他資料夾…';
    browse.addEventListener('click', async () => {
      const path = await app().pickFolder?.();
      if (path) launch({ directory: { name: app().folderNameOf(path), path }, popover });
    });
    const create = document.createElement('button');
    create.type = 'button';
    create.className = 'pa-shell-item pa-shell-browse';
    create.setAttribute('role', 'menuitem');
    create.textContent = '➕ 建立新專案資料夾…';
    create.addEventListener('click', async () => {
      const directory = await app().createFolder?.().catch((error) => {
        window.__paUi.notice({ title: '建立資料夾失敗', lines: [String(error?.message ?? error)] });
        return null;
      });
      if (directory) launch({ directory, popover });
    });
    popover.append(title, ...leadingItems, ...items, create, browse);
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

  const createButton = () => {
    const button = document.createElement('button');
    button.id = BUTTON_ID;
    button.type = 'button';
    button.title = '開終端機（不跑 Claude）';
    button.setAttribute('aria-label', '開終端機');
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    button.textContent = '>_';
    button.addEventListener('click', () => togglePopover({ anchor: button, heading: '在哪個資料夾開終端機？', placement: 'above', launch: launchShell, isListed: () => true }));
    return button;
  };

  const createAvatarAddButton = () => {
    const button = Object.assign(document.createElement('button'), { id: AVATAR_ADD_ID, type: 'button', textContent: '+', title: '再開一個 agent：選資料夾（跟左下的「+」一樣；要多開幾個就多按幾次）' });
    button.setAttribute('aria-label', '開新的 agent');
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    // 對話資料夾不列（對話從 💬 開、從 ▲ 找，chat-tools.js）
    // 下方的 💬 ▲ >_ 收起來之後，終端機與以前的對話都從這裡找；終端機要再選資料夾，所以接著開第二層選單
    const shellItem = {
      text: '⌨ 終端機（不跑 Claude）',
      title: '開一個普通的終端機，可以打 git、npm',
      onClick: () => openPopover({ anchor: button, heading: '在哪個資料夾開終端機？', placement: 'beside', launch: launchShell, isListed: () => true }),
    };
    const historyItem = { text: '🕘 以前的對話…', title: '接著聊以前的對話、搬到專案', onClick: () => window.__paChatHistory?.(button) };
    button.addEventListener('click', () => togglePopover({ anchor: button, heading: '在哪個資料夾開 agent？', placement: 'beside', launch: launchAgent, isListed: (directory) => !window.__paIsChatFolder?.(directory.path), leading: [shellItem, historyItem] }));
    return button;
  };

  // 放在「+」那一組的後面；React 重畫整列時會被拿掉，再補回去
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
  app().launchChatWith = async ({ path, name, message }) => {
    const agentId = await launchClaude({ directory: { name: CHAT_NAME, path }, name });
    const terminal = await waitUntilReady(agentId);
    terminal.paste(message);
    // 貼上與 Enter 之間留一點時間，Claude 的輸入框收完整段貼上才送出
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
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
  const createChatButton = () => {
    const button = Object.assign(document.createElement('button'), { id: CHAT_ID, type: 'button', textContent: '💬', title: '新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）\n以前的對話：按右邊的 ▲ 或對這顆按右鍵' });
    button.setAttribute('aria-label', '新對話');
    button.addEventListener('click', () => startChat(button));
    return button;
  };

  const createHistoryButton = () => {
    const button = Object.assign(document.createElement('button'), { id: HISTORY_ID, type: 'button', textContent: '▲', title: '以前的對話：點一下接著聊、搬到專案' });
    button.setAttribute('aria-label', '以前的對話');
    button.addEventListener('click', () => window.__paChatHistory?.(button));
    return button;
  };

  // 「+」那一組後面依序放「💬 新對話」「▲ 以前的對話」與「>_」；React 重畫整列時會被拿掉，再補回去。
  // 三顆一起擺好才算數，免得跟其他也想貼在後面的按鈕（🌐、🎭）互相搶位置
  const ensureButton = () => {
    const launchGroup = document.querySelector(LAUNCH_BUTTON)?.closest('.flex.shrink-0');
    if (!launchGroup) return;
    if (!launchGroup.hasAttribute(LAUNCH_GROUP_ATTRIBUTE)) launchGroup.setAttribute(LAUNCH_GROUP_ATTRIBUTE, '');
    const chat = document.getElementById(CHAT_ID);
    const history = document.getElementById(HISTORY_ID);
    if (launchGroup.nextElementSibling === chat && chat?.nextElementSibling === history && history?.nextElementSibling?.id === BUTTON_ID) return;
    const chatButton = chat ?? createChatButton();
    const historyButton = history ?? createHistoryButton();
    const shellButton = document.getElementById(BUTTON_ID) ?? createButton();
    launchGroup.after(chatButton, historyButton, shellButton);
  };

  const createAvatarChatButton = () => {
    const button = Object.assign(document.createElement('button'), { id: AVATAR_CHAT_ID, type: 'button', textContent: '💬', title: '新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）' });
    button.setAttribute('aria-label', '新對話');
    button.addEventListener('click', () => startChat(button));
    return button;
  };

  // 頭像欄（pixel-agents 的元件）最後一張卡片下面放「+」和「💬」：新 agent 開出來，卡片往下長、這兩顆跟著往下推。
  // 還沒有任何 agent 時 pixel-agents 不畫這一欄，那時只有下方的「+」。React 加新卡片會接在我們後面，所以每次都檢查是不是最後兩個
  const ensureAvatarAddButton = () => {
    const card = [...document.querySelectorAll(AVATAR_CARD)].find((el) => el.querySelector('canvas'));
    const column = card?.closest('.overflow-y-auto');
    const add = document.getElementById(AVATAR_ADD_ID);
    const chat = document.getElementById(AVATAR_CHAT_ID);
    const root = document.documentElement;
    if (!column) {
      root.removeAttribute(HAS_AVATAR_ADD_ATTRIBUTE);
      add?.remove();
      return chat?.remove();
    }
    if (!root.hasAttribute(HAS_AVATAR_ADD_ATTRIBUTE)) root.setAttribute(HAS_AVATAR_ADD_ATTRIBUTE, '');
    if (add?.parentElement === column && column.lastElementChild === chat && chat.previousElementSibling === add) return;
    column.append(add ?? createAvatarAddButton(), chat ?? createAvatarChatButton());
  };

  const onPointerDown = (event) => {
    if (!(event.target instanceof Element)) return;
    if (event.target.closest(`#${POPOVER_ID}, #${BUTTON_ID}, #${AVATAR_ADD_ID}`)) return;
    closePopover();
  };
  const onKeyDown = (event) => {
    if (event.key === 'Escape') closePopover();
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    let isScheduled = false;
    new MutationObserver(() => {
      if (isScheduled) return;
      isScheduled = true;
      requestAnimationFrame(() => {
        isScheduled = false;
        ensureButton();
        ensureAvatarAddButton();
      });
    }).observe(document.body, { subtree: true, childList: true });
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown);
    ensureButton();
    ensureAvatarAddButton();
    migrateLegacyAliases();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
