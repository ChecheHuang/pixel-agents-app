// 辦公室右側的動作面板：按一下讓小人做可愛動作，不會叫 agent 做事。
// 對象是辦公室裡選到的小人，沒選就是正在看終端機的那位。面板可收合，也能在「辦公室互動設定」整個關掉。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const ROOT_ID = 'pa-office-actions';
  const COLLAPSED_KEY = 'pixel-agents-app:office-action-panel-collapsed';
  const MIN_OFFICE_PX = 360;
  const CHECK_MS = 2000;
  const CHECK_IDLE_MS = 30_000;
  const TOAST_MS = 1800;
  // 集合時站在目標旁邊：由近到遠試這些格子
  const AROUND = [[-1, 0], [1, 0], [0, 1], [-1, 1], [1, 1], [0, -1], [-2, 0], [2, 0], [0, 2], [-2, 1], [2, 1], [-1, 2], [1, 2]];

  const officeState = () => window.__pixelAgents?.getOffice()?.officeState;
  const motion = (kind) => ({ office, id }) => office.playMotion(id, kind) || '牠正在忙，等一下再叫。';
  const skit = (kind) => ({ office }) => {
    office.stopSkit();
    return office.startSkit(kind) || (kind === 'busy' ? '現在演不起來：要兩個閒著、坐定的小人。' : '現在演不起來：要一個在忙、一個閒著。');
  };
  const gather = ({ office, id }) => {
    const target = office.characters.get(id);
    const others = office.getCharacters().filter((ch) => ch.id !== id && !ch.isSubagent && !ch.isActive);
    if (!others.length) return '沒有其他閒著的小人。';
    office.stopSkit();
    const free = AROUND.map(([col, row]) => ({ col: target.tileCol + col, row: target.tileRow + row }));
    others.forEach((ch) => {
      // 走得過去的第一格就是牠的，別人不再用
      const index = free.findIndex(({ col, row }) => office.walkToTile(ch.id, col, row));
      if (index >= 0) free.splice(index, 1);
    });
    return true;
  };

  const ACTIONS = [
    { icon: '🦘', title: '跳一下', run: motion('hop') },
    { icon: '☕', title: '喝咖啡', run: motion('coffee') },
    { icon: '🙆', title: '伸懶腰', run: motion('stretch') },
    { icon: '🎉', title: '應援', run: motion('cheer') },
    { icon: '🎾', title: '丟球', isShown: () => window.__paOfficeBall?.canThrow(), run: ({ office }) => (window.__paOfficeBall.throwBall({ agentId: office.selectedAgentId }), true) },
    { icon: '📣', title: '集合', run: gather },
    { icon: '💼', title: '裝忙', run: skit('busy') },
    { icon: '👀', title: '偷看', run: skit('peek') },
  ];

  const app = () => window.__pixelAgentsApp;
  const targetOf = (office) => {
    const shown = app().terminalState().shownAgentId;
    const ids = [office.selectedAgentId, shown, ...office.getCharacters().filter((ch) => !ch.isSubagent && !ch.isActive).map((ch) => ch.id)];
    return ids.find((id) => id != null && office.characters.has(id));
  };

  // 小窗裡的那排按鈕：只有圖示，滑鼠移到小窗上才出現
  const WINDOW_ID = 'pa-office-actions-window';
  const WINDOW_STYLE = `#${WINDOW_ID}{position:absolute;left:50%;bottom:6px;transform:translateX(-50%);z-index:20;display:flex;gap:1px;padding:2px;border-radius:8px;border:2px solid var(--color-border,#444);background:var(--color-bg,#1e1e2e);white-space:nowrap;opacity:0;pointer-events:none;cursor:default}
    [data-testid="office-window"]:hover #${WINDOW_ID}{opacity:1;pointer-events:auto}
    #${WINDOW_ID} button{min-width:0!important;padding:2px 4px!important}
    #${WINDOW_ID} button span+span{display:none}`;

  const toast = (text, rootId = ROOT_ID) => {
    const root = document.getElementById(rootId) ?? window.__paOfficePopup?.document.getElementById(rootId);
    if (!root) return;
    const node = Object.assign(document.createElement('div'), { textContent: text });
    const place = rootId === ROOT_ID ? 'right:calc(100% + 8px);top:50%;transform:translateY(-50%)' : 'left:50%;bottom:calc(100% + 6px);transform:translateX(-50%)';
    node.style.cssText = `position:absolute;${place};padding:5px 12px;border-radius:12px;background:#fff;color:#222;border:2px solid #222;font:13px var(--pa-font);white-space:nowrap;pointer-events:none;`;
    root.append(node);
    setTimeout(() => node.remove(), TOAST_MS);
  };

  const run = (action, rootId) => {
    const office = officeState();
    const id = office && targetOf(office);
    if (id == null) return toast('辦公室裡還沒有小人，先開一個 agent。', rootId);
    const result = action.run({ office, id });
    if (typeof result === 'string') toast(result, rootId);
    return undefined;
  };

  const isCollapsed = () => localStorage.getItem(COLLAPSED_KEY) === 'true';
  const makeButton = ({ icon, title, onClick }) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.title = title;
    button.innerHTML = `<span style="font-size:17px">${icon}</span><span style="font-size:11px">${title}</span>`;
    button.style.cssText = 'display:flex;flex-direction:column;align-items:center;gap:1px;min-width:46px;padding:4px 4px;border:0;border-radius:8px;background:transparent;color:var(--color-text,#eee);cursor:pointer;font-family:var(--pa-font);';
    button.addEventListener('mouseenter', () => (button.style.background = 'rgba(255,255,255,0.12)'));
    button.addEventListener('mouseleave', () => (button.style.background = 'transparent'));
    button.addEventListener('click', onClick);
    return button;
  };

  const fill = (root) => {
    const toggle = () => {
      localStorage.setItem(COLLAPSED_KEY, String(!isCollapsed()));
      fill(root);
    };
    if (isCollapsed()) return root.replaceChildren(makeButton({ icon: '🐾', title: '動作', onClick: toggle }));
    return root.replaceChildren(
      ...shownActions().map((action) => makeButton({ icon: action.icon, title: action.title, onClick: () => run(action) })),
      makeButton({ icon: '▸', title: '收合', onClick: toggle }),
    );
  };

  const shownActions = () => ACTIONS.filter((action) => action.isShown?.() ?? true);
  const syncWindow = () => {
    // 小窗在 app 裡或彈出的視窗裡
    const doc = window.__paOfficePopup?.document ?? document;
    const host = doc.querySelector('[data-testid="office-window"]');
    const current = doc.getElementById(WINDOW_ID);
    if (!host || !window.__paOfficeFun.isOn('actionPanel')) return current?.remove();
    const key = String(Boolean(window.__paOfficeBall?.canThrow()));
    if (current && current.parentElement === host && current.dataset.key === key) return undefined;
    const root = current ?? document.createElement('div');
    root.id = WINDOW_ID;
    root.dataset.key = key;
    // 按按鈕不要變成拖小窗
    ['pointerdown', 'mousedown'].forEach((type) => (root[`on${type}`] = (event) => event.stopPropagation()));
    root.replaceChildren(...shownActions().map((action) => makeButton({ icon: action.icon, title: action.title, onClick: () => run(action, WINDOW_ID) })));
    if (root.parentElement !== host) host.append(root);
    return undefined;
  };

  // 辦公室看得到、開關開著才放；丟球那顆跟著有沒有寵物出現
  const sync = () => {
    syncWindow();
    const container = app()?.officeView?.()?.container;
    const current = document.getElementById(ROOT_ID);
    const isShown = Boolean(container) && container.clientWidth >= MIN_OFFICE_PX && window.__paOfficeFun.isOn('actionPanel');
    if (!isShown) return current?.remove();
    const key = `${isCollapsed()}:${Boolean(window.__paOfficeBall?.canThrow())}`;
    if (current && current.parentElement === container && current.dataset.key === key) return undefined;
    const root = current ?? document.createElement('div');
    root.id = ROOT_ID;
    root.dataset.key = key;
    root.style.cssText = 'position:absolute;right:10px;top:50%;transform:translateY(-50%);z-index:30;display:flex;flex-direction:column;gap:2px;padding:3px;border-radius:10px;border:2px solid var(--color-border,#444);background:var(--color-bg,#1e1e2e);white-space:nowrap;';
    // 按面板不要當成按到底下的辦公室（選人、拖畫面）
    ['pointerdown', 'mousedown', 'contextmenu'].forEach((type) => (root[`on${type}`] = (event) => event.stopPropagation()));
    fill(root);
    if (root.parentElement !== container) container.append(root);
    return undefined;
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: WINDOW_STYLE }));
    window.__paOnUiChange({ task: sync, pollMs: CHECK_MS, idleMs: CHECK_IDLE_MS });
    window.__paOfficeFun.onChange(sync);
    // 收起終端機、換版面時馬上跟上，不等下一次週期
    window.__paOnDomChange(sync);
  };
  if (document.readyState === 'complete') start();
  else window.addEventListener('load', start, { once: true });
})();
