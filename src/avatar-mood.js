// 終端機頭像的小互動（頭像本身由 terminal.js 畫，它在頭像換位置、終端機重畫時叫這裡）：
// 1. 表情：頭像旁疊一個小符號——做完＝笑臉、這一輪最後的指令失敗＝汗、在等使用者＝舉手。
//    頭像只有開頭那一個，所以過去每一輪另外在它結尾的字後面放當時的表情；認結尾的方法見 avatar-mood-calc.js。只記在記憶體
// 2. 摸頭：點頭像冒愛心、回一句固定台詞（「辦公室互動設定」裡的「被摸頭」）。不呼叫模型、不連網
// 效能：終端機每畫一格都會叫 onRender，沒記過任何一輪的直接返回；有的也只比對畫面上那幾列，整個畫面隔 SCAN_MS 才重找一次
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const calc = window.__paAvatarMoodCalc;
  const funCalc = window.__paOfficeFunCalc;
  const LAYER_CLASS = 'pa-terminal-avatar-layer';
  const MARKS_CLASS = 'pa-terminal-moods';
  const SCAN_MS = 150;
  // 一輪結束的訊息比最後幾行字早到：等它印完再記；結尾那行「Worked for…」有時更晚，再確認一次
  const CAPTURE_DELAYS_MS = [500, 1500];
  // 畫面最上面那一列也要有足夠的前文才認得出來：一般模式往上多讀幾列（全螢幕模式沒有上面）
  const CONTEXT_ROWS = 12;
  // 一個像素畫多大
  const PIXEL = 2;
  // 小符號佔幾格字寬，前面空一格
  const MARK_COLS = 3;
  const DRAG_PX = 4;
  const HEART_COUNT = 3;
  const HEART_MS = 1100;
  const LINE_MS = 2600;

  const STYLE = `
    .${LAYER_CLASS}, .${MARKS_CLASS} { position: absolute; left: 0; top: 0; pointer-events: none; user-select: none; }
    .${LAYER_CLASS} { z-index: 6; }
    .${MARKS_CLASS} { z-index: 5; }
    .pa-mood { position: absolute; left: 0; top: 0; image-rendering: pixelated; background-size: 100% 100%; pointer-events: none; }
    .pa-pet-hit { position: absolute; top: 0; pointer-events: auto; cursor: pointer; }
    :is(.xterm, .pa-mood-demo) .pa-pet-line {
      position: absolute; top: 4px; width: max-content; max-width: 260px; padding: 4px 10px; box-sizing: border-box;
      font-family: var(--pa-font) !important; font-size: 13px; line-height: 1.4; overflow-wrap: anywhere;
      color: #2a2438; background: #fff6e8; border: 2px solid #2a2438; border-radius: 12px 12px 12px 3px;
    }
  `;

  const api = () => window.__pixelAgents;
  const app = () => window.__pixelAgentsApp;
  const isOn = (name) => window.__paOfficeFun?.isOn(name) ?? false;
  const isCalm = () => Boolean(window.__paPowerSave?.isOn()) || matchMedia('(prefers-reduced-motion: reduce)').matches;

  // ---- 像素圖 → 圖片網址（用到才畫，每種只畫一次）----
  const images = new Map();
  const imageOf = (name) => {
    if (images.has(name)) return images.get(name);
    const rows = funCalc.outlined(calc.SPRITES[name]);
    const canvas = Object.assign(document.createElement('canvas'), { width: rows[0].length, height: rows.length });
    const ctx = canvas.getContext('2d');
    rows.forEach((row, y) =>
      [...row].forEach((cell, x) => {
        if (cell === '.') return;
        ctx.fillStyle = calc.COLORS[cell];
        ctx.fillRect(x, y, 1, 1);
      }),
    );
    const image = { url: `url(${canvas.toDataURL()})`, width: canvas.width * PIXEL, height: canvas.height * PIXEL };
    images.set(name, image);
    return image;
  };
  const paint = ({ node, name, x, y }) => {
    const { url, width, height } = imageOf(name);
    if (node.dataset.name !== name) {
      node.dataset.name = name;
      Object.assign(node.style, { backgroundImage: url, width: `${width}px`, height: `${height}px` });
    }
    const transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
    if (node.style.transform !== transform) node.style.transform = transform;
  };
  const makeMood = () => Object.assign(document.createElement('span'), { className: 'pa-mood' });

  // ---- 每個終端機記著的事 ----
  // mood：這一輪的表情；turns：過去各輪（結尾記號 → 表情）；located：現在畫面上找到的 [{ line, text, mood }]
  const records = new WeakMap();
  const recordOf = (terminal) => {
    if (!records.has(terminal)) {
      records.set(terminal, { mood: null, isWaiting: false, isTurnOver: true, turnNumber: 0, turnKey: null, hasScrolledUp: false, turns: new Map(), located: [], screenKey: '', scannedAt: 0, scanTimer: null, drawnKey: '' });
    }
    return records.get(terminal);
  };
  const isHidden = (terminal) => !terminal.element || terminal.element.parentElement?.style.display === 'none';
  const linesBetween = ({ buffer, from, to }) => Array.from({ length: to - from }, (_, index) => buffer.getLine(from + index)?.translateToString(true) ?? '');

  // ---- 過去各輪的表情 ----
  const BORDER_GLYPH = /^[\s\u2500-\u259f]*$/;
  const isBlankAt = ({ line, col }) => !line || line.translateToString(false, col, col + MARK_COLS).trim() === '';
  // 放在結尾的字後面；右邊放不下就放下一列的空白處；都有字就不放（不蓋住字）
  const spotOf = ({ terminal, line: index }) => {
    const buffer = terminal.buffer.active;
    const line = buffer.getLine(index);
    const last = Array.from({ length: terminal.cols }, (_, back) => terminal.cols - 1 - back).find((x) => !BORDER_GLYPH.test(line.getCell(x)?.getChars() ?? ''));
    const col = (last ?? 0) + (line.getCell(last ?? 0)?.getWidth() || 1) + 1;
    if (col + MARK_COLS <= terminal.cols && isBlankAt({ line, col })) return { line: index, col };
    return isBlankAt({ line: buffer.getLine(index + 1), col: 0 }) ? { line: index + 1, col: 0 } : null;
  };
  const drawMarks = (terminal) => {
    const record = recordOf(terminal);
    const screen = terminal.element?.querySelector('.xterm-screen');
    if (!screen) return;
    const top = terminal.buffer.active.viewportY;
    const spots = record.located.flatMap(({ line, mood }) => {
      const spot = spotOf({ terminal, line });
      const row = spot ? spot.line - top : -1;
      return row >= 0 && row < terminal.rows ? [{ row, col: spot.col, mood }] : [];
    });
    const key = `${terminal.cols}x${terminal.rows}:${terminal.options.fontSize}:${spots.map(({ row, col, mood }) => `${row},${col},${mood}`).join(';')}`;
    if (record.drawnKey === key) return;
    record.drawnKey = key;
    const existing = screen.querySelector(`.${MARKS_CLASS}`);
    if (!spots.length) return existing?.remove();
    const cellWidth = screen.clientWidth / terminal.cols;
    const cellHeight = screen.clientHeight / terminal.rows;
    const layer = existing ?? Object.assign(document.createElement('div'), { className: MARKS_CLASS });
    [...layer.children].slice(spots.length).forEach((node) => node.remove());
    spots.forEach(({ row, col, mood }, index) => {
      const node = layer.children[index] ?? layer.appendChild(makeMood());
      paint({ node, name: mood, x: col * cellWidth, y: row * cellHeight + (cellHeight - imageOf(mood).height) / 2 });
    });
    if (!existing) screen.append(layer);
  };
  const scan = (terminal) => {
    const record = recordOf(terminal);
    record.scanTimer = null;
    record.scannedAt = performance.now();
    if (isHidden(terminal)) return;
    const buffer = terminal.buffer.active;
    const from = Math.max(0, buffer.viewportY - CONTEXT_ROWS);
    const lines = linesBetween({ buffer, from, to: buffer.viewportY + terminal.rows });
    record.located = calc.turnsOnScreen({ lines, turns: record.turns }).map(({ row, mood }) => ({ line: from + row, text: lines[row], mood }));
    drawMarks(terminal);
  };
  const scheduleScan = (terminal) => {
    const record = recordOf(terminal);
    if (record.scanTimer !== null) return;
    record.scanTimer = setTimeout(() => scan(terminal), Math.max(0, record.scannedAt + SCAN_MS - performance.now()));
  };
  // screenKey：終端機內容版本＋捲到哪裡（terminal.js 算的），沒變就什麼都不做
  const onRender = ({ terminal, screenKey }) => {
    const record = records.get(terminal);
    if (!record?.turns.size || record.screenKey === screenKey || !isOn('avatarMood') || isHidden(terminal)) return;
    record.screenKey = screenKey;
    // 重找之前先跟上捲動；那一列的字已經不一樣的先收掉，才不會有一瞬間貼在別人的字旁邊
    if (record.located.length) {
      const buffer = terminal.buffer.active;
      record.located = record.located.filter(({ line, text }) => buffer.getLine(line)?.translateToString(true) === text);
      drawMarks(terminal);
    }
    scheduleScan(terminal);
  };

  // ---- 這一輪 ----
  const captureTurn = ({ terminal, turnNumber }) => {
    const record = recordOf(terminal);
    if (record.turnNumber !== turnNumber || !record.isTurnOver || !record.mood) return;
    const buffer = terminal.buffer.active;
    // 全螢幕模式往回捲時，輸入框上面是舊的內容，不是這一輪的結尾：這一輪就不記，免得貼錯
    if (buffer.type === 'alternate' && record.hasScrolledUp) return;
    const key = calc.turnEndKey(linesBetween({ buffer, from: Math.max(0, buffer.baseY - CONTEXT_ROWS), to: buffer.baseY + terminal.rows }));
    if (!key || key === record.turnKey) return;
    const isNew = !record.turns.has(key);
    record.turns = calc.rememberTurn({ turns: record.turns, key, mood: record.mood, replacedKey: record.turnKey });
    // 跟以前某一輪共用的記號不能因為這一輪又印了東西就拿掉
    record.turnKey = isNew ? key : null;
    scheduleScan(terminal);
  };
  const onMessage = (message) => {
    if (message.type !== 'agentStatus' && message.type !== 'agentTurnFailed') return;
    const terminal = api().getTerminal(message.id);
    if (!terminal) return;
    const record = recordOf(terminal);
    // 緊接在做完的訊息後面送來，早於第一次 captureTurn
    if (message.type === 'agentTurnFailed') {
      record.mood = 'sweat';
      return;
    }
    if (message.status === 'active') {
      if (record.isTurnOver) Object.assign(record, { mood: null, isTurnOver: false, turnNumber: record.turnNumber + 1, turnKey: null, hasScrolledUp: false });
      return;
    }
    // awaitingInput 是 false 才是剛做完一輪：重新連線補送的沒帶這個欄位，閒置提醒是 true
    if (message.status !== 'waiting' || message.awaitingInput !== false) return;
    Object.assign(record, { mood: 'happy', isTurnOver: true });
    const { turnNumber } = record;
    CAPTURE_DELAYS_MS.forEach((delay) => setTimeout(() => captureTurn({ terminal, turnNumber }), delay));
  };
  const agentOf = (terminal) => (app().terminalState().agentIds ?? []).find((id) => api()?.getTerminal(id) === terminal) ?? null;
  const isWaitingForUser = (terminal) => {
    const agentId = agentOf(terminal);
    const character = agentId === null ? null : api().getOffice()?.officeState.characters.get(agentId);
    return Boolean(character && app().waitingKindOf?.({ character, tools: api().getState()?.agentTools?.[agentId] ?? [] }));
  };
  // terminal.js 定時檢查顯示中的終端機時順便叫（每半秒，看不到時不跑）
  const tick = (terminal) => {
    recordOf(terminal).isWaiting = isOn('avatarMood') && isWaitingForUser(terminal);
  };

  // ---- 摸頭 ----
  const spoken = { last: null };
  const showHearts = ({ layer, center }) => {
    const isStill = isCalm();
    const { width } = imageOf('heart');
    Array.from({ length: isStill ? 1 : HEART_COUNT }, (_, index) => index).forEach((index) => {
      const heart = makeMood();
      const x = center + (index - (isStill ? 0 : (HEART_COUNT - 1) / 2)) * width - width / 2;
      paint({ node: heart, name: 'heart', x, y: 4 });
      layer.append(heart);
      if (!isStill) {
        const at = ({ y, scale }) => `translate(${Math.round(x)}px, ${y}px) scale(${scale})`;
        heart.animate(
          [{ transform: at({ y: 26, scale: 0.4 }), opacity: 0 }, { transform: at({ y: 12, scale: 1.1 }), opacity: 1, offset: 0.3 }, { transform: at({ y: -8, scale: 1 }), opacity: 0 }],
          { duration: HEART_MS, delay: index * 90, easing: 'ease-out', fill: 'both' },
        );
      }
      setTimeout(() => heart.remove(), HEART_MS + HEART_COUNT * 90);
    });
  };
  const showLine = ({ layer, left }) => {
    const lines = funCalc.linesOf({ settings: window.__paOfficeFun.settings(), id: 'petted' });
    layer.querySelector('.pa-pet-line')?.remove();
    if (!lines.length) return;
    spoken.last = funCalc.pickLine({ lines, last: spoken.last, roll: Math.random() });
    // 台詞是使用者打的字：只當純文字
    const bubble = Object.assign(document.createElement('div'), { className: 'pa-pet-line', textContent: spoken.last });
    bubble.style.left = `${left}px`;
    layer.append(bubble);
    setTimeout(() => bubble.remove(), LINE_MS);
  };
  const pet = ({ layer, avatar, width }) => {
    showHearts({ layer, center: width / 2 });
    showLine({ layer, left: width + 4 });
    if (isCalm()) return;
    // 被摸得縮一下
    avatar.style.transformOrigin = '50% 100%';
    avatar.animate([{ transform: 'none' }, { transform: 'scale(1.12, 0.84)' }, { transform: 'scale(0.96, 1.05)' }, { transform: 'none' }], { duration: 380, easing: 'ease-out' });
  };
  // 按下照樣往上傳給 xterm：從頭像開始拖曳也能選字、點了焦點還在終端機；放開時沒有拖曳才算摸頭
  const makeHit = ({ terminal, layer, avatar }) => {
    const hit = Object.assign(document.createElement('div'), { className: 'pa-pet-hit' });
    const pressed = { x: 0, y: 0 };
    hit.addEventListener('pointerdown', ({ clientX, clientY }) => Object.assign(pressed, { x: clientX, y: clientY }));
    hit.addEventListener('click', ({ clientX, clientY, detail }) => {
      if (Math.hypot(clientX - pressed.x, clientY - pressed.y) > DRAG_PX) return;
      // 連點會被 xterm 當成選取頭像底下的字
      if (detail > 1) terminal.clearSelection();
      pet({ layer, avatar, width: avatar.width });
    });
    return hit;
  };

  // ---- 頭像上的東西：表情與點擊區放在同一層，跟著頭像走 ----
  const placedKeys = new WeakMap();
  const placeOnAvatar = ({ terminal, screen, avatar, top }) => {
    const record = recordOf(terminal);
    const canPet = isOn('petting');
    const mood = isOn('avatarMood') ? (record.isWaiting ? 'hand' : record.mood) : null;
    const existing = screen.querySelector(`.${LAYER_CLASS}`);
    if (!canPet && !mood) return existing?.remove();
    const { width, height } = avatar;
    const key = `${top}:${width}x${height}:${mood}:${canPet}`;
    if (existing && placedKeys.get(existing) === key) return;
    const layer = existing ?? Object.assign(document.createElement('div'), { className: LAYER_CLASS });
    placedKeys.set(layer, key);
    layer.style.top = `${top}px`;
    // 頭像是畫布中間的正方形（terminal.js 的 drawAvatar），點擊區只蓋那一塊
    const hit = layer.querySelector('.pa-pet-hit');
    if (!canPet) hit?.remove();
    else {
      const node = hit ?? layer.appendChild(makeHit({ terminal, layer, avatar }));
      Object.assign(node.style, { left: `${Math.round((width - height) / 2)}px`, width: `${height}px`, height: `${height}px` });
    }
    const badge = layer.querySelector(':scope > .pa-mood-badge');
    if (!mood) badge?.remove();
    else {
      const node = badge ?? layer.appendChild(makeMood());
      node.classList.add('pa-mood-badge');
      const isChanged = node.dataset.name !== mood;
      paint({ node, name: mood, x: width - imageOf(mood).width, y: 0 });
      if (isChanged && !isCalm()) node.animate([{ scale: 0.3 }, { scale: 1.25 }, { scale: 1 }], { duration: 260, easing: 'ease-out' });
    }
    if (!existing) screen.append(layer);
  };
  const removeFromAvatar = (screen) => screen.querySelector(`.${LAYER_CLASS}`)?.remove();

  // 開關變了：收掉畫好的，開著的由下一次檢查（半秒內）補回來
  const onSwitched = () => {
    document.querySelectorAll(`.${LAYER_CLASS}, .${MARKS_CLASS}`).forEach((node) => node.remove());
    (app().terminalState().agentIds ?? []).forEach((id) => {
      const terminal = api()?.getTerminal(id);
      if (!terminal || !records.has(terminal)) return;
      Object.assign(recordOf(terminal), { located: [], drawnKey: '' });
      if (isOn('avatarMood')) scheduleScan(terminal);
    });
  };
  // 使用者在終端機裡往回捲過：全螢幕模式的 captureTurn 要知道
  const markScrolledUp = (target) => {
    const xtermEl = target instanceof Element ? target.closest('.xterm') : null;
    const terminal = xtermEl ? app().terminalOf(xtermEl) : null;
    if (terminal) recordOf(terminal).hasScrolledUp = true;
  };

  // 設定裡的預覽：同一套圖貼在示範頭像上。容器被清掉時計時器自己停
  const DEMO_MOOD_MS = 1500;
  const demo = ({ container, avatar, kind }) => {
    const layer = Object.assign(document.createElement('div'), { className: LAYER_CLASS });
    const frame = document.createElement('div');
    frame.className = 'pa-mood-demo';
    Object.assign(frame.style, { position: 'relative', width: `${avatar.width}px`, height: `${avatar.height}px`, margin: '70px 0 0 40px', alignSelf: 'flex-start' });
    layer.style.width = `${avatar.width}px`;
    frame.append(avatar, layer);
    container.replaceChildren(frame);
    if (kind === 'pet') {
      avatar.style.cursor = 'pointer';
      avatar.addEventListener('click', () => pet({ layer, avatar, width: avatar.width }));
      return pet({ layer, avatar, width: avatar.width });
    }
    const badge = layer.appendChild(makeMood());
    const moods = ['happy', 'sweat', 'hand'];
    const show = (index) => {
      if (!badge.isConnected) return;
      const name = moods[index % moods.length];
      paint({ node: badge, name, x: avatar.width - imageOf(name).width, y: 0 });
      setTimeout(() => show(index + 1), DEMO_MOOD_MS);
    };
    show(0);
  };

  window.__paAvatarMood = Object.freeze({ onRender, tick, placeOnAvatar, removeFromAvatar, demo });

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: STYLE }));
    window.addEventListener('wheel', ({ target, deltaY }) => deltaY < 0 && markScrolledUp(target), { capture: true, passive: true });
    window.addEventListener('keydown', ({ target, key }) => key === 'PageUp' && markScrolledUp(target), true);
    api()?.onMessage(onMessage);
    window.__paOfficeFun?.onChange(onSwitched);
  };
  // 接口（window.__pixelAgents）是前端的程式建立的：等整頁載入完
  if (document.readyState === 'complete') start();
  else window.addEventListener('load', start, { once: true });
})();
