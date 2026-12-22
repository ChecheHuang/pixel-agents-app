// 辦公室角色的疊加資訊：
// - 頭上的「等你」圖示。「?」：AskUserQuestion、計畫等你核准（ExitPlanMode），pixel-agents 原本沒有任何標示；
//   「!」：等你核准權限，原本的小泡泡不明顯，換成同一套會跳動的泡泡蓋在上面
// - 名字：每個 agent 可以自己取（終端機工具列左邊的名字、或右鍵頭像卡片），顯示在人物腳下，用 sessionId 存
// - 小程式外面開的 agent（VS Code、其他終端機）沒有終端機：點它、或在終端機畫面點它的頭像時跳提示說明
// - 辦公室裡的人物和右上角頭像單擊就進終端機（pixel-agents 原本的行為）
// - 頭像卡片 hover 的提示原本是「Agent 2」，改成名字（沒取名就用對話標題）；名字也直接顯示在卡片下方，不必 hover
// 資料直接讀 pixel-agents 疊加層元件的 props（officeState、agentTools），座標換算照它的 wd() 算
(() => {
  const OFFICE_CANVAS = '[data-testid="office-canvas"]';
  // pixel-agents 疊加層的外框；它的父元素就是座標換算用的容器（containerRef）
  const OVERLAY_HOST = ':scope > .absolute.inset-0.z-0.pointer-events-none';
  const RESIZE_HANDLE = '[title="Drag to resize"], [title="拖曳調整大小"]';
  const NAMES_KEY = 'pixel-agents-app:agent-names';
  const NAME_MAX_LENGTH = 20;
  // 名字標籤放在腳下，避開頭上的泡泡和 pixel-agents 的狀態標籤
  const NAME_TAG_OFFSET = 8;
  // 點到外部 agent 的小人（第一下只選取）：說明再點一下會叫出它所在的視窗（agent-control.js 的第二下交給 openExternalAgent）
  const EXTERNAL_HINT = '這個 agent 是在小程式外面開的（例如 VS Code、其他終端機）。再點一下叫出它所在的視窗';
  // 外部 agent 沒取名時名牌上顯示的字
  const EXTERNAL_LABEL = '外部';

  const QUESTION_STATUSES = new Set(['Waiting for your answer', 'Using ExitPlanMode']);
  // 世界座標：一格 16px；角色腳底在 y，泡泡底部對齊 pixel-agents 原本泡泡的位置
  const TILE_PX = 16;
  const BUBBLE_BOTTOM_OFFSET = 24;
  const TYPING_OFFSET = 10;
  const LAYER_CLASS = 'pa-status-layer';
  const HINT_MS = 3500;
  // 泡泡、名牌每秒約 30 次；終端機上方名字（切換 agent 時要馬上出現）與卡片標籤定時更新
  const BUBBLE_FRAME_MS = 1000 / 30;
  const TERMINAL_NAME_REFRESH_MS = 200;
  const CARD_LABEL_REFRESH_MS = 500;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）
  const UI_IDLE_MS = 3000;
  // 提示被用量條擋到、往下移時，跟用量條之間留的距離
  const HINT_GAP = 8;
  // 頭像卡片下方的名字：那一行的高度（卡片會多留這麼多空間）
  const CARD_NAME_HEIGHT = 20;
  const CARD_FOLDER_HEIGHT = 16;
  const CARD_NAME_FONT_PX = 13;
  const CARD_FOLDER_FONT_PX = 12;
  const CARD_NAME_CLASS = 'pa-card-name';
  // 名字比卡片寬時往兩邊撐開，最寬到這裡（頭像欄大約這麼寬），再長就用 … 截斷
  const CARD_NAME_MAX_WIDTH = 68;
  // 頭像欄裡的卡片（見 STYLE 的說明）
  const CARD = `[data-pa-agent-id]:has(> .${CARD_NAME_CLASS})`;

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
    /* 外部 agent 的名牌：橘色虛線框，跟可以進去的區分開 */
    .${LAYER_CLASS} .pa-name-tag[data-external="true"] { border: 1px dashed #e0a030; color: #ffd28a; opacity: .95; }
    .${LAYER_CLASS} .pa-name-tag {
      position: absolute; transform: translateX(-50%); padding: 0 4px; white-space: nowrap;
      font-size: 12px; line-height: 16px; color: var(--color-text, #ffffffe6); background: rgba(24, 24, 40, 0.75);
    }
    /* 頭像卡片下方直接顯示名字：卡片多留一行的空間，名字用絕對定位放在卡片外框底下；太長用 … 截斷，完整名字在 hover 提示裡。
       選卡片不用 .pa-card：pixel-agents 換選取、狀態時會整串改寫 className，class 被洗掉到下次補回之前，名字會壓到下面的「+」。
       data-pa-agent-id 與名字元素是我們加的，React 不會動 */
    ${CARD} { margin-bottom: ${CARD_NAME_HEIGHT + 6}px; }
    .${CARD_NAME_CLASS} {
      position: absolute; left: 50%; transform: translateX(-50%); top: 100%; margin-top: 4px;
      width: max-content; max-width: ${CARD_NAME_MAX_WIDTH}px; height: ${CARD_NAME_HEIGHT}px;
      line-height: ${CARD_NAME_HEIGHT}px; text-align: center; font-size: ${CARD_NAME_FONT_PX}px; font-family: var(--pa-font); white-space: nowrap; overflow: hidden;
      text-overflow: ellipsis; pointer-events: none; color: var(--color-text, #ffffffe6);
    }
    /* 目前所在的 session：原生只有一圈細邊框，不好認。原生用 border-accent 標記它（terminal.js 也靠這個），這裡加強：亮色邊框＋內發光＋底色加亮，名字變亮色粗體。
       用內陰影：頭像欄是 overflow 捲動的，外發光會被裁掉 */
    ${CARD}.border-accent {
      border-color: var(--color-accent-bright, #b9b8f2);
      background: color-mix(in srgb, var(--color-accent, #8b7bff) 35%, var(--color-active-bg, #2a2a3e));
      box-shadow: inset 0 0 0 2px var(--color-accent-bright, #b9b8f2), inset 0 0 14px var(--color-accent, #8b7bff);
    }
    /* 兩行（名字＋資料夾）：卡片下面多留一行 */
    ${CARD}:has(> .${CARD_NAME_CLASS}[data-two-line]) { margin-bottom: ${CARD_NAME_HEIGHT + CARD_FOLDER_HEIGHT + 6}px; }
    .${CARD_NAME_CLASS}[data-two-line] { height: auto; line-height: normal; }
    /* pixel-agents 的全域樣式會把 div 換成像素字型（英數字很小）：名字的兩行沿用標籤自己的字型 */
    .${CARD_NAME_CLASS} > div { overflow: hidden; text-overflow: ellipsis; font-family: inherit; }
    .${CARD_NAME_CLASS}[data-two-line] .pa-card-name-main { height: ${CARD_NAME_HEIGHT}px; line-height: ${CARD_NAME_HEIGHT}px; }
    .pa-card-name-folder { height: ${CARD_FOLDER_HEIGHT}px; line-height: ${CARD_FOLDER_HEIGHT}px; font-size: ${CARD_FOLDER_FONT_PX}px; font-weight: 400; color: var(--color-text-muted, #ffffff80); }
    /* 左邊對話清單：有取名的大字換成名字（原本的標題字縮到 0，見 labelConversationRows） */
    [data-pa-name] { font-size: 0 !important; }
    [data-pa-name]::before { content: attr(data-pa-name); font-size: var(--pa-name-size, 14px); }
    /* 左邊對話清單的兩行字：pixel-agents 用 leading-none 加第二行 -mt-1 往上拉，中文的上下緣會疊在一起，拉開一點 */
    [data-testid="conversation-row"] > span.flex-col > span { line-height: 1.3 !important; }
    [data-testid="conversation-row"] > span.flex-col > span + span { margin-top: 0 !important; }
    ${CARD}.border-accent .${CARD_NAME_CLASS} { color: var(--color-accent-bright, #b9b8f2); font-weight: 700; }
    .pa-agent-name {
      position: absolute; top: 8px; left: 36px; z-index: 20; height: 26px; max-width: 45%; padding: 0 8px;
      display: flex; align-items: center; gap: 6px; cursor: pointer; font: inherit; font-size: 14px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
    }
    .pa-agent-name[data-empty="true"] { color: var(--color-text-muted, #ffffff80); }
    .pa-agent-name:hover { border-color: var(--color-text-muted, #ffffff80); }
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

  const fiberOf = (el) => window.__pixelAgentsApp.fiberOf(el);

  const officeContainer = () => {
    const canvas = document.querySelector(OFFICE_CANVAS);
    const host = (el) => (el && el.querySelector(OVERLAY_HOST) ? el : el?.parentElement && host(el.parentElement));
    return canvas ? host(canvas.parentElement) || null : null;
  };

  // 疊加層元件（Bb）是外框 div 的子 fiber，props 有 officeState、agents、agentTools、zoom、panRef
  // 有正式接口（自己 fork 的 pixel-agents）就用接口，組成同樣形狀讓下面的程式不用分兩套；官方版才退回 fiber
  const overlayPropsOf = (container) => {
    const api = window.__pixelAgents;
    if (api) {
      const office = api.getOffice();
      const state = api.getState();
      if (!office || !state) return null;
      // pan 是「問的當下」才讀的值，所以每次都重新組，不能快取
      return { officeState: office.officeState, agents: state.agentIds, agentTools: state.agentTools, zoom: office.zoom, panRef: { current: office.pan } };
    }
    const props = fiberOf(container.querySelector(OVERLAY_HOST))?.child?.memoizedProps;
    return props?.officeState && props?.panRef ? props : null;
  };

  const app = () => window.__pixelAgentsApp;

  // 辦公室畫面真的看得到：視窗在前景、畫布有大小，而且沒被終端機、🗂 工作區等蓋住（中央或左上四分之一點打到的是辦公室自己的元素）
  const isOfficeVisible = (container) => {
    if (document.hidden || !container) return false;
    const rect = container.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return false;
    const isOwnAt = ({ x, y }) => container.contains(document.elementFromPoint(x, y));
    return [
      { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 },
      { x: rect.left + rect.width / 4, y: rect.top + rect.height / 4 },
    ].some(isOwnAt);
  };
  const terminalAgentIds = () => app().terminalState().agentIds;
  const terminalArea = () => document.querySelector(RESIZE_HANDLE)?.nextElementSibling ?? null;

  // ---- 名字 ----

  const readNames = () => {
    try {
      return app().dropStaleTempKeys(JSON.parse(localStorage.getItem(NAMES_KEY) ?? '{}'));
    } catch {
      return {};
    }
  };
  const writeNames = (names) => localStorage.setItem(NAMES_KEY, JSON.stringify(names));
  // 哪些名字是使用者自己取的（右鍵改名），不是程式自動取的（資料夾名、「對話」…）：左邊對話清單只換成自己取的名字。
  // 格式是 { key: true }，key 跟名字一樣會從暫時的 agent key 搬到 session key
  const CHOSEN_KEY = 'pixel-agents-app:agent-names-chosen';
  const readChosen = () => {
    try {
      return app().dropStaleTempKeys(JSON.parse(localStorage.getItem(CHOSEN_KEY) ?? '{}'));
    } catch {
      return {};
    }
  };
  const writeChosen = (chosen) => localStorage.setItem(CHOSEN_KEY, JSON.stringify(chosen));
  const nameOf = (agentId) => readNames()[app().keyOf(agentId)] ?? '';
  const setName = ({ agentId, name }) => {
    const { [app().keyOf(agentId)]: _old, ...rest } = readNames();
    const trimmed = name.trim().slice(0, NAME_MAX_LENGTH);
    writeNames(trimmed ? { ...rest, [app().keyOf(agentId)]: trimmed } : rest);
  };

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
      if (event.key === 'Enter') save();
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
  // 使用者自己取名：存名字，並記下「這是自己取的」；清空就兩邊都拿掉
  const chooseName = ({ agentId, name }) => {
    setName({ agentId, name });
    const { [app().keyOf(agentId)]: _old, ...rest } = readChosen();
    writeChosen(name.trim() ? { ...rest, [app().keyOf(agentId)]: true } : rest);
  };
  // 卡片、改名框顯示的資料夾。外部 agent（VS Code 等開的）server 給的資料夾名不可靠（只是工作目錄的一段），不顯示
  // 外部 agent：server 給的資料夾名只取路徑最後一個「-」之後（pixel-agents-app → app），不能用；
  // 改用左邊「最近」那一列顯示的資料夾（labelConversationRows 順手記下），列表裡沒有就不顯示
  const externalFolders = new Map();
  const folderOf = (agentId) => (isExternalAgent(agentId) ? externalFolders.get(agentId) ?? '' : app().directoryNameOf?.(agentId) ?? '');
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

  // 終端機工具列左邊：顯示正在看的 agent 的名字，點一下改名
  const renderTerminalName = () => {
    const area = terminalArea();
    const { shownAgentId } = app().terminalState();
    const existing = area?.querySelector(':scope > .pa-agent-name');
    if (!area || shownAgentId == null) return existing?.remove();
    const button = existing ?? document.createElement('button');
    if (!existing) {
      button.type = 'button';
      button.className = 'pa-agent-name';
      button.title = '幫這個 agent 取名字';
      button.addEventListener('click', (event) => {
        event.stopPropagation();
        openRename({ agentId: Number(button.dataset.agentId), anchor: button });
      });
      area.appendChild(button);
    }
    const name = nameOf(shownAgentId);
    const text = name ? `✎ ${name}` : '✎ 取名字';
    if (button.textContent !== text) button.textContent = text;
    button.dataset.agentId = String(shownAgentId);
    button.dataset.empty = String(!name);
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

  const nameTags = new Map();
  const renderNameTags = ({ layer, map, props }) => {
    const names = readNames();
    // 外部 agent（在小程式外面開的，這裡進不去它的終端機）：沒取名也掛名牌，前面加鎖頭，一眼看得出來不能進去
    const terminalIds = terminalAgentIds();
    const shown = (props.agents ?? [])
      .map((agentId) => {
        const isExternal = !terminalIds.includes(agentId);
        const given = names[app().keyOf(agentId)];
        // 沒取名的外部 agent 寫出是用什麼開的（card-badges.js 查到的 VS Code、終端機…），還沒查到才寫「外部」
        const host = isExternal ? app().externalHostOf?.(agentId)?.short : null;
        return { character: props.officeState.characters.get(agentId), isExternal, name: isExternal ? `🔒 ${given || host || EXTERNAL_LABEL}` : given };
      })
      .filter(({ character, name }) => character && name);
    const shownIds = new Set(shown.map(({ character }) => character.id));
    [...nameTags.keys()].filter((id) => !shownIds.has(id) || !layer.contains(nameTags.get(id))).forEach((id) => {
      nameTags.get(id).remove();
      nameTags.delete(id);
    });
    shown.forEach(({ character, name, isExternal }) => {
      const tag = nameTags.get(character.id) ?? document.createElement('div');
      if (!nameTags.has(character.id)) {
        tag.className = 'pa-name-tag';
        layer.appendChild(tag);
        nameTags.set(character.id, tag);
      }
      if (tag.textContent !== name) tag.textContent = name;
      if (tag.dataset.external !== String(isExternal)) {
        tag.dataset.external = String(isExternal);
        tag.title = isExternal ? EXTERNAL_HINT : '';
      }
      tag.style.left = `${map.x(character.x)}px`;
      tag.style.top = `${map.y(character.y + NAME_TAG_OFFSET)}px`;
    });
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

  // 辦公室裡每個 agent（不含 subagent）的狀態：'question'／'permission'（在等你）、'working'、'idle'。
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
        status: statusOf({ character, tools: props.agentTools?.[character.id] ?? [] }) ?? (character.isActive ? 'working' : 'idle'),
        name: displayNameOf(character.id),
        isExternal: isExternalAgent(character.id),
        context: character.maxContextTokens ? Math.round((character.contextTokens / character.maxContextTokens) * PERCENT) : null,
      }));
  };

  const renderBubbles = () => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    if (!props) return;
    const layer = layerOf(container);
    const map = screenMapper({ container, props });
    renderNameTags({ layer, map, props });
    const shown = [...props.officeState.characters.values()]
      .map((character) => ({ character, kind: statusOf({ character, tools: props.agentTools?.[character.id] ?? [] }) }))
      .filter(({ kind }) => kind);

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
    // 終端機畫面的用量條固定在最上面（layout.js），提示所在的區塊層級比不過它：會疊到就移到用量條下面
    const usage = document.querySelector('.pa-usage')?.getBoundingClientRect();
    const hintRect = hint.getBoundingClientRect();
    const isOverlapping = usage && usage.height > 0 && hintRect.top < usage.bottom && hintRect.bottom > usage.top && hintRect.left < usage.right && hintRect.right > usage.left;
    if (isOverlapping) hint.style.top = `${usage.bottom - host.getBoundingClientRect().top + HINT_GAP}px`;
    setTimeout(() => hint.remove(), HINT_MS);
  };

  const isExternalAgent = (agentId) => {
    const container = officeContainer();
    const props = container && overlayPropsOf(container);
    return agentId != null && Boolean(props?.agents?.includes(agentId)) && !terminalAgentIds().includes(agentId);
  };

  // 角色和右上角卡片被點到時 pixel-agents 都會選取它；點完看選到的是不是沒有終端機的外部 agent
  const isOfficeOrCard = (target) =>
    target instanceof Element && (target.matches(OFFICE_CANVAS) || Boolean(target.closest('.z-30')));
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
  const cardElementOf = (target) => {
    const column = app().avatarColumn();
    return column && target instanceof Element ? [...column.children].find((card) => card.contains(target)) ?? null : null;
  };
  const onCardClick = (event) => {
    if (!document.querySelector('.pa-terminal-full')) return;
    const agentId = app().agentOfCard(cardElementOf(event.target));
    if (isExternalAgent(agentId)) app().openExternalAgent?.(agentId);
  };

  // ---- 頭像卡片的名字 ----

  // pixel-agents 的頭像卡片 title 是「Agent <id>」；第一次看到就記下 id，之後 title 換成名字
  const AGENT_TITLE = /^Agent (\d+)$/;
  const displayNameOf = (agentId) => nameOf(agentId) || app().titleOf(agentId) || `Agent ${agentId}`;
  const labelCards = () => {
    // 先掃左邊清單：外部 agent 的資料夾從那裡來
    labelConversationRows();
    document.querySelectorAll('[title^="Agent "]').forEach((el) => {
      const match = AGENT_TITLE.exec(el.getAttribute('title'));
      if (match) el.dataset.paAgentId = match[1];
    });
    const column = app().avatarColumn();
    document.querySelectorAll('[data-pa-agent-id]').forEach((el) => {
      const agentId = Number(el.dataset.paAgentId);
      const title = displayNameOf(agentId);
      // 第二行小字是資料夾，跟左邊「最近」清單一樣；名字就是資料夾名（從「+」開、還沒改過）時不重複
      const folder = folderOf(agentId);
      const hasFolder = Boolean(folder) && folder !== title;
      const tooltip = hasFolder ? `${title}\n資料夾：${folder}` : title;
      if (el.getAttribute('title') !== tooltip) el.setAttribute('title', tooltip);
      // 只有頭像欄裡的卡片才在下面放名字（其他地方也可能有「Agent N」的提示元素）；
      // 卡片外面還包著一層（真實的 DOM：欄 → 包裝 → 卡片），所以用「在欄裡面」判斷
      if (!column?.contains(el)) return;
      el.classList.add('pa-card');
      const label =
        el.querySelector(`:scope > .${CARD_NAME_CLASS}`) ??
        el.appendChild(Object.assign(document.createElement('div'), { className: CARD_NAME_CLASS }));
      const key = JSON.stringify([title, folder]);
      if (label.dataset.key === key) return;
      label.dataset.key = key;
      label.toggleAttribute('data-two-line', hasFolder);
      label.replaceChildren(
        Object.assign(document.createElement('div'), { className: 'pa-card-name-main', textContent: title }),
        ...(hasFolder ? [Object.assign(document.createElement('div'), { className: 'pa-card-name-folder', textContent: folder })] : []),
      );
    });
  };

  // 左邊對話清單：有取名的對話，大字改成名字（跟卡片一樣），第二行照舊是資料夾，原本的對話標題放在提示裡。
  // 標題的 span 是 pixel-agents（React）畫的，不改它的文字：用 data-pa-name 加 CSS 蓋上去，React 重畫也不會打架
  const CONVERSATION_ROW = '[data-testid="conversation-row"]';
  const labelConversationRows = () => {
    const names = readNames();
    const chosen = readChosen();
    document.querySelectorAll(CONVERSATION_ROW).forEach((row) => {
      const titleSpan = row.querySelector(':scope > span.flex-col > span:first-child');
      if (!titleSpan) return;
      const props = rowPropsOf(row);
      const conversation = props?.conversation;
      if (conversation?.agentId != null && props.where) externalFolders.set(conversation.agentId, props.where);
      labelChatWhere({ span: titleSpan.nextElementSibling, where: props?.where, title: conversation?.title });
      const key = conversation?.sessionId ? `session:${conversation.sessionId}` : '';
      const name = key && chosen[key] ? names[key] ?? '' : '';
      const shown = name && name !== conversation.title ? name : '';
      if ((titleSpan.dataset.paName ?? '') === shown) return;
      if (shown) {
        // 原本的字縮成 0 之前先記下它的字級，換上去的名字用一樣大
        if (!titleSpan.dataset.paName) titleSpan.style.setProperty('--pa-name-size', getComputedStyle(titleSpan).fontSize);
        titleSpan.dataset.paName = shown;
        titleSpan.title = `對話：${conversation.title ?? ''}`;
        return;
      }
      delete titleSpan.dataset.paName;
      titleSpan.removeAttribute('title');
    });
  };
  // 列元件的 props 有 conversation（sessionId、title、跑著的話還有 agentId）與 where（資料夾顯示名稱）；跟 conversation-delete.js 一樣往上找
  const ROW_FIBER_HOPS = 6;
  const rowPropsOf = (row) => {
    // 有接口時直接問；資料夾列（只有 directory）不是對話列，視同找不到
    const api = window.__pixelAgents;
    if (api) {
      const data = api.getElementData(row);
      return data?.conversation ? data : null;
    }
    const find = (fiber, hops) => (!fiber || hops > ROW_FIBER_HOPS ? null : fiber.memoizedProps?.conversation ? fiber.memoizedProps : find(fiber.return, hops + 1));
    return find(app().fiberOf(row), 0);
  };
  // 💬 新對話的資料夾名就是對話標題，第二行會變成「💬 標題」重複一次：改顯示「💬 對話」（一樣用 data-pa-name 蓋字，不改 React 的文字）
  const CHAT_PREFIX = '💬 ';
  const CHAT_WHERE_LABEL = '💬 對話';
  const labelChatWhere = ({ span, where, title }) => {
    if (!span) return;
    const shown = where?.startsWith(CHAT_PREFIX) && where.slice(CHAT_PREFIX.length) === title ? CHAT_WHERE_LABEL : '';
    if ((span.dataset.paName ?? '') === shown) return;
    if (!shown) return delete span.dataset.paName;
    if (!span.dataset.paName) span.style.setProperty('--pa-name-size', getComputedStyle(span).fontSize);
    span.dataset.paName = shown;
  };

  const onCardContextMenu = (event) => {
    const card = cardElementOf(event.target);
    const agentId = app().agentOfCard(card);
    if (agentId == null) return;
    event.preventDefault();
    const rename = () => openRename({ agentId, anchor: card });
    // 外部 agent 多了「從辦公室拿掉」「清掉已結束的」（external-agents.js）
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
    app().waitingKindOf = statusOf;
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
    app().onSessionsChange(() => {
      writeNames(app().adoptTempKeys(readNames()));
      writeChosen(app().adoptTempKeys(readChosen()));
    });
    app().isOfficeVisible = isOfficeVisible;
    // 泡泡與名牌跟著走動的角色：每秒約 30 次就跟得上（原本每個 frame 都查詢、改頁面，還會叫醒其他整頁監聽）；辦公室被蓋住或視窗不在前景就先停
    const bubbleFrame = { last: 0 };
    const loop = (now) => {
      requestAnimationFrame(loop);
      if (now - bubbleFrame.last < BUBBLE_FRAME_MS) return;
      bubbleFrame.last = now;
      if (isOfficeVisible(officeContainer())) renderBubbles();
    };
    requestAnimationFrame(loop);
    // 終端機上方的名字與卡片標籤不跟著動畫，定時更新就好
    window.__paOnUiChange({ task: renderTerminalName, pollMs: TERMINAL_NAME_REFRESH_MS, idleMs: UI_IDLE_MS });
    window.__paOnUiChange({ task: labelCards, pollMs: CARD_LABEL_REFRESH_MS, idleMs: UI_IDLE_MS });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
