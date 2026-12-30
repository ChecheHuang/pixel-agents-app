// 辦公室角色的疊加資訊：
// - 頭上的「等你」圖示。「?」：AskUserQuestion、計畫等你核准（ExitPlanMode），pixel-agents 原本沒有任何標示；
//   「!」：等你核准權限，原本的小泡泡不明顯，換成同一套會跳動的泡泡蓋在上面
// - 名字：每個 agent 可以自己取（終端機上方的名字、或右鍵頭像卡片）。名字由 server 存（~/.pixel-agents/display-names.json，
//   以 sessionId 為 key，見 crates/server 的 persistence/display_names.rs），經 /ws 讀寫：改名送 renameAgent，名字變了 server 廣播 agentNames。
//   MCP 也從 server 讀同一份，不必再把名字寫成檔案給它。
//   顯示（卡片下方、終端機上方、人物腳下、左邊對話清單）由 pixel-agents 自己畫：這裡只把名字交給它（window.__pixelAgents.setDisplayNames），
//   改名的小輸入框也在這裡（setRenameHandler）
// - 小程式外面開的 agent（VS Code、其他終端機）沒有終端機：點它、或在終端機畫面點它的頭像時跳提示說明
// - 辦公室裡的人物和右上角頭像單擊就進終端機（pixel-agents 原本的行為）
// 資料直接讀 pixel-agents 疊加層元件的 props（officeState、agentTools），座標換算照它的 wd() 算
// 測試：node --test src/agent-status.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  const SESSION_KEY_PREFIX = 'session:';
  // server 的 agentNames → agentId 對名字（沒取名的是空字串）
  const namesByAgent = (message) =>
    new Map(Object.entries(message?.agents ?? {}).map(([agentId, entry]) => [Number(agentId), { name: entry?.name ?? '', isChosen: entry?.chosen === true }]));
  // 舊版 localStorage 的名字（key 是 session:<id> 或這一輪的暫時 key）→ 給 server 的 importAgentNames。暫時 key 對不到 session，丟掉
  const legacySessionNames = ({ names, chosen }) =>
    Object.fromEntries(
      Object.entries(names ?? {})
        .filter(([key, name]) => key.startsWith(SESSION_KEY_PREFIX) && typeof name === 'string' && name.trim())
        .map(([key, name]) => [key.slice(SESSION_KEY_PREFIX.length), { name, chosen: chosen?.[key] === true }]),
    );
  if (typeof module === 'object' && module.exports) {
    module.exports = { namesByAgent, legacySessionNames };
    return;
  }

  const OFFICE_CANVAS = '[data-testid="office-canvas"]';
  // pixel-agents 疊加層的外框；它的父元素就是座標換算用的容器（containerRef）
  const OVERLAY_HOST = ':scope > .absolute.inset-0.z-0.pointer-events-none';
  const NAME_MAX_LENGTH = 20;
  // 點到外部 agent 的小人（第一下只選取）：說明再點一下會叫出它所在的視窗（agent-control.js 的第二下交給 openExternalAgent）
  const EXTERNAL_HINT = '這個 agent 是在小程式外面開的（例如 VS Code、其他終端機）。再點一下叫出它所在的視窗';

  const QUESTION_STATUSES = new Set(['等你回答', '使用 ExitPlanMode']);
  // 世界座標：一格 16px；角色腳底在 y，泡泡底部對齊 pixel-agents 原本泡泡的位置
  const TILE_PX = 16;
  const BUBBLE_BOTTOM_OFFSET = 24;
  const TYPING_OFFSET = 10;
  const LAYER_CLASS = 'pa-status-layer';
  const HINT_MS = 3500;
  // 泡泡每秒約 30 次
  const BUBBLE_FRAME_MS = 1000 / 30;
  // 泡泡的迴圈停下來之後多久看一次要不要重新開始：畫面有變動訊號時最快這麼久一次，沒訊號時的保底（見 ticker.js 的 __paOnUiChange）
  const LOOP_WAKE_MS = 250;
  const LOOP_WAKE_IDLE_MS = 1000;
  // 提示被用量條擋到、往下移時，跟用量條之間留的距離
  const HINT_GAP = 8;

  // 11×12 的像素泡泡：o 外框、w 底色、g 符號、空格透明
  const BUBBLE_ROWS = {
    question: [
      '  ooooooo  ',
      ' owwwwwwwo ',
      'owwwgggwwwo',
      'owwgwwwgwwo',
      'owwwwwgwwwo',
      'owwwwgwwwwo',
      'owwwwwwwwwo',
      'owwwwgwwwwo',
      ' owwwwwwwo ',
      '  oooowooo ',
      '     owo   ',
      '      o    ',
    ],
    permission: [
      '  ooooooo  ',
      ' owwwwwwwo ',
      'owwwwgwwwwo',
      'owwwwgwwwwo',
      'owwwwgwwwwo',
      'owwwwgwwwwo',
      'owwwwwwwwwo',
      'owwwwgwwwwo',
      ' owwwwwwwo ',
      '  oooowooo ',
      '     owo   ',
      '      o    ',
    ],
  };
  const BUBBLE_W = 11;
  const BUBBLE_H = 12;
  const GLYPH_COLORS = {
    question: 'var(--color-accent-bright, #8060ff)',
    permission: 'var(--color-status-permission, #f0a020)',
  };

  const bubbleSvg = (kind) => {
    const fills = { o: 'var(--color-bg-dark, #181828)', w: '#ffffff', g: GLYPH_COLORS[kind] };
    const rects = BUBBLE_ROWS[kind].flatMap((row, y) =>
      [...row].flatMap((cell, x) =>
        fills[cell] ? [`<rect x="${x}" y="${y}" width="1" height="1" fill="${fills[cell]}"/>`] : [],
      ),
    );
    return `<svg viewBox="0 0 ${BUBBLE_W} ${BUBBLE_H}" width="100%" height="100%" shape-rendering="crispEdges" aria-hidden="true">${rects.join('')}</svg>`;
  };

  const STYLE = `
    .${LAYER_CLASS} { position: absolute; inset: 0; pointer-events: none; z-index: 1; overflow: hidden; }
    .${LAYER_CLASS} .pa-status-bubble { position: absolute; animation: pa-status-bob 0.9s step-end infinite; }
    @keyframes pa-status-bob { 0%, 100% { transform: translateY(0); } 50% { transform: translateY(calc(var(--pa-px) * -1)); } }
    #pa-rename-popover {
      position: fixed; z-index: 1000; padding: 8px; display: flex; flex-direction: column; gap: 6px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); font-size: 13px;
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #pa-rename-popover input {
      width: 200px; padding: 4px 6px; font: inherit; font-size: 14px; color: inherit;
      background: var(--color-bg-dark, #181828); border: 2px solid var(--color-border, #4a4a6a); outline: none;
    }
    #pa-rename-popover input:focus { border-color: var(--color-accent-bright, #8060ff); }
    #pa-rename-popover .pa-rename-hint { color: var(--color-text-muted, #ffffff80); font-size: 12px; }
    .pa-status-hint {
      position: absolute; top: 12px; left: 50%; transform: translateX(-50%); max-width: 80%;
      padding: 6px 10px; font-size: 14px; line-height: 1.4; text-align: center;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
  `;

  const officeContainer = () => {
    const canvas = document.querySelector(OFFICE_CANVAS);
    const host = (el) => (el && el.querySelector(OVERLAY_HOST) ? el : el?.parentElement && host(el.parentElement));
    return canvas ? host(canvas.parentElement) || null : null;
  };

  // 辦公室疊加層要的資料（officeState、agents、agentTools、zoom、panRef），從接口組出來
  const overlayPropsOf = () => {
    const office = window.__pixelAgents?.getOffice();
    const state = window.__pixelAgents?.getState();
    if (!office || !state) return null;
    // pan 是「問的當下」才讀的值，所以每次都重新組，不能快取
    return { officeState: office.officeState, agents: state.agentIds, agentTools: state.agentTools, zoom: office.zoom, panRef: { current: office.pan } };
  };

  const app = () => window.__pixelAgentsApp;

  // 辦公室畫面真的看得到：視窗在前景、畫布有大小，而且沒被終端機、🗂 工作區等蓋住（中央或左上四分之一點打到的是辦公室自己的元素）
  // 泡泡與小怪獸（pets.js）每格畫面各問一次，每次都要量版面、查那一點打到誰：答案沿用一小段時間。
  // 辦公室剛被蓋住時會多畫這麼久（在底下，看不到）；被蓋住的期間沒有人每格來問，回來時問到的一定是新的
  const VISIBILITY_REUSE_MS = 100;
  const lastVisibility = { container: null, at: -Infinity, isVisible: false };
  const isOfficeHit = (container) => {
    const rect = container.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return false;
    const isOwnAt = ({ x, y }) => container.contains(document.elementFromPoint(x, y));
    return [
      { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 },
      { x: rect.left + rect.width / 4, y: rect.top + rect.height / 4 },
    ].some(isOwnAt);
  };
  const isOfficeVisible = (container) => {
    if (document.hidden || !container) return false;
    const now = performance.now();
    if (lastVisibility.container === container && now - lastVisibility.at < VISIBILITY_REUSE_MS) return lastVisibility.isVisible;
    Object.assign(lastVisibility, { container, at: now, isVisible: isOfficeHit(container) });
    return lastVisibility.isVisible;
  };
  const terminalAgentIds = () => app().terminalState().agentIds;

  // ---- 名字 ----

  // server 給的名字：agentId → { name, isChosen }；sessions 是使用者自己取的 session 名字（左邊對話清單用）
  const names = { agents: new Map(), sessions: {} };
  const sendToServer = (message) => {
    try {
      app().sendToServer(message);
      return true;
    } catch {
      // 還沒連上：名字等連上後的 agentNames 再補，不必重送
      return false;
    }
  };
  // 舊版把名字存在 localStorage；第一次收到 agentNames（代表 server 認得這組訊息）時交給 server（只補它還沒有的），送出才刪
  const LEGACY_NAMES_KEY = 'pixel-agents-app:agent-names';
  const LEGACY_CHOSEN_KEY = 'pixel-agents-app:agent-names-chosen';
  const readLegacy = (key) => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {};
    } catch {
      return {};
    }
  };
  const migrateLegacyNames = () => {
    if (localStorage.getItem(LEGACY_NAMES_KEY) === null && localStorage.getItem(LEGACY_CHOSEN_KEY) === null) return;
    const sessions = legacySessionNames({ names: readLegacy(LEGACY_NAMES_KEY), chosen: readLegacy(LEGACY_CHOSEN_KEY) });
    if (Object.keys(sessions).length > 0 && !sendToServer({ type: 'importAgentNames', sessions })) return;
    localStorage.removeItem(LEGACY_NAMES_KEY);
    localStorage.removeItem(LEGACY_CHOSEN_KEY);
  };
  const applyAgentNames = (message) => {
    names.agents = namesByAgent(message);
    names.sessions = message.sessions ?? {};
    migrateLegacyNames();
    scheduleDisplayNames();
  };
  // agent 增減時 server 不主動送名字：看到 agentCreated／existingAgents 再問（同一輪的多則合併成一次）
  const nameRequest = { isScheduled: false };
  const requestNames = () => {
    if (nameRequest.isScheduled) return;
    nameRequest.isScheduled = true;
    queueMicrotask(() => {
      nameRequest.isScheduled = false;
      sendToServer({ type: 'requestAgentNames' });
    });
  };
  const nameOf = (agentId) => names.agents.get(agentId)?.name ?? '';
  // 先在畫面上換掉（server 的 agentNames 回來為準）。isChosen 沒給＝沿用原本的：程式自動取名不會洗掉「自己取的」標記
  const rename = ({ agentId, name, isChosen }) => {
    const trimmed = name.trim().slice(0, NAME_MAX_LENGTH);
    const isNowChosen = Boolean(trimmed) && (isChosen ?? names.agents.get(agentId)?.isChosen ?? false);
    names.agents = new Map(names.agents).set(agentId, { name: trimmed, isChosen: isNowChosen });
    scheduleDisplayNames();
    sendToServer({ type: 'renameAgent', id: agentId, name: trimmed, ...(isChosen === undefined ? {} : { chosen: isChosen }) });
  };
  const setName = ({ agentId, name }) => rename({ agentId, name });

  const closeRename = () => document.getElementById('pa-rename-popover')?.remove();
  // 取名的小輸入框（agent 名字、專案名稱共用，見 conversation-delete.js）：hints 是輸入框下面的說明，一行一個
  const openNamePopover = ({ anchor, value, placeholder, hints, maxLength = NAME_MAX_LENGTH, onSave }) => {
    closeRename();
    const popover = document.createElement('div');
    popover.id = 'pa-rename-popover';
    const input = document.createElement('input');
    input.value = value;
    input.maxLength = maxLength;
    input.placeholder = placeholder;
    const hintLines = hints.map((text) => Object.assign(document.createElement('div'), { className: 'pa-rename-hint', textContent: text }));
    popover.append(input, ...hintLines);
    // 點視窗其他地方算儲存；Esc 取消時先標記，避免 blur 又存一次
    const isCancelled = { value: false };
    const save = () => {
      if (!isCancelled.value) onSave(input.value);
      closeRename();
    };
    input.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Enter' && !event.isComposing) save();
      if (event.key !== 'Escape') return;
      isCancelled.value = true;
      closeRename();
    });
    input.addEventListener('blur', save);
    popover.addEventListener('mousedown', (event) => event.stopPropagation());
    document.body.appendChild(popover);
    const rect = anchor.getBoundingClientRect();
    const left = Math.min(rect.left, window.innerWidth - popover.offsetWidth - 8);
    popover.style.left = `${Math.max(8, left)}px`;
    popover.style.top = `${rect.bottom + 4}px`;
    input.focus();
    input.select();
  };
  // 使用者自己取名：記下「這是自己取的」（左邊對話清單只換成這種名字）；清空就是拿掉名字
  const chooseName = ({ agentId, name }) => rename({ agentId, name, isChosen: true });
  // 卡片、改名框顯示的資料夾。
  // 外部 agent：server 給的資料夾名只取路徑最後一個「-」之後（pixel-agents-app → app），不能用；
  // 改用對話清單裡它那一筆所在的資料夾（agent-info.js 的 conversationFolderOf），清單裡沒有就不顯示
  const folderOf = (agentId) => (isExternalAgent(agentId) ? app().conversationFolderOf?.(agentId) ?? '' : app().directoryNameOf?.(agentId) ?? '');
  const openRename = ({ agentId, anchor }) => {
    const folder = folderOf(agentId);
    openNamePopover({
      anchor,
      value: nameOf(agentId),
      placeholder: '幫這個 agent 取名字',
      // 改名時知道自己在改哪一個：名字跟資料夾是兩回事，改名字不會動到資料夾
      hints: [...(folder ? [`資料夾：${folder}`] : []), 'Enter 儲存、Esc 取消；清空就是拿掉名字'],
      onSave: (name) => chooseName({ agentId, name }),
    });
  };

  // 同 pixel-agents 的 wd()：畫布置中＋平移，再除以 devicePixelRatio 回到 CSS px
  const screenMapper = ({ container, props }) => {
    const dpr = window.devicePixelRatio || 1;
    const rect = container.getBoundingClientRect();
    const layout = props.officeState.getLayout();
    const zoom = props.zoom;
    const pan = props.panRef.current ?? { x: 0, y: 0 };
    const offsetX = Math.floor((Math.round(rect.width * dpr) - layout.cols * TILE_PX * zoom) / 2) + Math.round(pan.x);
    const offsetY = Math.floor((Math.round(rect.height * dpr) - layout.rows * TILE_PX * zoom) / 2) + Math.round(pan.y);
    return {
      x: (worldX) => (offsetX + worldX * zoom) / dpr,
      y: (worldY) => (offsetY + worldY * zoom) / dpr,
      px: zoom / dpr,
      // 視窗座標 → 世界座標，給 officeState.getCharacterAt 用
      toWorld: ({ clientX, clientY }) => ({
        x: ((clientX - rect.left) * dpr - offsetX) / zoom,
        y: ((clientY - rect.top) * dpr - offsetY) / zoom,
      }),
    };
  };

  const isUnfinished = (tool) => !tool.done;
  // 問問題時 Claude Code 也會發權限通知，「?」要優先，不然永遠被「!」蓋掉
  const statusOf = ({ character, tools }) => {
    if (tools.some((t) => isUnfinished(t) && QUESTION_STATUSES.has(t.status))) return 'question';
    if (tools.some((t) => isUnfinished(t) && t.permissionWait)) return 'permission';
    // 回答完問題後約 1～2 秒，問題那一步已結束、權限泡泡還沒清（實測）；這時不算等核准，不然會誤跳「需要你核准」
    const isStaleBubble = tools.length > 0 && !tools.some(isUnfinished);
    if (character.bubbleType === 'permission' && !isStaleBubble) return 'permission';
    return null;
  };

  const layerOf = (container) => {
    const existing = container.querySelector(`:scope > .${LAYER_CLASS}`);
    if (existing) return existing;
    const layer = document.createElement('div');
    layer.className = LAYER_CLASS;
    container.appendChild(layer);
    return layer;
  };

  const bubbles = new Map();
  // 正在等使用者回應的 agent（給系統通知用）：kind 是 'question'（問問題）或 'permission'（等權限）
  const waitingAgents = () => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    if (!props) return [];
    return [...props.officeState.characters.values()]
      .map((character) => ({
        agentId: character.id,
        kind: statusOf({ character, tools: props.agentTools?.[character.id] ?? [] }),
      }))
      .filter(({ kind }) => kind)
      .map(({ agentId, kind }) => ({ agentId, kind, name: displayNameOf(agentId) }));
  };

  // 辦公室裡每個 agent（不含 subagent）的狀態：'question'／'permission'（在等你）、'limited'（等額度重置）、'working'、'idle'。
  // 收件匣「全部 agent」與手機連線（lan.js）共用
  const PERCENT = 100;
  const agentSummaries = () => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    if (!props) return [];
    return [...props.officeState.characters.values()]
      .filter((character) => !character.isSubagent)
      .map((character) => ({
        agentId: character.id,
        status: statusOf({ character, tools: props.agentTools?.[character.id] ?? [] }) ?? (character.usageLimit ? 'limited' : character.isActive ? 'working' : 'idle'),
        name: displayNameOf(character.id),
        isExternal: isExternalAgent(character.id),
        context: character.maxContextTokens ? Math.round((character.contextTokens / character.maxContextTokens) * PERCENT) : null,
      }));
  };

  const renderBubbles = () => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    if (!props) return;
    const shown = [...props.officeState.characters.values()]
      .map((character) => ({ character, kind: statusOf({ character, tools: props.agentTools?.[character.id] ?? [] }) }))
      .filter(({ kind }) => kind);
    // 沒有人在等、畫面上也沒有泡泡要收（平常都是這樣）：不必找疊加層、量版面
    if (shown.length === 0 && bubbles.size === 0) return;
    const layer = layerOf(container);
    const map = screenMapper({ container, props });

    const shownIds = new Set(shown.map(({ character }) => character.id));
    [...bubbles.keys()].filter((id) => !shownIds.has(id) || !layer.contains(bubbles.get(id))).forEach((id) => {
      bubbles.get(id).remove();
      bubbles.delete(id);
    });

    shown.forEach(({ character, kind }) => {
      const el = bubbles.get(character.id) ?? document.createElement('div');
      if (!bubbles.has(character.id)) {
        el.className = 'pa-status-bubble';
        layer.appendChild(el);
        bubbles.set(character.id, el);
      }
      if (el.dataset.kind !== kind) {
        el.dataset.kind = kind;
        el.innerHTML = bubbleSvg(kind);
      }
      const lift = character.state === 'type' ? TYPING_OFFSET : 0;
      const width = BUBBLE_W * map.px;
      const height = BUBBLE_H * map.px;
      const bottom = map.y(character.y + lift - BUBBLE_BOTTOM_OFFSET) - map.px;
      Object.assign(el.style, {
        left: `${map.x(character.x) - width / 2}px`,
        top: `${bottom - height}px`,
        width: `${width}px`,
        height: `${height}px`,
      });
      el.style.setProperty('--pa-px', `${map.px}px`);
    });
  };

  const showHint = ({ host, message }) => {
    if (!host) return;
    host.querySelector(':scope > .pa-status-hint')?.remove();
    const hint = document.createElement('div');
    hint.className = 'pa-status-hint';
    hint.style.zIndex = '30';
    hint.textContent = message;
    host.appendChild(hint);
    // 終端機畫面的用量條固定在最上面（frontend 的 index.css），提示所在的區塊層級比不過它：會疊到就移到用量條下面
    // pixel-agents 自己畫的用量面板；舊版是 usage-labels.js 疊上去的 .pa-usage
    const usage = document.querySelector('[data-testid="usage-panel"], .pa-usage')?.getBoundingClientRect();
    const hintRect = hint.getBoundingClientRect();
    const isOverlapping = usage && usage.height > 0 && hintRect.top < usage.bottom && hintRect.bottom > usage.top && hintRect.left < usage.right && hintRect.right > usage.left;
    if (isOverlapping) hint.style.top = `${usage.bottom - host.getBoundingClientRect().top + HINT_GAP}px`;
    setTimeout(() => hint.remove(), HINT_MS);
  };

  // 給其他腳本在辦公室上方顯示一行會自己消失的提示（card-callout.js 點到已結束的外部 agent 時用）；辦公室不在畫面上就不顯示
  app().showOfficeHint = (message) => {
    const container = officeContainer();
    if (container) showHint({ host: layerOf(container), message });
  };

  const isExternalAgent = (agentId) => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    return agentId != null && Boolean(props?.agents?.includes(agentId)) && !terminalAgentIds().includes(agentId);
  };

  // 頭像欄裡被點到的是哪張卡片。欄裡還有「＋」「💬」兩顆按鈕，它們不是卡片
  const cardElementOf = (target) => {
    const column = app().avatarColumn();
    return column && target instanceof Element ? [...column.children].find((card) => card.contains(target)) ?? null : null;
  };
  const isCard = (target) => app().agentOfCard(cardElementOf(target)) != null;
  // 角色和頭像欄的卡片被點到時 pixel-agents 都會選取它；點完看選到的是不是沒有終端機的外部 agent。
  // 只認真正的卡片：以前整個頭像欄都算，按「＋」會把目前選取的外部 agent 的視窗叫出來
  const isOfficeOrCard = (target) => target instanceof Element && (target.matches(OFFICE_CANVAS) || isCard(target));
  const onOfficeClick = (event) => {
    if (!isOfficeOrCard(event.target)) return;
    // 等 pixel-agents 處理完這次點擊（選取、開終端機）再判斷
    const isCharacter = event.target.matches(OFFICE_CANVAS);
    setTimeout(() => {
      const container = officeContainer();
      const id = container && overlayPropsOf(container)?.officeState.selectedAgentId;
      if (!isExternalAgent(id)) return;
      // 卡片點一下就叫出它所在的視窗（VS Code、終端機）；小人第一下只選取，先說明
      if (isCharacter) showHint({ host: layerOf(container), message: EXTERNAL_HINT });
      else app().openExternalAgent?.(id);
    }, 0);
  };

  // 終端機畫面點頭像：小程式開的會切過去；外面開的叫出它所在的視窗（card-callout.js 的 openExternalAgent）
  const onCardClick = (event) => {
    if (!document.querySelector('.pa-terminal-full')) return;
    const agentId = app().agentOfCard(cardElementOf(event.target));
    if (isExternalAgent(agentId)) app().openExternalAgent?.(agentId);
  };

  // ---- 名字交給 pixel-agents 畫 ----

  const displayNameOf = (agentId) => nameOf(agentId) || app().titleOf(agentId) || `Agent ${agentId}`;
  // 只留有值的欄位：沒取名、沒資料夾的 agent 不必送
  const withoutEmpty = (entry) => Object.fromEntries(Object.entries(entry).filter(([, value]) => value));
  // agents：每個 agent 的名字、卡片第二行的資料夾、外部 agent 是用什麼開的（card-badges.js 查的）；
  // sessions：左邊對話清單只換成使用者自己取的名字（自動取的資料夾名、「終端機」不換；server 只送這種）
  const displayNames = () => {
    const agents = Object.fromEntries(
      (window.__pixelAgents?.getState()?.agentIds ?? [])
        .map((agentId) => [agentId, withoutEmpty({ name: nameOf(agentId), folder: folderOf(agentId), host: app().externalHostOf?.(agentId)?.short })])
        .filter(([, entry]) => Object.keys(entry).length > 0),
    );
    return { agents, sessions: names.sessions };
  };
  // 名字、資料夾、外部 agent 的主機變了才送：同一格畫面內的多次變動合併成一次，內容一樣就不送（pixel-agents 收到才重畫）
  const lastDisplayNames = { key: '', isScheduled: false };
  const pushDisplayNames = () => {
    lastDisplayNames.isScheduled = false;
    const api = window.__pixelAgents;
    if (!api?.setDisplayNames) return;
    const next = displayNames();
    const key = JSON.stringify(next);
    if (key === lastDisplayNames.key) return;
    lastDisplayNames.key = key;
    api.setDisplayNames(next);
  };
  function scheduleDisplayNames() {
    if (lastDisplayNames.isScheduled) return;
    lastDisplayNames.isScheduled = true;
    requestAnimationFrame(pushDisplayNames);
  }
  // 會改到資料夾、對話標題、agent 清單的 server 訊息
  const NAME_MESSAGES = new Set(['agentCreated', 'agentClosed', 'existingAgents', 'directoriesLoaded', 'directorySaved', 'conversationsLoaded']);
  // agent 清單變了（多了新 agent、或重新連上）：要跟 server 拿新 agent 的 session 與名字
  const AGENT_LIST_MESSAGES = new Set(['agentCreated', 'existingAgents']);
  const startDisplayNames = () => {
    const api = window.__pixelAgents;
    if (!api?.setDisplayNames) return;
    api.setRenameHandler((agentId, anchor) => openRename({ agentId, anchor }));
    // 狀態每次變都會通知（含工具進度，agent 忙的時候很頻繁）：只有 agent 清單、哪些有終端機變了才重算
    const seen = { agentIds: null, terminalAgentIds: null };
    api.subscribe(() => {
      const state = api.getState();
      if (!state || (state.agentIds === seen.agentIds && state.terminalAgentIds === seen.terminalAgentIds)) return;
      seen.agentIds = state.agentIds;
      seen.terminalAgentIds = state.terminalAgentIds;
      scheduleDisplayNames();
    });
    app().onServerMessage((message) => {
      if (message.type === 'agentNames') return applyAgentNames(message);
      if (AGENT_LIST_MESSAGES.has(message.type)) requestNames();
      if (NAME_MESSAGES.has(message.type)) scheduleDisplayNames();
    });
    // 這支比第一則 existingAgents 晚掛上時也要有名字
    requestNames();
    scheduleDisplayNames();
  };

  const onCardContextMenu = (event) => {
    const card = cardElementOf(event.target);
    const agentId = app().agentOfCard(card);
    if (agentId == null) return;
    event.preventDefault();
    const rename = () => openRename({ agentId, anchor: card });
    // 外部 agent 多了「從辦公室拿掉」（external-agents.js）
    if (isExternalAgent(agentId) && window.__paExternalAgentMenu) return window.__paExternalAgentMenu({ agentId, x: event.clientX, y: event.clientY, rename });
    // 小程式開的 agent：改名＋「傳給…」（agent-handoff.js）
    if (window.__paAgentMenu) return window.__paAgentMenu({ agentId, x: event.clientX, y: event.clientY, rename });
    rename();
  };

  const start = () => {
    // shell-terminal.js 開的終端機要自動取名
    app().setAgentName = setName;
    // 指令面板開的 agent 選單，「取名字」要用它
    app().openRename = openRename;
    // 專案改名（conversation-delete.js）用同一個小輸入框
    app().openNamePopover = openNamePopover;
    app().waitingAgents = waitingAgents;
    app().agentSummaries = agentSummaries;
    // 給 pets.js：辦公室容器、疊加層 props、世界→畫面座標換算，以及「?」「!」狀態判斷
    app().officeView = () => {
      const container = officeContainer();
      const props = container && overlayPropsOf(container);
      return props ? { container, props, map: screenMapper({ container, props }) } : null;
    };
    // 看得到辦公室的地方：大畫面；大畫面被蓋住時是辦公室小窗（pets.js、office-fun.js 用）
    app().officeStage = () => {
      const view = app().officeView();
      if (!view) return null;
      // 彈出的視窗優先：使用者在看那一個（app 收起來時也一樣）
      const popped = window.__paOfficePopup?.document.querySelector('[data-office-window-view]');
      if (!popped && document.hidden) return null;
      if (!popped && isOfficeVisible(view.container)) return view;
      const wrap = popped ?? document.querySelector('[data-office-window-view]');
      if (!wrap) return null;
      const [left, top, width] = ['left', 'top', 'width'].map((name) => Number(wrap.dataset[name]));
      const px = wrap.clientWidth / width;
      return { container: wrap, props: view.props, map: { px, x: (worldX) => (worldX - left) * px, y: (worldY) => (worldY - top) * px } };
    };
    app().waitingKindOf = statusOf;
    // 辦公室視窗的「?」「!」用同一套像素圖
    app().bubbleSvg = bubbleSvg;
    app().agentNameOf = nameOf;
    // 顯示用的資料夾名（跟卡片第二行一樣；外部 agent 取左邊清單的）。查對話紀錄、找 VS Code 視窗要用原始的 directoryNameOf
    app().folderLabelOf = folderOf;
    // 外部 agent（進不去它的終端機）：卡片徽章（card-badges.js）與人物控制（agent-control.js）要知道
    app().isExternalAgent = isExternalAgent;
    app().explainExternalAgent = () => {
      const container = officeContainer();
      if (container) showHint({ host: layerOf(container), message: EXTERNAL_HINT });
    };
    const style = document.createElement('style');
    style.textContent = STYLE;
    document.head.appendChild(style);
    document.addEventListener('click', onOfficeClick, true);
    document.addEventListener('click', onCardClick, true);
    document.addEventListener('contextmenu', onCardContextMenu, true);
    // card-badges.js 查到外部 agent 是用什麼開的：名牌要跟著換
    app().refreshDisplayNames = scheduleDisplayNames;
    startDisplayNames();
    app().isOfficeVisible = isOfficeVisible;
    // 泡泡跟著走動的角色：每秒約 30 次就跟得上（原本每個 frame 都查詢、改頁面，還會叫醒其他整頁監聽）。
    // 辦公室被蓋住或視窗不在前景時整個迴圈停下來（不是每一格醒來查一次看不看得到）；畫面有變動訊號時再看要不要重新開始
    const bubbleLoop = { last: 0, isRunning: false };
    const loop = (now) => {
      if (now - bubbleLoop.last >= BUBBLE_FRAME_MS) {
        bubbleLoop.last = now;
        if (!isOfficeVisible(officeContainer())) {
          bubbleLoop.isRunning = false;
          return;
        }
        renderBubbles();
      }
      requestAnimationFrame(loop);
    };
    const wakeBubbleLoop = () => {
      if (bubbleLoop.isRunning || !isOfficeVisible(officeContainer())) return;
      bubbleLoop.isRunning = true;
      requestAnimationFrame(loop);
    };
    wakeBubbleLoop();
    window.__paOnUiChange({ task: wakeBubbleLoop, pollMs: LOOP_WAKE_MS, idleMs: LOOP_WAKE_IDLE_MS });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
