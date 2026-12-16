// 首頁（辦公室）工具列的「🗂 工作區」：先掀開工作區，再開 session。
// 按下去整個畫面切成「左：開 session 的選單｜右：工作區（Claude 做過的 HTML 頁面，點一個預覽）」，中間的線可以左右拖。
// 左邊選新對話或一個資料夾 → 在那裡開一個 Claude → 收起這個畫面，改成平常的「終端機｜工作區」，
// 右邊預覽中的頁面直接開在那個 session 的工作區（page-view.js 的 __paWorkspace.open）。寬度跟 session 的工作區共用同一個設定。
// 右邊固定三個分頁：📄 頁面｜🌐 瀏覽器｜🔌 公開網址。瀏覽器用一個共用的瀏覽器角色（browser.js 依 __paWorkspaceHome.slot() 把網頁放進來），
// 左邊開了 session 就交給那個 session（變成它專屬的，工作區停在同一個分頁）。
// 沒有 session 也能分享：右邊「🔗 分享」分享預覽中的頁面；「🔌 公開網址」分頁放 share-panel.js 那一塊（開著的網址、留言、Dev Tunnels 帳號、轉送連接埠）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const BUTTON_ID = 'pa-workspace-home-button';
  // 接在 🎭 後面（工具列：+ → 💬 → >_ → 🌐 → 🎭 → 🗂）
  const ANCHOR_BUTTON_ID = 'pa-bmad-button';
  const VIEW_ID = 'pa-workspace-home';
  // 跟 page-view.js 的工作區寬度共用
  const WIDTH_KEY = 'pixel-agents-app:pages-width';
  const DEFAULT_RATIO = 0.55;
  const MIN_PANE_WIDTH = 320;
  const SPLITTER_SIZE = 5;

  const app = () => window.__pixelAgentsApp;
  // 首頁工作區彈出的視窗（workspace_window.rs 的 ws-home）：只有右邊的工作區、撐滿整個視窗；seed 是彈出當下主視窗首頁的狀態。主視窗是 null
  const HOME_WS = window.__PA_WS_HOME ?? null;
  // mode：右邊顯示 pages（頁面）、browser（共用瀏覽器）或 share（公開網址，share-panel.js 那一塊）
  // browserId：首頁用的瀏覽器角色（關掉畫面也留著，下次再用）
  // isPopped：（主視窗）首頁的工作區開在獨立視窗
  const ui = { selectedPath: null, isLaunching: false, mode: 'pages', browserId: HOME_WS?.seed?.browserId ?? null, isBrowserOpening: false, isPopped: false };
  const OPEN_ATTRIBUTE = 'data-pa-home-open';

  const element = ({ tag = 'div', className = '', text = null, attributes = {} }) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    Object.entries(attributes).forEach(([name, value]) => node.setAttribute(name, value));
    return node;
  };

  const clamp = ({ value, min, max }) => Math.min(Math.max(value, min), max);
  const savedWidth = () => {
    const stored = Number(localStorage.getItem(WIDTH_KEY));
    return Number.isFinite(stored) && stored > 0 ? stored : null;
  };
  const rightWidthFor = (totalWidth) =>
    clamp({ value: savedWidth() ?? totalWidth * DEFAULT_RATIO, min: MIN_PANE_WIDTH, max: Math.max(MIN_PANE_WIDTH, totalWidth - MIN_PANE_WIDTH - SPLITTER_SIZE) });

  const close = () => {
    const view = document.getElementById(VIEW_ID);
    if (!view) return;
    window.__paShare?.unmount(view.querySelector('.pa-wh-share-host'));
    view.remove();
    document.body.removeAttribute(OPEN_ATTRIBUTE);
  };

  // ---- 共用瀏覽器 ----

  const browserApi = () => window.__paBrowserApi;
  const hasBrowser = () => ui.browserId != null && (browserApi()?.ids() ?? []).includes(ui.browserId);
  // 還沒有就開一個瀏覽器角色；開角色時 pixel-agents 會切到它，開好切回原本在看的
  const ensureBrowser = async () => {
    if (hasBrowser()) return ui.browserId;
    if (ui.isBrowserOpening || !browserApi()) return null;
    ui.isBrowserOpening = true;
    renderBrowserHost();
    const shownBefore = app().terminalState?.().shownAgentId ?? null;
    try {
      ui.browserId = await browserApi().launch();
      if (shownBefore != null && shownBefore !== ui.browserId) app().activateAgent?.(shownBefore);
      // 彈出的視窗開了瀏覽器：告訴主視窗的首頁，放回後接著用同一個
      if (HOME_WS) invoke('workspace_home_browser', { browser: ui.browserId }).catch(() => {});
      return ui.browserId;
    } catch {
      return null;
    } finally {
      ui.isBrowserOpening = false;
      renderBrowserHost();
    }
  };
  // 瀏覽器分頁的底：網頁（原生子視窗）直接蓋在上面；還沒開好時顯示說明
  function renderBrowserHost() {
    const host = document.querySelector(`#${VIEW_ID} .pa-wh-browser-host`);
    if (!host) return;
    host.textContent = hasBrowser() ? '' : ui.isBrowserOpening ? '正在開啟瀏覽器…' : browserApi() ? '' : '沒有內建瀏覽器';
  }
  // 給 browser.js：首頁開著時，只放首頁的瀏覽器（在瀏覽器分頁時），其他瀏覽器都藏起來。沒開著回 undefined
  const slot = () => {
    const view = document.getElementById(VIEW_ID);
    if (!view) return undefined;
    // 彈出了：首頁的瀏覽器在那個視窗，主視窗這裡不放
    if (ui.isPopped || ui.mode !== 'browser' || !hasBrowser()) return null;
    const box = view.querySelector('.pa-wh-browser-host').getBoundingClientRect();
    return { id: ui.browserId, claudeId: null, rect: { left: box.left, top: box.top, right: box.right, bottom: box.bottom, width: box.width, height: box.height } };
  };

  // ---- 開 session ----

  // 開好之後：收起這個畫面，把工作區（含正在預覽的頁面）交給新的 session
  const launchWith = async (start) => {
    if (ui.isLaunching) return;
    ui.isLaunching = true;
    const status = document.querySelector(`#${VIEW_ID} .pa-wh-status`);
    if (status) status.textContent = '開啟中…';
    try {
      const agentId = await start();
      const mode = ui.mode;
      // 首頁的瀏覽器交給這個 session（變成它專屬的），工作區停在同一個分頁；首頁彈出時瀏覽器在那個視窗，留著不交
      const handsOver = hasBrowser() && !ui.isPopped;
      if (handsOver) window.__paWorkspace?.adopt({ agentId, browserId: ui.browserId });
      if (handsOver) ui.browserId = null;
      close();
      window.__paWorkspace?.open({ agentId, path: ui.selectedPath });
      if (mode !== 'pages') window.__paWorkspace?.reveal({ agentId, mode });
    } catch (error) {
      if (status) status.textContent = `開不了：${error?.message ?? error}`;
    } finally {
      ui.isLaunching = false;
    }
  };
  const launchFolder = (directory) => launchWith(() => app().launchClaude({ directory, name: directory.name }));

  const sessionItem = ({ text, title = '', onClick }) => {
    const item = element({ tag: 'button', className: 'pa-wh-item', text, attributes: { type: 'button', title } });
    item.addEventListener('click', onClick);
    return item;
  };

  const renderLeft = () => {
    const left = element({ className: 'pa-wh-left' });
    const directories = app().launchDirectories?.() ?? [];
    left.append(
      element({ className: 'pa-wh-title', text: '在左邊開一個 session' }),
      sessionItem({ text: '💬 新對話（不用選資料夾）', onClick: () => launchWith(() => app().newChat()) }),
      ...directories.map((directory) => sessionItem({ text: `📁 ${directory.name}`, title: directory.path, onClick: () => launchFolder(directory) })),
      sessionItem({
        text: '📂 瀏覽其他資料夾…',
        onClick: async () => {
          const path = await app().pickFolder?.();
          if (path) launchFolder({ name: app().folderNameOf(path), path });
        },
      }),
      element({ className: 'pa-wh-status' }),
    );
    return left;
  };

  // ---- 右邊：頁面清單與預覽 ----

  // 分享按鈕：還沒分享就建立公開網址（share-panel.js 的流程），已經在分享就顯示網址
  const syncShareButton = (right) => {
    const button = right.querySelector('.pa-wh-share');
    const shared = ui.selectedPath ? window.__paShare?.sharedPage(ui.selectedPath) : null;
    button.hidden = !ui.selectedPath || !window.__paShare || ui.mode !== 'pages';
    button.textContent = shared ? '🔗 已分享（看網址）' : '🔗 分享';
  };

  const showPreview = async ({ right, path }) => {
    ui.selectedPath = path;
    syncShareButton(right);
    right.querySelectorAll('.pa-wh-page').forEach((row) => row.toggleAttribute('data-selected', row.title === path));
    const frame = right.querySelector('.pa-wh-frame');
    const page = await invoke('page_read', { path }).catch((error) => ({ html: `<p style="font:14px sans-serif">讀不到頁面：${String(error)}</p>` }));
    // 頁面是互動的：開 scripts 但不開 same-origin，碰不到小程式本身（同 page-view.js）
    if (ui.selectedPath === path) frame.srcdoc = page.html ?? '';
  };

  // ↗ 彈出：把預覽中的頁面、分頁、首頁的瀏覽器帶過去（公開網址面板留在主視窗）
  const popOut = () =>
    invoke('workspace_home_popout', { seed: { selectedPath: ui.selectedPath, mode: ui.mode === 'browser' ? 'browser' : 'pages', browserId: hasBrowser() ? ui.browserId : null } }).catch((error) => {
      const status = document.querySelector(`#${VIEW_ID} .pa-wh-hint`);
      if (status) status.textContent = `彈出視窗失敗：${window.__paUi.friendlyError(error)}`;
    });
  const popIn = () => invoke('workspace_home_popin').catch(() => {});

  // 主視窗：首頁的工作區開在獨立視窗時，右邊顯示這一塊
  const renderPoppedRight = () => {
    const right = element({ className: 'pa-wh-right pa-wh-popped' });
    const front = element({ tag: 'button', text: '🪟 叫到前面', attributes: { type: 'button' } });
    front.addEventListener('click', popOut);
    const back = element({ tag: 'button', text: '↙ 放回這裡', attributes: { type: 'button' } });
    back.addEventListener('click', popIn);
    const closeButton = element({ tag: 'button', text: '✕ 回辦公室', attributes: { type: 'button', title: '回辦公室（Esc）' } });
    closeButton.addEventListener('click', close);
    const actions = element({ className: 'pa-wh-popped-actions' });
    actions.append(front, back, closeButton);
    right.append(element({ text: '首頁的工作區（頁面＋瀏覽器）開在獨立視窗裡。' }), actions);
    return right;
  };

  const renderRight = () => {
    if (!HOME_WS && ui.isPopped) return renderPoppedRight();
    const right = element({ className: 'pa-wh-right' });
    const bar = element({ className: 'pa-wh-bar' });
    const closeButton = element({ tag: 'button', text: HOME_WS ? '↙ 放回' : '✕', attributes: { type: 'button', title: HOME_WS ? '放回主視窗（關掉這個視窗也一樣）' : '回辦公室（Esc）' } });
    closeButton.addEventListener('click', HOME_WS ? popIn : close);
    const popButton = element({ tag: 'button', text: '↗', attributes: { type: 'button', title: '彈出成獨立視窗（頁面＋瀏覽器；可以拖到別的螢幕）' } });
    popButton.addEventListener('click', popOut);
    popButton.hidden = Boolean(HOME_WS);
    const pagesTab = element({ tag: 'button', className: 'pa-wh-tab', text: '📄 頁面', attributes: { type: 'button' } });
    const browserTab = element({ tag: 'button', className: 'pa-wh-tab', text: '🌐 瀏覽器', attributes: { type: 'button', title: '內建瀏覽器；左邊開了 session 會交給那個 session' } });
    const shareTab = element({ tag: 'button', className: 'pa-wh-tab', text: '🔌 公開網址', attributes: { type: 'button', title: '開著的公開網址、訪客留言、Dev Tunnels 帳號、轉送本機連接埠' } });
    const shareButton = element({ tag: 'button', className: 'pa-wh-share', text: '🔗 分享', attributes: { type: 'button', title: '把這一頁變成公開網址，貼給別人就能看、也能留言給你' } });
    shareButton.addEventListener('click', async () => {
      if (!ui.selectedPath) return;
      await window.__paShare?.sharePage(ui.selectedPath);
      syncShareButton(right);
    });
    bar.append(pagesTab, browserTab, shareTab, element({ tag: 'span', className: 'pa-wh-hint' }), shareButton, popButton, closeButton);
    const body = element({ className: 'pa-wh-body' });
    const list = element({ className: 'pa-wh-list' });
    const frame = element({ tag: 'iframe', className: 'pa-wh-frame', attributes: { sandbox: 'allow-scripts', title: '頁面預覽' } });
    const shareHost = element({ className: 'pa-wh-share-host' });
    const browserHost = element({ className: 'pa-wh-browser-host' });
    body.append(list, frame, browserHost, shareHost);
    right.append(bar, body);
    const setMode = (mode) => {
      ui.mode = mode;
      pagesTab.toggleAttribute('data-active', mode === 'pages');
      browserTab.toggleAttribute('data-active', mode === 'browser');
      shareTab.toggleAttribute('data-active', mode === 'share');
      list.hidden = frame.hidden = mode !== 'pages';
      browserHost.hidden = mode !== 'browser';
      shareHost.hidden = mode !== 'share';
      if (mode === 'share') window.__paShare?.mount(shareHost);
      else window.__paShare?.unmount(shareHost);
      if (mode === 'browser') ensureBrowser();
      renderBrowserHost();
      syncShareButton(right);
    };
    right.setMode = setMode;
    pagesTab.addEventListener('click', () => setMode('pages'));
    browserTab.addEventListener('click', () => setMode('browser'));
    browserTab.hidden = !browserApi();
    shareTab.addEventListener('click', () => setMode('share'));
    // 彈出的視窗沒有公開網址面板（留在主視窗）
    shareTab.hidden = !window.__paShare || Boolean(HOME_WS);
    setMode('pages');
    const hint = bar.querySelector('.pa-wh-hint');
    // 右鍵選單（跟 page-view.js 的頁面選單同一套 __paGitMenu）：複製路徑、在資料夾中顯示、刪除
    const showRowMenu = ({ event, path }) => {
      event.preventDefault();
      const menu = window.__paGitMenu;
      if (!menu) return;
      menu.show({
        x: event.clientX,
        y: event.clientY,
        items: [
          { label: '複製路徑', onClick: async () => (hint.textContent = (await menu.copyText(path)) ? '已複製路徑' : '複製路徑失敗') },
          { label: '在資料夾中顯示', onClick: () => invoke('page_reveal', { path }).catch((error) => (hint.textContent = `無法開啟資料夾：${error}`)) },
          'separator',
          {
            label: '刪除（移到資源回收筒）',
            onClick: async () => {
              try {
                await invoke('page_delete', { path });
                hint.textContent = '已移到資源回收筒';
                // 刪掉的是正在預覽的那頁：清單重讀後改預覽最新的一頁
                if (ui.selectedPath === path) ui.selectedPath = null;
                loadList();
              } catch (error) {
                hint.textContent = `刪除失敗：${window.__paUi.friendlyError(error)}`;
              }
            },
          },
        ],
      });
    };
    const loadList = () => invoke('pages_list')
      .catch(() => [])
      .then((pages) => {
        list.replaceChildren(
          element({ className: 'pa-wh-title', text: pages.length > 0 ? `頁面（${pages.length}，最新在前）` : '還沒有頁面' }),
          ...pages.map((page) => {
            // title 要維持是路徑：showPreview 用它找出選到的那一列
            const row = element({ tag: 'button', className: 'pa-wh-page', attributes: { type: 'button', title: page.path } });
            row.append(element({ tag: 'span', className: 'pa-wh-page-title', text: page.title }));
            // 產生頁面的專案資料夾（pages.rs 記的）只顯示最後一段
            const folder = page.project?.split(/[\\/]/).filter(Boolean).pop();
            if (folder) row.append(element({ tag: 'span', className: 'pa-wh-page-project', text: `📁 ${folder}`, attributes: { title: page.project } }));
            row.addEventListener('click', () => showPreview({ right, path: page.path }));
            row.addEventListener('contextmenu', (event) => showRowMenu({ event, path: page.path }));
            // 拖進終端機給 Claude 讀（file-drop.js 認得 file:// 與絕對路徑）
            row.setAttribute('draggable', 'true');
            row.addEventListener('dragstart', (event) => {
              event.dataTransfer.effectAllowed = 'copy';
              event.dataTransfer.setData('text/uri-list', `file:///${page.path.replaceAll('\\', '/').replace(/^\//, '').split('/').map(encodeURIComponent).join('/').replace(/^([A-Za-z])%3A/, '$1:')}`);
              event.dataTransfer.setData('text/plain', page.path);
            });
            return row;
          }),
        );
        const selected = pages.find((page) => page.path === ui.selectedPath) ?? pages[0];
        if (selected) showPreview({ right, path: selected.path });
        else right.querySelector('.pa-wh-frame').srcdoc = '';
      });
    loadList();
    return right;
  };

  // ---- 版面 ----

  const layout = (view) => {
    const right = view.querySelector('.pa-wh-right');
    if (HOME_WS) return void (right.style.width = `${view.clientWidth}px`);
    right.style.width = `${rightWidthFor(view.clientWidth)}px`;
  };

  const makeSplitter = (view) => {
    const splitter = element({ className: 'pa-wh-splitter', attributes: { title: '拖曳調整寬度' } });
    splitter.addEventListener('pointerdown', (event) => {
      splitter.setPointerCapture(event.pointerId);
      splitter.dataset.dragging = 'true';
    });
    splitter.addEventListener('pointermove', (event) => {
      if (splitter.dataset.dragging !== 'true') return;
      const rect = view.getBoundingClientRect();
      const width = clamp({ value: rect.right - event.clientX, min: MIN_PANE_WIDTH, max: Math.max(MIN_PANE_WIDTH, rect.width - MIN_PANE_WIDTH - SPLITTER_SIZE) });
      view.querySelector('.pa-wh-right').style.width = `${width}px`;
    });
    splitter.addEventListener('pointerup', () => {
      delete splitter.dataset.dragging;
      localStorage.setItem(WIDTH_KEY, String(Math.round(view.querySelector('.pa-wh-right').getBoundingClientRect().width)));
    });
    return splitter;
  };

  const open = () => {
    close();
    Object.assign(ui, { selectedPath: null, mode: 'pages' });
    // 不用 role="dialog"：browser.js 看到對話框會把網頁凍住，首頁自己的瀏覽器分頁就不能用了
    const view = element({ attributes: { id: VIEW_ID, 'aria-label': '工作區' } });
    // 彈出的視窗只有右邊的工作區（開 session 的選單留在主視窗）
    if (HOME_WS) view.append(renderRight());
    else view.append(renderLeft(), makeSplitter(view), renderRight());
    document.body.append(view);
    document.body.setAttribute(OPEN_ATTRIBUTE, '');
    layout(view);
  };

  // ---- 工具列按鈕 ----

  const createButton = () => {
    const button = element({ tag: 'button', text: '🗂', attributes: { id: BUTTON_ID, type: 'button', title: '工作區：先看頁面，再在左邊開一個 session', 'aria-label': '工作區' } });
    button.addEventListener('click', open);
    return button;
  };
  // React 重畫整列時會被拿掉，再補回去
  const ensureButton = () => {
    const anchor = document.getElementById(ANCHOR_BUTTON_ID);
    if (!anchor || anchor.nextElementSibling?.id === BUTTON_ID) return;
    document.getElementById(BUTTON_ID)?.remove();
    anchor.after(createButton());
  };

  const css = `
    #${BUTTON_ID} {
      width: 52px; height: 52px; display: flex; align-items: center; justify-content: center;
      border: 2px solid var(--color-border, #4a4a6a); background: var(--color-btn-bg, #2a2a3e);
      color: var(--color-text, #ffffffe6); font: inherit; font-size: 20px; cursor: pointer; user-select: none;
    }
    #${BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${VIEW_ID} {
      position: fixed; inset: 0; z-index: 900; display: flex; background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
    }
    #${VIEW_ID}, #${VIEW_ID} * { font-family: "Segoe UI Variable Text", "Segoe UI", "PingFang TC", "Microsoft JhengHei UI", system-ui, sans-serif; }
    #${VIEW_ID} .pa-wh-left { flex: 1; min-width: ${MIN_PANE_WIDTH}px; display: flex; flex-direction: column; gap: 6px; padding: 24px; overflow: auto; box-sizing: border-box; }
    #${VIEW_ID} .pa-wh-title { font-size: 15px; color: var(--color-text-muted, #ffffff80); margin: 4px 0; }
    #${VIEW_ID} .pa-wh-item, #${VIEW_ID} .pa-wh-page {
      display: block; width: 100%; padding: 8px 12px; text-align: left; cursor: pointer; font-size: 15px; color: inherit;
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    #${VIEW_ID} .pa-wh-item:hover, #${VIEW_ID} .pa-wh-page:hover { background: var(--color-panel-hover, #3a3a52); }
    #${VIEW_ID} .pa-wh-page[data-selected] { border-color: var(--color-accent-bright, #8b7bff); background: var(--color-panel-hover, #3a3a52); }
    #${VIEW_ID} .pa-wh-status { color: var(--color-text-muted, #ffffff80); font-size: 14px; min-height: 20px; }
    #${VIEW_ID} .pa-wh-splitter { width: ${SPLITTER_SIZE}px; flex: none; cursor: col-resize; touch-action: none; background: color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent); }
    #${VIEW_ID} .pa-wh-splitter:hover, #${VIEW_ID} .pa-wh-splitter[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); }
    #${VIEW_ID} .pa-wh-right { flex: none; display: flex; flex-direction: column; min-width: ${MIN_PANE_WIDTH}px; }
    #${VIEW_ID} .pa-wh-bar { display: flex; align-items: center; gap: 10px; padding: 6px 10px; border-bottom: 1px solid var(--color-border, #4a4a6a); }
    #${VIEW_ID} .pa-wh-tab { padding: 2px 10px; }
    #${VIEW_ID} .pa-wh-bar .pa-wh-tab[data-active] { background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); color: #fff; }
    #${VIEW_ID} [hidden] { display: none !important; }
    #${VIEW_ID} .pa-wh-share-host { flex: 1; min-width: 0; display: flex; }
    #${VIEW_ID} .pa-wh-browser-host { flex: 1; min-width: 0; display: flex; align-items: center; justify-content: center; color: var(--color-text-muted, #ffffff80); }
    /* 首頁開著時，瀏覽器的網址列與「送給 Claude」列要浮在首頁上面（網頁本身是原生子視窗，本來就在最上面） */
    body[${OPEN_ATTRIBUTE}] #pa-browser-bar, body[${OPEN_ATTRIBUTE}] #pa-browser-composer { z-index: 950 !important; }
    #${VIEW_ID} .pa-wh-hint { flex: 1; font-size: 13px; color: var(--color-text-muted, #ffffff80); }
    #${VIEW_ID} .pa-wh-bar button { cursor: pointer; padding: 2px 10px; color: inherit; font: inherit; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${VIEW_ID} .pa-wh-body { flex: 1; min-height: 0; display: flex; }
    #${VIEW_ID} .pa-wh-list { width: 34%; min-width: 160px; overflow: auto; padding: 8px; display: flex; flex-direction: column; gap: 4px; box-sizing: border-box; border-right: 1px solid var(--color-border, #4a4a6a); }
    #${VIEW_ID} .pa-wh-list .pa-wh-page { font-size: 13px; padding: 6px 8px; display: flex; flex-direction: column; gap: 2px; }
    /* 清單很窄：專案資料夾放在標題下一行 */
    #${VIEW_ID} .pa-wh-page-title, #${VIEW_ID} .pa-wh-page-project { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${VIEW_ID} .pa-wh-page-project { font-size: 11px; color: var(--color-text-muted, #ffffff80); }
    #${VIEW_ID} .pa-wh-popped { flex: 1; align-items: center; justify-content: center; gap: 14px; padding: 24px; color: var(--color-text-muted, #ffffff80); text-align: center; }
    #${VIEW_ID} .pa-wh-popped-actions { display: flex; gap: 8px; }
    #${VIEW_ID} .pa-wh-popped button { cursor: pointer; padding: 6px 14px; font: inherit; color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${VIEW_ID} .pa-wh-frame { flex: 1; min-width: 0; border: 0; background: #fff; }
  `;

  // 彈出的視窗剛開時還沒收到 agent 清單：等到有了再切瀏覽器分頁，不然會以為帶過來的瀏覽器不在、又開一個新的
  const AGENTS_WAIT_MS = 200;
  const AGENTS_WAIT_TRIES = 50;
  const whenAgentsLoaded = (run, triesLeft = AGENTS_WAIT_TRIES) => {
    const isLoaded = (app()?.terminalState?.().agentIds?.length ?? 0) > 0;
    if (isLoaded || triesLeft <= 0) return run();
    setTimeout(() => whenAgentsLoaded(run, triesLeft - 1), AGENTS_WAIT_MS);
  };
  const menuCss = `
    .pa-git-menu { position: fixed; z-index: 1000; min-width: 200px; padding: 4px 0; font-size: 14px; user-select: none; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 1px solid var(--color-border, #4a4a6a); box-shadow: 0 4px 14px #0007; }
    .pa-git-menu button { display: block; width: 100%; padding: 5px 16px; cursor: pointer; text-align: left; font: inherit; color: inherit; background: transparent; border: 0; white-space: nowrap; }
    .pa-git-menu button:hover:not(:disabled), .pa-git-menu button:focus-visible { background: var(--color-panel-hover, #3a3a52); outline: none; }
    .pa-git-menu hr { margin: 4px 0; border: 0; border-top: 1px solid var(--color-border, #4a4a6a); }
  `;

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    document.addEventListener('keydown', (event) => !HOME_WS && event.key === 'Escape' && document.getElementById(VIEW_ID) && !document.querySelector('#pa-share-dialog') && close());
    // 主視窗開著首頁時換掉右邊那一塊（彈出／放回）
    const rerenderRight = () => {
      const view = document.getElementById(VIEW_ID);
      if (!view) return;
      window.__paShare?.unmount(view.querySelector('.pa-wh-share-host'));
      view.querySelector('.pa-wh-right')?.replaceWith(renderRight());
      layout(view);
    };
    window.__paWorkspaceHome = {
      slot,
      isOpen: () => Boolean(document.getElementById(VIEW_ID)),
      // 首頁的工作區彈出／放回（workspace_window.rs 通知）
      setPopped: (isPopped) => {
        ui.isPopped = isPopped;
        if (!isPopped) ui.mode = 'pages';
        rerenderRight();
      },
      // 彈出的視窗開了瀏覽器：主視窗記著，放回後接著用
      syncBrowser: (browserId) => {
        ui.browserId = browserId;
      },
      // 在首頁的瀏覽器分頁打開網址（分享時登入 GitHub 用）
      openUrl: async (url) => {
        document.querySelector(`#${VIEW_ID} .pa-wh-right`)?.setMode('browser');
        const browserId = await ensureBrowser();
        if (browserId == null) throw new Error('開不了瀏覽器');
        await invoke('browser_tab_new', { id: browserId, url });
      },
    };
    window.addEventListener('resize', () => {
      const view = document.getElementById(VIEW_ID);
      if (view) layout(view);
    });
    if (HOME_WS) {
      // 彈出的視窗：一開就是工作區，接著用主視窗的預覽與分頁；右鍵選單補樣式（主視窗由 git.js 套上）
      document.head.append(Object.assign(document.createElement('style'), { textContent: menuCss }));
      open();
      ui.selectedPath = HOME_WS.seed?.selectedPath ?? null;
      if (HOME_WS.seed?.mode === 'browser') whenAgentsLoaded(() => document.querySelector(`#${VIEW_ID} .pa-wh-right`)?.setMode('browser'));
      return;
    }
    invoke('workspace_popped')
      .then(({ home }) => home && window.__paWorkspaceHome.setPopped(true))
      .catch(() => {});
    let isScheduled = false;
    new MutationObserver(() => {
      if (isScheduled) return;
      isScheduled = true;
      requestAnimationFrame(() => {
        isScheduled = false;
        ensureButton();
      });
    }).observe(document.body, { subtree: true, childList: true });
    ensureButton();
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
