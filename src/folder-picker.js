// 選資料夾不用自己打路徑：「新增資料夾」視窗的路徑欄旁邊加「瀏覽…」，叫出系統的選資料夾視窗（main.rs 的 pick_folder）。
// 選完填進路徑欄。路徑不管怎麼來的（瀏覽、點「最近的工作目錄」、自己打），名稱欄空白或還是自動帶的，就帶入最後一層資料夾名稱。也開給 shell-terminal.js 的「>_」選單用（app().pickFolder）。
// 「新增資料夾」按儲存（或 Enter）存好後，直接在那個資料夾開一個 Claude（編輯既有資料夾不會）。
// 「+」上面的資料夾清單按右鍵：「在獨立分支開 Claude」（worktree.js）、「從清單移除」（只拿掉清單裡這一筆，資料夾本身不動）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const MODAL = '[data-testid="directory-modal"]';
  const PATH_INPUT = 'input[placeholder="~/code/my-project"]';
  const NAME_INPUT = 'input[placeholder="Project name"], input[placeholder="專案名稱"]';
  const BUTTON_CLASS = 'pa-browse-folder';

  const app = () => window.__pixelAgentsApp;

  const pickFolder = async () => (await invoke('pick_folder')) ?? null;
  // 建立新專案資料夾：先選放在哪裡、再輸入名稱，建好回傳 { name, path }；取消回 null，失敗會 throw（訊息給使用者看）
  const createFolder = async () => {
    const parent = await pickFolder();
    if (!parent) return null;
    const name = await window.__paUi.ask({ title: '建立新資料夾', lines: [`放在「${parent}」底下`], placeholder: '資料夾名稱', okText: '建立' });
    if (!name) return null;
    const path = await invoke('create_project_folder', { parent, name });
    return { name: name.trim(), path };
  };
  const folderNameOf = (path) => path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;

  // React 受控輸入框：直接改 value 不會進 state，要走原生 setter 再發 input 事件
  const fillInput = ({ input, value }) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };

  // 自動帶入的名稱記在輸入框上；使用者自己改過（跟記的不一樣）就不再動它
  const AUTO_NAME_ATTR = 'data-pa-auto-name';
  const syncName = (modal) => {
    const path = modal.querySelector(PATH_INPUT)?.value.trim() ?? '';
    const nameInput = modal.querySelector(NAME_INPUT);
    if (!path || !nameInput) return;
    const current = nameInput.value.trim();
    const isAuto = current === '' || current === nameInput.getAttribute(AUTO_NAME_ATTR);
    const name = folderNameOf(path);
    if (!isAuto || current === name) return;
    nameInput.setAttribute(AUTO_NAME_ATTR, name);
    fillInput({ input: nameInput, value: name });
  };

  // ---- 新增資料夾存好就開 agent ----

  const SAVE_LABELS = ['儲存', 'Save'];
  const ADD_TITLES = /新增資料夾|Add Directory/;
  const EDIT_TITLES = /編輯資料夾|Edit Directory/;
  const MAX_DIALOG_HOPS = 5;
  const SAVE_WAIT_MS = 5000;

  // 視窗標題不在 directory-modal 裡面：往上找到含標題的那層，順便分出是新增還是編輯
  const dialogOf = (modal) => {
    const find = (el, hops) =>
      !el || hops > MAX_DIALOG_HOPS
        ? null
        : EDIT_TITLES.test(el.textContent)
          ? { el, isAdd: false }
          : ADD_TITLES.test(el.textContent)
            ? { el, isAdd: true }
            : find(el.parentElement, hops + 1);
    return find(modal.parentElement, 0);
  };

  // 同一次儲存可能同時收到 click 與 Enter，只等一次
  const pendingLaunch = { stop: null };
  const launchAfterSave = (modal) => {
    const dialog = dialogOf(modal);
    const path = modal.querySelector(PATH_INPUT)?.value.trim();
    if (!dialog?.isAdd || !path || pendingLaunch.stop) return;
    const finish = () => {
      clearTimeout(timer);
      pendingLaunch.stop?.();
      pendingLaunch.stop = null;
    };
    const timer = setTimeout(finish, SAVE_WAIT_MS);
    pendingLaunch.stop = app().onServerMessage((message) => {
      if (message.type === 'directoryRejected') return finish();
      if (message.type !== 'directorySaved' || !message.directory) return;
      finish();
      app()
        .launchClaude?.({ directory: message.directory, name: message.directory.name })
        .catch((error) => window.__paUi.notice({ title: '資料夾存好了，但開不了 agent', lines: [String(error?.message ?? error)] }));
    });
  };

  const onSaveClick = (event) => {
    const button = event.target instanceof Element ? event.target.closest('button') : null;
    const modal = document.querySelector(MODAL);
    if (!button || !modal || !SAVE_LABELS.includes(button.textContent.trim())) return;
    if (dialogOf(modal)?.el.contains(button)) launchAfterSave(modal);
  };

  const onSaveKey = (event) => {
    const modal = event.key === 'Enter' && event.target instanceof HTMLInputElement ? event.target.closest(MODAL) : null;
    if (modal && !event.isComposing) launchAfterSave(modal);
  };

  const browseInto = async (modal) => {
    const path = await pickFolder();
    const pathInput = modal.querySelector(PATH_INPUT);
    if (!path || !pathInput) return;
    fillInput({ input: pathInput, value: path });
    syncName(modal);
  };

  const ensureBrowseButton = () => {
    const modal = document.querySelector(MODAL);
    const pathInput = modal?.querySelector(PATH_INPUT);
    if (!pathInput || pathInput.parentElement.querySelector(`.${BUTTON_CLASS}`)) return;
    const button = document.createElement('button');
    button.type = 'button';
    button.className = BUTTON_CLASS;
    button.textContent = '瀏覽…';
    button.title = '從資料夾視窗選';
    // 在 label 裡：不擋掉預設行為的話點按鈕會把焦點丟給輸入框
    button.addEventListener('click', (event) => {
      event.preventDefault();
      browseInto(modal);
    });
    pathInput.after(button);
  };

  // ---- 資料夾清單右鍵：在獨立分支開、從清單移除 ----

  const DIRECTORY_ROW = '[data-testid="directory-row"]';
  const MENU_ID = 'pa-directory-menu';
  const MAX_FIBER_HOPS = 6;
  const REMOVE_WAIT_MS = 5000;

  // 列元件的 props 有 directory：name、path、source（使用者自己加的是 'user'，其他是自動偵測的）
  // 自己 fork 的 pixel-agents 有正式接口可問；官方版沒有，退回沿 React 內部結構往上找
  const directoryOf = (row) => {
    if (window.__pixelAgents) return window.__pixelAgents.getElementData(row)?.directory ?? null;
    const find = (fiber, hops) => (!fiber || hops > MAX_FIBER_HOPS ? null : fiber.memoizedProps?.directory ?? find(fiber.return, hops + 1));
    return find(app().fiberOf(row), 0);
  };

  const closeMenu = () => document.getElementById(MENU_ID)?.remove();

  // 送 removeDirectory；server 成功時不回話（直接廣播新清單），被拒絕才回 directoryRejected
  const removeDirectory = (directory) =>
    new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        stop();
        resolve();
      }, REMOVE_WAIT_MS);
      const stop = app().onServerMessage((message) => {
        if (message.type === 'directoriesLoaded' || (message.type === 'directoryRejected' && message.path === directory.path)) {
          clearTimeout(timer);
          stop();
          if (message.type === 'directoryRejected') reject(new Error(message.reason ?? '被拒絕'));
          else resolve();
        }
      });
      app().sendToServer({ type: 'removeDirectory', path: directory.path });
    });

  // 清單是滑鼠移上去才開、移出去就關（pixel-agents 的 onMouseLeave／onPointerLeave）。選單掛在那一層裡面，
  // 滑鼠移到選單上才不算離開；找不到就掛在 body
  const MAX_HOST_HOPS = 12;
  const hasLeaveHandler = (el) => {
    const key = Object.keys(el).find((k) => k.startsWith('__reactProps$'));
    return Boolean(key && (el[key]?.onMouseLeave || el[key]?.onPointerLeave));
  };
  const menuHostOf = (row) => {
    const find = (el, hops) => (!el || hops > MAX_HOST_HOPS ? null : hasLeaveHandler(el) ? el : find(el.parentElement, hops + 1));
    return find(row, 0) ?? document.body;
  };
  // 祖先有 transform 時 position: fixed 會以它為準：放上去後量實際位置再補差距
  const placeAt = ({ menu, x, y }) => {
    const left = Math.min(x, window.innerWidth - menu.offsetWidth - 8);
    const top = Math.min(y, window.innerHeight - menu.offsetHeight - 8);
    Object.assign(menu.style, { left: `${left}px`, top: `${top}px` });
    const rect = menu.getBoundingClientRect();
    Object.assign(menu.style, { left: `${2 * left - rect.left}px`, top: `${2 * top - rect.top}px` });
  };

  const openDirectoryMenu = ({ directory, x, y, row }) => {
    closeMenu();
    const menu = Object.assign(document.createElement('div'), { id: MENU_ID });
    menu.setAttribute('role', 'menu');
    const title = Object.assign(document.createElement('div'), { className: 'pa-menu-title', textContent: directory.path, title: directory.path });
    const remove = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-danger', textContent: `🗑 從清單移除「${directory.name}」` });
    remove.title = '只從「+」的清單拿掉，資料夾和裡面的檔案不會被刪';
    remove.addEventListener('click', async () => {
      try {
        await removeDirectory(directory);
        closeMenu();
      } catch (error) {
        menu.replaceChildren(Object.assign(document.createElement('div'), { className: 'pa-menu-note', textContent: `移除失敗：${window.__paUi.friendlyError(error)}` }));
      }
    });
    const worktree = Object.assign(document.createElement('button'), { type: 'button', textContent: '⎇ 在獨立分支開 Claude…', title: '開一個 git worktree：新 agent 在自己的資料夾、自己的分支上改，不會跟其他 agent 互相蓋掉' });
    worktree.addEventListener('click', () => {
      closeMenu();
      window.__paWorktree?.launch({ directory });
    });
    menu.append(title, ...(window.__paWorktree ? [worktree] : []), remove);
    menuHostOf(row).append(menu);
    placeAt({ menu, x, y });
  };

  const onDirectoryContextMenu = (event) => {
    const row = event.target instanceof Element ? event.target.closest(DIRECTORY_ROW) : null;
    const directory = row && directoryOf(row);
    if (!directory?.path) return;
    event.preventDefault();
    event.stopPropagation();
    openDirectoryMenu({ directory, x: event.clientX, y: event.clientY, row });
  };

  const css = `
    #${MENU_ID} {
      position: fixed; z-index: 1000; min-width: 200px; max-width: 360px; padding: 6px 0; box-sizing: border-box; pointer-events: auto;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: system-ui, sans-serif; font-size: 13px;
    }
    #${MENU_ID} .pa-menu-title { padding: 2px 10px 6px; color: var(--color-text-muted, #ffffff80); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${MENU_ID} button { display: block; width: 100%; padding: 5px 10px; text-align: left; cursor: pointer; background: transparent; color: inherit; font: inherit; border: 0; }
    #${MENU_ID} button:hover { background: var(--color-panel-hover, #ffffff14); }
    #${MENU_ID} button.pa-danger { color: var(--color-status-error, #ff6b6b); }
    #${MENU_ID} .pa-menu-note { padding: 4px 10px; color: var(--color-status-error, #ff6b6b); white-space: normal; }
    .${BUTTON_CLASS} {
      align-self: flex-start; margin-top: 4px; padding: 2px 12px; cursor: pointer; font: inherit; font-size: 13px;
      background: var(--color-btn-bg, #2a2a3e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a);
    }
    .${BUTTON_CLASS}:hover { background: var(--color-panel-hover, #3a3a52); }
  `;

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener('contextmenu', onDirectoryContextMenu, true);
    // capture：要在視窗關掉（React 拿掉元素）之前讀到路徑
    document.addEventListener('click', onSaveClick, true);
    document.addEventListener('keydown', onSaveKey, true);
    // 點「最近的工作目錄」是 React 直接改 state，不會有 input 事件：等它畫完再比對
    ['input', 'click'].forEach((type) =>
      document.addEventListener(type, (event) => {
        const modal = event.target instanceof Element ? event.target.closest(MODAL) : null;
        // 在名稱欄打字（包括清空重打）不要被改回去
        if (modal && !event.target.matches(NAME_INPUT)) requestAnimationFrame(() => syncName(modal));
      }),
    );
    document.addEventListener('pointerdown', (event) => event.target instanceof Element && !event.target.closest(`#${MENU_ID}`) && closeMenu(), true);
    document.addEventListener('keydown', (event) => event.key === 'Escape' && closeMenu());
    const isScheduled = { value: false };
    new MutationObserver(() => {
      if (isScheduled.value) return;
      isScheduled.value = true;
      requestAnimationFrame(() => {
        isScheduled.value = false;
        ensureBrowseButton();
      });
    }).observe(document.body, { subtree: true, childList: true });
  };

  app().pickFolder = pickFolder;
  app().createFolder = createFolder;
  app().folderNameOf = folderNameOf;
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
