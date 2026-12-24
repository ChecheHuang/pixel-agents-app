// 在辦公室畫面控制人物走動：先點一下人物只是「選取」（不會進終端機），之後
// - 點地板：被選取的人物自己找路走過去（點到不能走的地方就走到最近的一格）
// - 方向鍵／WASD：一次走一格，按住就一直走
// - 再點一下同一個人物，或按 Enter：進到他的終端機（pixel-agents 原本點一下就會進去，這裡把第一下攔下來只做選取）
// - Esc：取消選取
// 走路、找路都用 pixel-agents 自己的 officeState.walkToTile，這裡只負責把滑鼠鍵盤接上去。
// 工作中的人物（坐在位子上打字）原本會被拉回座位：控制期間先當成「沒在工作」讓他走得開，
// 停手一陣子後還原成真正的狀態（還在工作就自己走回座位繼續打字）。這只影響畫面，不影響 Claude 實際的工作。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const OFFICE_CANVAS = '[data-testid="office-canvas"]';
  const HINT_ID = 'pa-control-hint';
  // 提示只在剛選到人物時顯示一下；換選別人或重新選取再顯示
  const HINT_SHOW_MS = 3000;
  const TILE_PX = 16;
  // 滑鼠按下到放開移動超過這麼多就算拖曳（平移畫面），不當成「點地板」
  const DRAG_TOLERANCE_PX = 5;
  // 停手多久後把人物還給 pixel-agents（還原工作狀態）
  const RELEASE_MS = 6000;
  const CHECK_MS = 1000;
  const WALKING = 'walk';
  // 按住方向鍵時，這一格走到這個進度就先接上下一格（pixel-agents 一格約 1/3 秒），走起來才不會一格一頓；
  // 太早接的話放開鍵後會多走一格
  const CHAIN_AT_PROGRESS = 0.7;
  const STEPS = {
    ArrowUp: { col: 0, row: -1 },
    ArrowDown: { col: 0, row: 1 },
    ArrowLeft: { col: -1, row: 0 },
    ArrowRight: { col: 1, row: 0 },
    KeyW: { col: 0, row: -1 },
    KeyS: { col: 0, row: 1 },
    KeyA: { col: -1, row: 0 },
    KeyD: { col: 1, row: 0 },
  };

  const app = () => window.__pixelAgentsApp;
  const officeOf = () => app()?.officeView?.() ?? null;
  // 辦公室畫面被終端機蓋住時不控制
  const isOfficeShown = () => ![...document.querySelectorAll('.xterm')].some((el) => el.offsetParent !== null);
  const isTyping = () => {
    const el = document.activeElement;
    return Boolean(el) && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable || Boolean(el.closest('.xterm')));
  };

  // ---- 控制中的人物：暫時當成沒在工作 ----

  // agentId → { wantsActive（pixel-agents 認為他在不在工作）, lastCommand }
  const controlled = new Map();
  const wrapped = new WeakSet();
  // 控制期間 pixel-agents 要改工作狀態時先記著，等放手再套用
  const wrapActivity = (officeState) => {
    if (wrapped.has(officeState)) return;
    wrapped.add(officeState);
    const original = officeState.setAgentActive.bind(officeState);
    officeState.setAgentActive = (agentId, isActive) => {
      const hold = controlled.get(agentId);
      if (!hold) return original(agentId, isActive);
      hold.wantsActive = isActive;
    };
    officeState.__paSetAgentActive = original;
  };
  const takeControl = ({ officeState, character }) => {
    wrapActivity(officeState);
    const hold = controlled.get(character.id);
    if (hold) {
      hold.lastCommand = Date.now();
      return;
    }
    controlled.set(character.id, { wantsActive: character.isActive, lastCommand: Date.now() });
    if (character.isActive) officeState.__paSetAgentActive(character.id, false);
  };
  const releaseIdle = () => {
    const officeState = officeOf()?.props.officeState;
    if (!officeState) return;
    [...controlled].forEach(([agentId, hold]) => {
      const character = officeState.characters.get(agentId);
      const isStillWalking = character?.state === WALKING && character.path.length > 0;
      if (character && (isStillWalking || Date.now() - hold.lastCommand < RELEASE_MS)) return;
      controlled.delete(agentId);
      if (character && hold.wantsActive) officeState.__paSetAgentActive(agentId, true);
    });
  };

  // ---- 走路 ----

  const selectedCharacter = (officeState) => {
    const character = officeState.characters.get(officeState.selectedAgentId);
    return character && !character.isSubagent ? character : null;
  };

  // 離目標最近、可以站的那一格（點到牆或家具時用）
  const nearestWalkable = ({ officeState, col, row }) =>
    officeState.walkableTiles.reduce(
      (best, tile) => {
        const distance = Math.abs(tile.col - col) + Math.abs(tile.row - row);
        return distance < best.distance ? { tile, distance } : best;
      },
      { tile: null, distance: Infinity },
    ).tile;

  const walkTo = ({ officeState, character, col, row }) => {
    takeControl({ officeState, character });
    if (officeState.walkToTile(character.id, col, row)) return true;
    const fallback = nearestWalkable({ officeState, col, row });
    return Boolean(fallback) && officeState.walkToTile(character.id, fallback.col, fallback.row);
  };

  const step = ({ officeState, character, delta }) => {
    // 還在走上一步就不插隊（重設路徑會讓人物跳回格子起點）；按住時每走完一格再走下一格
    if (character.state === WALKING && character.path.length > 0) return;
    // 坐在位子上時旁邊常常是桌子、椅子（不能站）：那一格走不了就走到離它最近、可以站的一格，才離得開座位
    walkTo({ officeState, character, col: character.tileCol + delta.col, row: character.tileRow + delta.row });
  };

  const isWalkable = ({ officeState, col, row }) => officeState.walkableTiles.some((tile) => tile.col === col && tile.row === row);

  // 按住的方向鍵（照按下的順序，最後按的優先）；走路中點一下的方向排到下一格（queued），不會被吃掉
  const keys = { held: [], queued: null, isLooping: false };
  const directionOf = () => keys.held.at(-1) ?? keys.queued;

  // 走在路上、快到這一格時，直接把下一格接到路徑後面（不重設路徑，人物不會跳回格子起點）
  const chainNextTile = ({ officeState, character, delta }) => {
    if (character.path.length !== 1 || character.moveProgress < CHAIN_AT_PROGRESS) return;
    const [target] = character.path;
    const next = { col: target.col + delta.col, row: target.row + delta.row };
    if (isWalkable({ officeState, ...next })) character.path.push(next);
  };

  const walkLoop = () => {
    const officeState = isOfficeShown() && !isTyping() ? officeOf()?.props.officeState : null;
    const character = officeState && selectedCharacter(officeState);
    const code = directionOf();
    if (!character || !code) {
      Object.assign(keys, { held: [], queued: null, isLooping: false });
      return;
    }
    const delta = STEPS[code];
    const isMoving = character.state === WALKING && character.path.length > 0;
    if (!isMoving) {
      keys.queued = null;
      step({ officeState, character, delta });
    } else if (keys.held.length > 0) {
      takeControl({ officeState, character });
      chainNextTile({ officeState, character, delta });
    }
    requestAnimationFrame(walkLoop);
  };
  const startWalking = () => {
    if (keys.isLooping) return;
    keys.isLooping = true;
    requestAnimationFrame(walkLoop);
  };
  const releaseKey = (code) => {
    keys.held = keys.held.filter((held) => held !== code);
  };

  // 進到這個人物的終端機；外部 agent（在小程式外面開的）進不去，改成叫出它所在的視窗（card-callout.js 的 openExternalAgent）
  const enter = (agentId) => (app().isExternalAgent?.(agentId) ? app().openExternalAgent?.(agentId) : app().activateAgent?.(agentId));

  // ---- 滑鼠：點地板 ----

  const press = { x: 0, y: 0, selectedId: null };
  const onPointerDown = (event) => {
    const office = event.target instanceof Element && event.target.matches(OFFICE_CANVAS) ? officeOf() : null;
    Object.assign(press, { x: event.clientX, y: event.clientY, selectedId: office?.props.officeState.selectedAgentId ?? null });
  };
  const onClick = (event) => {
    if (event.button !== 0 || !(event.target instanceof Element) || !event.target.matches(OFFICE_CANVAS)) return;
    const office = officeOf();
    const selectedId = press.selectedId;
    const isDrag = Math.hypot(event.clientX - press.x, event.clientY - press.y) > DRAG_TOLERANCE_PX;
    if (!office || isDrag) return;
    const officeState = office.props.officeState;
    const world = office.map.toWorld({ clientX: event.clientX, clientY: event.clientY });
    // 點到人物：這次點擊由這裡接手，不交給 pixel-agents（它點一下就可能直接開終端機）。
    // 還沒選取他 → 只選取；已經選取了 → 進他的終端機（不管兩次點擊隔多久）。幫手（subagent）沒有自己的終端機，照 pixel-agents 原本的處理
    const hitId = officeState.getCharacterAt(world.x, world.y);
    if (hitId != null) {
      if (officeState.characters.get(hitId)?.isSubagent) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      if (hitId !== selectedId) officeState.selectedAgentId = hitId;
      else enter(hitId);
      return;
    }
    if (selectedId == null) return;
    // 等 pixel-agents 處理完這次點擊（點空地會取消選取）再接手：把選取放回去，讓他走過去
    setTimeout(() => {
      const character = officeState.characters.get(selectedId);
      if (!character || character.isSubagent) return;
      if (officeState.selectedAgentId !== selectedId) officeState.selectedAgentId = selectedId;
      walkTo({ officeState, character, col: Math.floor(world.x / TILE_PX), row: Math.floor(world.y / TILE_PX) });
    }, 0);
  };

  // ---- 鍵盤：方向鍵／WASD、Esc ----

  const onKeyDown = (event) => {
    if (event.ctrlKey || event.altKey || event.metaKey || isTyping() || !isOfficeShown()) return;
    const officeState = officeOf()?.props.officeState;
    const character = officeState && selectedCharacter(officeState);
    if (!character) return;
    if (event.key === 'Escape') {
      officeState.selectedAgentId = null;
      return;
    }
    // Enter：進到被選取的人物的終端機
    if (event.key === 'Enter') {
      event.preventDefault();
      event.stopPropagation();
      enter(character.id);
      return;
    }
    const delta = STEPS[event.code];
    if (!delta) return;
    // 這些鍵拿來走路，不要再捲動頁面或觸發別的快捷鍵
    event.preventDefault();
    event.stopPropagation();
    // 按住時系統會一直送 repeat，方向已經記著了，不用再處理
    if (event.repeat) return;
    releaseKey(event.code);
    keys.held.push(event.code);
    keys.queued = event.code;
    startWalking();
  };
  const onKeyUp = (event) => {
    if (STEPS[event.code]) releaseKey(event.code);
  };

  // ---- 提示 ----

  const css = `
    #${HINT_ID} {
      position: fixed; z-index: 45; left: 50%; bottom: 76px; transform: translateX(-50%); display: none; pointer-events: none;
      padding: 4px 12px; font-family: var(--pa-font); font-size: var(--pa-font-size-small); white-space: nowrap; color: var(--color-text, #ffffffe6);
      background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008); opacity: .9;
    }
  `;
  const hintShown = { characterId: null, at: 0 };
  const updateHint = () => {
    const officeState = isOfficeShown() ? officeOf()?.props.officeState : null;
    const character = officeState && selectedCharacter(officeState);
    let hint = document.getElementById(HINT_ID);
    if (character?.id !== hintShown.characterId) Object.assign(hintShown, { characterId: character?.id ?? null, at: Date.now() });
    if (!character || Date.now() - hintShown.at > HINT_SHOW_MS) {
      if (hint) hint.style.display = 'none';
      return;
    }
    hint ??= document.body.appendChild(Object.assign(document.createElement('div'), { id: HINT_ID }));
    const name = app().agentNameOf?.(character.id) || `Agent ${character.id}`;
    const howToEnter = app().isExternalAgent?.(character.id) ? '🔒 外部 agent，進不去終端機' : '再點一下或按 Enter 進終端機';
    const text = `🎮 ${name}：點地板或方向鍵／WASD 走動，${howToEnter}，Esc 取消`;
    if (hint.textContent !== text) hint.textContent = text;
    hint.style.display = 'block';
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('click', onClick, true);
    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('keyup', onKeyUp, true);
    // 切到別的視窗時收不到放開鍵：當作全部放開，人物不會自己一直走
    window.addEventListener('blur', () => (keys.held = []));
    window.__paEvery(() => {
      releaseIdle();
      updateHint();
    }, CHECK_MS);
  };
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
