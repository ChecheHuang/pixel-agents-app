// 使用者自己養的一隻寵物（規則與存檔在 Rust 的 pet.rs；造型跟 agent 身邊的小怪獸同一套，見 pets.js 的 __paPetSprites）。
// - 還沒領養：辦公室裡（終端機畫面時在左邊頭像欄底部）有一顆蛋，點了挑種類、取名字
// - 辦公室畫面：在 agent 之間閒逛；有 agent 在等你時跑過去跳、頭上冒「!」；心情低落時坐著冒「…」
// - 終端機畫面：小小一隻坐在左邊頭像欄的底部（不擋終端機的字）
// - 點牠開面板：摸摸頭、餵食（果實是 agent 完成一輪工作掉的）、丟球、把戲、配件、改名；有 agent 在等你時可以直接跳過去
// - 每秒看一次 agent 的狀態：完成一輪工作、使用者回答了問題，就告訴 Rust 加經驗（不另外輪詢別的東西）
// - 進化：幼年小一號、成長期原尺寸、完全體大一號並帶各自的光環粒子
// 視窗看不到時不畫；省電模式時每半秒畫一次、不走動
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const OFFICE_CANVAS_CLASS = 'pa-my-pet';
  const CORNER_ID = 'pa-my-pet-corner';
  const PANEL_ID = 'pa-my-pet-panel';
  const SPECIES_LABEL = { coal: '炭球', jelly: '泡泡水母', spark: '電光刺蝟', shroom: '星斑菇' };
  const STAGE_LABEL = ['幼年', '成長期', '完全體'];
  // 進化階段的大小（像素格的倍數）
  const STAGE_SCALE = [0.7, 1, 1.3];
  // 完全體的光環粒子顏色
  const AURA_COLOR = { coal: '#ffb347', jelly: '#bfe9ff', spark: '#ffe95c', shroom: '#c9f2a8' };
  // 頭頂、眼睛、肚子在造型的第幾列（配件放的位置）
  const ANCHOR = { coal: { top: 3, eyes: 5, belly: 7 }, jelly: { top: 1, eyes: 4, belly: 5 }, spark: { top: 1, eyes: 4, belly: 6 }, shroom: { top: 0, eyes: 6, belly: 7 } };
  // 配件的像素圖（以造型中線為中心）；at：放在 top 的上面、eyes 那列、belly 那列
  const ACCESSORY_ART = {
    hat: { at: 'top', rows: ['..XXXX..', '..XXXX..', '..bbbb..', 'XXXXXXXX'], colors: { X: '#3b5bdb', b: '#ffd23f' } },
    scarf: { at: 'belly', rows: ['XXXXXXXX', '.....XX.', '.....X..'], colors: { X: '#e03131' } },
    glasses: { at: 'eyes', rows: ['XXX.XXX', 'XwX-XwX', 'XXX.XXX'], colors: { X: '#1a1a1a', w: '#9fd8ff', '-': '#1a1a1a' } },
    crown: { at: 'top', rows: ['Y..Y..Y', 'YrYYYrY', 'YYYYYYY'], colors: { Y: '#ffd23f', r: '#e03131' } },
  };
  const EGG = { rows: ['...XX...', '..XXXX..', '.XXsXXX.', '.XXXXsX.', 'XXsXXXXX', 'XXXXXsXX', '.XXXXXX.', '..XXXX..'], colors: { X: '#f5ecd7', s: '#e0a96d' } };
  const BALL = { rows: ['.XX.', 'XwXX', 'XXXX', '.XX.'], colors: { X: '#ff6b6b', w: '#ffffff' } };
  // 走路速度（辦公室世界座標 px／秒）、到了以後停多久換下一個地方
  const WALK_SPEED = 28;
  const WANDER_PAUSE = { min: 4, max: 10 };
  const WANDER_SPREAD = { x: 28, y: 10 };
  const TELEPORT_DISTANCE = 200;
  const FRAME_MS = 1000 / 30;
  const POWER_SAVE_MS = 500;
  const MAX_FRAME_SEC = 0.05;
  const EVENT_CHECK_MS = 1000;
  // agent 至少連續工作這麼久，結束時才算「完成一輪」（避免工具之間短暫停頓也算）
  const MIN_TURN_MS = 5000;
  const TRICK_SEC = 2;
  const CORNER_SIZE = 56;
  const CORNER_CELL = 3;
  const CORNER_MARGIN = 10;
  // ui-kit.js 的對話框
  const UI_DIALOG_ID = 'pa-ui-dialog';

  const app = () => window.__pixelAgentsApp;
  const sprites = () => window.__paPetSprites;
  const between = ({ min, max }) => min + Math.random() * (max - min);
  const todayKey = () => {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  };

  // ---- 寵物資料（Rust 給的樣子）----
  const pet = { view: null };
  const effects = { hearts: [], banner: null, trick: null, ball: null };
  const refreshView = async () => {
    pet.view = await invoke('pet_state').catch(() => null);
    renderPanel();
  };
  // 做一個動作；升級、進化時慶祝一下
  const act = async ({ action, trick = null }) => {
    const before = pet.view;
    const next = await invoke('pet_act', { action, today: todayKey(), trick });
    pet.view = next;
    if (before?.isAdopted && next.level > before.level) celebrate(next.stage > before.stage ? `進化成${STAGE_LABEL[next.stage]}！` : `升到 ${next.level} 級！`);
    renderPanel();
    return next;
  };
  const celebrate = (text) => {
    effects.banner = { text, time: 0 };
    addHearts(6);
  };
  const addHearts = (count) => {
    effects.hearts = [...effects.hearts, ...Array.from({ length: count }, () => ({ dx: between({ min: -8, max: 8 }), rise: 0, life: between({ min: 0.9, max: 1.4 }) }))];
  };

  // ---- 畫圖 ----
  const drawGrid = ({ ctx, rows, colors, left, top, cell }) =>
    rows.forEach((row, y) =>
      [...row].forEach((ch, x) => {
        if (!colors[ch]) return;
        ctx.fillStyle = colors[ch];
        ctx.fillRect(Math.round(left + x * cell), Math.round(top + y * cell), Math.ceil(cell), Math.ceil(cell));
      }),
    );
  // 寵物＋配件；left／top 是造型左上角，cell 是一格像素的大小（裝置像素）
  const drawPet = ({ ctx, view, frame, left, top, cell, isFlipped }) => {
    const { PETS, SPRITE_W } = sprites();
    const spec = PETS[view.species];
    const rows = spec.frames[frame].map((row) => (isFlipped ? [...row].reverse().join('') : row));
    drawGrid({ ctx, rows, colors: spec.palette, left, top, cell });
    const art = view.equipped && ACCESSORY_ART[view.equipped];
    if (!art) return;
    const anchor = ANCHOR[view.species];
    const width = art.rows[0].length;
    const artLeft = left + ((SPRITE_W - width) / 2) * cell;
    const row = art.at === 'top' ? anchor.top - art.rows.length + 1 : art.at === 'eyes' ? anchor.eyes - 1 : anchor.belly;
    drawGrid({ ctx, rows: art.rows, colors: art.colors, left: artLeft, top: top + row * cell, cell });
  };
  const drawEgg = ({ ctx, left, top, cell, wobble }) => {
    ctx.save();
    ctx.translate(left + 4 * cell, top + 8 * cell);
    ctx.rotate(wobble);
    drawGrid({ ctx, rows: EGG.rows, colors: EGG.colors, left: -4 * cell, top: -8 * cell, cell });
    ctx.restore();
  };
  // 頭上的符號（!、…、z）
  const drawMark = ({ ctx, text, x, y, size, color }) => {
    ctx.font = `bold ${Math.round(size)}px monospace`;
    ctx.fillStyle = color;
    ctx.textAlign = 'center';
    ctx.fillText(text, x, y);
    ctx.textAlign = 'start';
  };
  const drawHearts = ({ ctx, x, y, cell, dt }) => {
    effects.hearts = effects.hearts.map((heart) => ({ ...heart, rise: heart.rise + dt })).filter((heart) => heart.rise < heart.life);
    effects.hearts.forEach((heart) => {
      ctx.globalAlpha = 1 - heart.rise / heart.life;
      drawMark({ ctx, text: '♥', x: x + heart.dx * cell, y: y - heart.rise * 14 * cell, size: cell * 6, color: '#ff6b9d' });
    });
    ctx.globalAlpha = 1;
  };
  const drawAura = ({ ctx, view, x, y, cell, time }) => {
    if (view.stage < 2) return;
    ctx.fillStyle = AURA_COLOR[view.species];
    Array.from({ length: 6 }, (_, i) => i).forEach((i) => {
      const phase = (time * 0.6 + i / 6) % 1;
      ctx.globalAlpha = 0.8 * (1 - phase);
      ctx.fillRect(Math.round(x + Math.sin(i * 2.1 + time) * 7 * cell), Math.round(y - phase * 16 * cell), Math.ceil(cell), Math.ceil(cell));
    });
    ctx.globalAlpha = 1;
  };
  const drawBanner = ({ ctx, x, y, cell, dt }) => {
    if (!effects.banner) return;
    effects.banner = { ...effects.banner, time: effects.banner.time + dt };
    if (effects.banner.time > 3) {
      effects.banner = null;
      return;
    }
    ctx.globalAlpha = Math.min(1, 3 - effects.banner.time);
    drawMark({ ctx, text: effects.banner.text, x, y: y - 6 * cell, size: Math.max(12, cell * 5), color: '#ffe066' });
    ctx.globalAlpha = 1;
  };

  // 畫一隻寵物在 (x, y)＝腳底中間（裝置像素），回傳碰撞框（CSS px 用不到，呼叫端自己換）
  const paint = ({ ctx, view, x, y, baseCell, time, dt, hop, isFlipped, mark }) => {
    const { SPRITE_W, SPRITE_H } = sprites();
    const cell = baseCell * STAGE_SCALE[view.stage];
    const trickSpin = effects.trick && effects.trick.id === 'spin' ? Math.floor(effects.trick.time * 8) % 2 === 1 : false;
    const frame = Math.floor(time / (view.isSad ? 0.8 : 0.3)) % 2;
    const left = x - (SPRITE_W / 2) * cell;
    const top = y - SPRITE_H * cell - hop * cell;
    drawAura({ ctx, view, x, y: top, cell, time });
    if (effects.trick?.id === 'roll') {
      ctx.save();
      ctx.translate(x, y - (SPRITE_H / 2) * cell);
      ctx.rotate(effects.trick.time * Math.PI * 2);
      drawPet({ ctx, view, frame, left: -(SPRITE_W / 2) * cell, top: -(SPRITE_H / 2) * cell, cell, isFlipped });
      ctx.restore();
    } else {
      drawPet({ ctx, view, frame: view.isSad ? 0 : frame, left, top, cell, isFlipped: trickSpin ? !isFlipped : isFlipped });
    }
    if (mark) drawMark({ ctx, text: mark.text, x, y: top - 2 * cell, size: cell * 6, color: mark.color });
    drawHearts({ ctx, x, y: top, cell, dt });
    drawBanner({ ctx, x, y: top, cell, dt });
    return { left, top, width: SPRITE_W * cell, height: SPRITE_H * cell + hop * cell };
  };

  // ---- agent 狀態：誰在等你、事件（完成一輪、回答了）----
  const charactersOf = (props) => [...(props?.officeState?.characters?.values() ?? [])].filter((character) => !character.isSubagent);
  const isWaiting = ({ character, props }) => {
    const tools = props.agentTools?.[character.id] ?? [];
    return Boolean(app().waitingKindOf?.({ character, tools }) || character.waitingAwaitingInput);
  };
  const watched = new Map();
  const checkEvents = () => {
    if (!pet.view?.isAdopted) return;
    const props = app().officeView?.()?.props;
    if (!props) return;
    const now = Date.now();
    const characters = charactersOf(props);
    characters.forEach((character) => {
      const current = { isActive: Boolean(character.isActive), isWaiting: isWaiting({ character, props }) };
      const previous = watched.get(character.id);
      const activeSince = current.isActive ? (previous?.isActive ? previous.activeSince : now) : null;
      watched.set(character.id, { ...current, activeSince });
      // 第一次看到不算（程式剛開、agent 剛出現）
      if (!previous) return;
      if (previous.isActive && !current.isActive && !current.isWaiting && now - previous.activeSince >= MIN_TURN_MS) act({ action: 'agentDone' }).catch(() => {});
      if (previous.isWaiting && !current.isWaiting) act({ action: 'answered' }).catch(() => {});
    });
    const alive = new Set(characters.map((character) => character.id));
    [...watched.keys()].filter((id) => !alive.has(id)).forEach((id) => watched.delete(id));
  };
  const waitingCharacter = (props) => charactersOf(props).find((character) => isWaiting({ character, props })) ?? null;

  // ---- 辦公室裡的寵物 ----
  const walker = { x: null, y: null, target: null, pauseUntil: 0, isFlipped: false, time: 0, hitbox: null };
  const pickWanderTarget = ({ props, now }) => {
    const characters = charactersOf(props);
    if (characters.length === 0) return null;
    const shown = characters.find((character) => character.id === app().terminalState?.().shownAgentId);
    const anchor = shown ?? characters[Math.floor(Math.random() * characters.length)];
    walker.pauseUntil = now + between(WANDER_PAUSE) * 1000;
    return { x: anchor.x + between({ min: -WANDER_SPREAD.x, max: WANDER_SPREAD.x }), y: anchor.y + 8 + between({ min: -WANDER_SPREAD.y, max: WANDER_SPREAD.y }) };
  };
  const stepWalker = ({ props, dt, now, isPowerSave }) => {
    const waiting = waitingCharacter(props);
    if (walker.x === null) {
      const first = charactersOf(props)[0];
      Object.assign(walker, { x: (first?.x ?? 100) + 20, y: (first?.y ?? 100) + 8 });
    }
    // 球丟出去了：追球，追到再跑回來
    if (effects.ball) {
      const ball = effects.ball;
      walker.target = ball.isReturning ? ball.from : { x: ball.x, y: ball.y };
    } else if (waiting && !pet.view?.isSad) {
      walker.target = { x: waiting.x + 14, y: waiting.y + 8 };
    } else if (pet.view?.isSad) {
      walker.target = null;
    } else if (!walker.target && now >= walker.pauseUntil) {
      walker.target = pickWanderTarget({ props, now });
    }
    if (!walker.target || isPowerSave) return { isWalking: false, waiting };
    const dx = walker.target.x - walker.x;
    const dy = walker.target.y - walker.y;
    const distance = Math.hypot(dx, dy);
    if (distance > TELEPORT_DISTANCE) Object.assign(walker, { x: walker.target.x, y: walker.target.y });
    const speed = effects.ball ? WALK_SPEED * 2.2 : WALK_SPEED;
    const stepSize = Math.min(distance, speed * dt);
    if (distance < 0.5) {
      if (effects.ball && !effects.ball.isReturning) effects.ball = { ...effects.ball, isReturning: true };
      else if (effects.ball?.isReturning) finishBall();
      else if (!waiting) walker.target = null;
      return { isWalking: false, waiting };
    }
    walker.isFlipped = dx < 0;
    walker.x += (dx / distance) * stepSize;
    walker.y += (dy / distance) * stepSize;
    return { isWalking: true, waiting };
  };
  const finishBall = () => {
    effects.ball = null;
    act({ action: 'play' })
      .then(() => addHearts(4))
      .catch(() => {});
  };

  const officeCanvasOf = (container) =>
    container.querySelector(`:scope > .${OFFICE_CANVAS_CLASS}`) ??
    (() => {
      const canvas = document.createElement('canvas');
      canvas.className = OFFICE_CANVAS_CLASS;
      container.prepend(canvas);
      return canvas;
    })();

  const markOf = ({ waiting, view }) => {
    if (waiting && !view.isSad) return { text: '!', color: '#ffd23f' };
    if (view.isSad) return { text: '…', color: '#c8d0ff' };
    return null;
  };

  const drawOffice = ({ view, dt, now, isPowerSave }) => {
    const office = app().officeView?.();
    if (!office || !app().isOfficeVisible?.(office.container)) return false;
    const { container, props, map } = office;
    const rect = container.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return false;
    const canvas = officeCanvasOf(container);
    const dpr = window.devicePixelRatio || 1;
    const width = Math.round(rect.width * dpr);
    const height = Math.round(rect.height * dpr);
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, width, height);
    const baseCell = Math.max(1, map.px * dpr);
    if (!view?.isAdopted) {
      const first = charactersOf(props)[0];
      const eggX = map.x((first?.x ?? 100) + 24) * dpr;
      const eggY = map.y((first?.y ?? 100) + 8) * dpr;
      drawEgg({ ctx, left: eggX - 4 * baseCell, top: eggY - 8 * baseCell, cell: baseCell, wobble: Math.sin(now / 300) * 0.12 });
      walker.hitbox = { left: (eggX - 4 * baseCell) / dpr, top: (eggY - 8 * baseCell) / dpr, width: (8 * baseCell) / dpr, height: (8 * baseCell) / dpr };
      return true;
    }
    walker.time += dt;
    if (effects.trick) effects.trick = effects.trick.time + dt > TRICK_SEC ? null : { ...effects.trick, time: effects.trick.time + dt };
    const { isWalking, waiting } = stepWalker({ props, dt, now, isPowerSave });
    const hopHeight = waiting && !view.isSad ? 6 : effects.trick?.id === 'dance' ? 4 : isWalking ? 1.5 : 0;
    const hopSpeed = waiting ? 2 : effects.trick?.id === 'dance' ? 3 : 3;
    const hop = isPowerSave ? 0 : Math.abs(Math.sin(walker.time * Math.PI * hopSpeed)) * hopHeight;
    if (effects.ball) {
      const ballX = map.x(effects.ball.isReturning ? walker.x : effects.ball.x) * dpr;
      const ballY = map.y((effects.ball.isReturning ? walker.y - 6 : effects.ball.y)) * dpr;
      drawGrid({ ctx, rows: BALL.rows, colors: BALL.colors, left: ballX - 2 * baseCell, top: ballY - 4 * baseCell, cell: baseCell });
    }
    const box = paint({ ctx, view, x: map.x(walker.x) * dpr, y: map.y(walker.y) * dpr, baseCell, time: walker.time, dt, hop, isFlipped: walker.isFlipped, mark: markOf({ waiting, view }) });
    walker.hitbox = { left: box.left / dpr, top: box.top / dpr, width: box.width / dpr, height: box.height / dpr };
    return true;
  };

  // ---- 終端機畫面：頭像欄底部的小寵物 ----
  const corner = { time: 0 };
  const cornerCanvas = () =>
    document.getElementById(CORNER_ID) ??
    (() => {
      const canvas = Object.assign(document.createElement('canvas'), { id: CORNER_ID, title: '你的寵物（點牠互動）' });
      canvas.addEventListener('click', (event) => openPanel({ x: event.clientX, y: event.clientY }));
      document.body.append(canvas);
      return canvas;
    })();
  const hideCorner = () => {
    const canvas = document.getElementById(CORNER_ID);
    if (canvas && canvas.style.display !== 'none') canvas.style.display = 'none';
  };
  const drawCorner = ({ view, dt, now, isPowerSave }) => {
    const column = app().avatarColumn?.();
    const rect = column?.getBoundingClientRect();
    if (!rect || rect.width === 0) return hideCorner();
    const canvas = cornerCanvas();
    const size = CORNER_SIZE;
    const wanted = { display: 'block', left: `${Math.round(rect.left + (rect.width - size) / 2)}px`, top: `${Math.round(rect.bottom - size - CORNER_MARGIN)}px` };
    Object.entries(wanted).filter(([key, value]) => canvas.style[key] !== value).forEach(([key, value]) => (canvas.style[key] = value));
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== size * dpr) canvas.width = size * dpr;
    if (canvas.height !== size * dpr) canvas.height = size * dpr;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    const cell = (CORNER_CELL * dpr) / (view?.stage === 2 ? 1.3 : 1);
    if (!view?.isAdopted) return drawEgg({ ctx, left: canvas.width / 2 - 4 * cell, top: canvas.height - 10 * cell, cell, wobble: Math.sin(now / 300) * 0.12 });
    corner.time += dt;
    if (effects.trick) effects.trick = effects.trick.time + dt > TRICK_SEC ? null : { ...effects.trick, time: effects.trick.time + dt };
    const props = app().officeView?.()?.props;
    const waiting = props ? waitingCharacter(props) : null;
    const hop = isPowerSave ? 0 : waiting && !view.isSad ? Math.abs(Math.sin(corner.time * Math.PI * 2)) * 4 : effects.trick?.id === 'dance' ? Math.abs(Math.sin(corner.time * Math.PI * 3)) * 3 : 0;
    paint({ ctx, view, x: canvas.width / 2, y: canvas.height - 2 * dpr, baseCell: cell, time: corner.time, dt, hop, isFlipped: false, mark: markOf({ waiting, view }) });
  };

  // ---- 迴圈 ----
  const loop = { last: 0, timer: null };
  const frame = (now) => {
    const isPowerSave = Boolean(window.__paPowerSave?.isOn());
    scheduleNext(isPowerSave);
    if (document.hidden) return;
    const dt = Math.min(MAX_FRAME_SEC, (now - (loop.last || now)) / 1000);
    loop.last = now;
    const view = pet.view;
    if (!view) return;
    const isOfficeDrawn = drawOffice({ view, dt, now, isPowerSave });
    if (isOfficeDrawn) hideCorner();
    else drawCorner({ view, dt, now, isPowerSave });
  };
  // 一般用 requestAnimationFrame（ticker.js 已經把整頁限制在 30 fps 以下）；省電模式改成每半秒一次
  const scheduleNext = (isPowerSave) => {
    if (isPowerSave) {
      loop.timer = setTimeout(() => frame(performance.now()), POWER_SAVE_MS);
      return;
    }
    requestAnimationFrame((now) => (now - loop.last >= FRAME_MS - 2 ? frame(now) : scheduleNext(false)));
  };

  // 辦公室畫布不吃滑鼠：在辦公室上點到寵物（或蛋）的位置就開面板
  const onOfficePointer = (event) => {
    const office = app().officeView?.();
    const box = walker.hitbox;
    if (!office || !box || !office.container.contains(event.target)) return;
    const rect = office.container.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const pad = 4;
    if (x < box.left - pad || x > box.left + box.width + pad || y < box.top - pad || y > box.top + box.height + pad) return;
    event.preventDefault();
    event.stopPropagation();
    openPanel({ x: event.clientX, y: event.clientY });
  };

  // ---- 面板 ----
  const panelState = { x: 0, y: 0, mode: 'main', error: '', species: 'coal', name: '' };
  const make = ({ tag = 'div', className = '', text = '', attributes = {} }) => {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text) element.textContent = text;
    Object.entries(attributes).forEach(([key, value]) => element.setAttribute(key, value));
    return element;
  };
  const button = ({ text, title = '', onClick, isDisabled = false, isPrimary = false }) => {
    const element = make({ tag: 'button', className: `pa-pet-btn${isPrimary ? ' pa-pet-primary' : ''}`, text, attributes: { type: 'button', title } });
    element.disabled = isDisabled;
    element.addEventListener('click', onClick);
    return element;
  };
  const bar = ({ label, value, max, color }) => {
    const row = make({ className: 'pa-pet-bar' });
    const fill = make({ className: 'pa-pet-fill' });
    fill.style.width = `${Math.round((Math.max(0, value) / Math.max(1, max)) * 100)}%`;
    fill.style.background = color;
    const track = make({ className: 'pa-pet-track' });
    track.append(fill);
    row.append(make({ tag: 'span', text: label }), track);
    return row;
  };
  const speciesPreview = ({ species, stage = 1, equipped = null }) => {
    const canvas = make({ tag: 'canvas', className: 'pa-pet-preview' });
    const dpr = window.devicePixelRatio || 1;
    canvas.width = 64 * dpr;
    canvas.height = 52 * dpr;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    const cell = 3.4 * dpr * (stage === 0 ? 0.8 : stage === 2 ? 1.15 : 1);
    const { SPRITE_W, SPRITE_H } = sprites();
    drawPet({ ctx, view: { species, equipped }, frame: 0, left: canvas.width / 2 - (SPRITE_W / 2) * cell, top: canvas.height - SPRITE_H * cell - 2 * dpr, cell, isFlipped: false });
    return canvas;
  };
  const run = (task) => async () => {
    panelState.error = '';
    try {
      await task();
    } catch (error) {
      panelState.error = String(error?.message ?? error);
    }
    renderPanel();
  };

  const adoptionContent = () => {
    const species = pet.view?.species ?? Object.keys(SPECIES_LABEL);
    const grid = make({ className: 'pa-pet-grid' });
    grid.append(
      ...species.map((id) => {
        const choice = make({ tag: 'button', className: 'pa-pet-choice', attributes: { type: 'button', 'aria-pressed': String(panelState.species === id) } });
        choice.append(speciesPreview({ species: id }), make({ tag: 'span', text: SPECIES_LABEL[id] ?? id }));
        choice.addEventListener('click', () => {
          panelState.species = id;
          renderPanel();
        });
        return choice;
      }),
    );
    const input = make({ tag: 'input', className: 'pa-pet-input', attributes: { placeholder: '幫牠取個名字（12 個字以內）', maxlength: '12' } });
    input.value = panelState.name;
    input.addEventListener('input', () => (panelState.name = input.value));
    const adopt = run(async () => {
      pet.view = await invoke('pet_adopt', { species: panelState.species, name: panelState.name });
      celebrate(`歡迎 ${pet.view.name}！`);
    });
    input.addEventListener('keydown', (event) => event.key === 'Enter' && !event.isComposing && adopt());
    return [make({ tag: 'h3', text: '🥚 領養一隻寵物' }), make({ className: 'pa-pet-note', text: 'agent 完成工作、你跟牠互動，牠就會長大：會進化、學把戲、解鎖配件。' }), grid, input, button({ text: '領養', isPrimary: true, onClick: adopt })];
  };

  const mainContent = () => {
    const view = pet.view;
    const props = app().officeView?.()?.props;
    const waiting = props ? waitingCharacter(props) : null;
    const header = make({ className: 'pa-pet-header' });
    const info = make({ className: 'pa-pet-info' });
    info.append(make({ tag: 'h3', text: `${view.name}` }), make({ className: 'pa-pet-note', text: `${SPECIES_LABEL[view.species] ?? view.species}・${STAGE_LABEL[view.stage]}・Lv.${view.level}` }));
    header.append(speciesPreview({ species: view.species, stage: view.stage, equipped: view.equipped }), info);
    const tricks = view.tricks.filter((trick) => trick.isUnlocked);
    const nextTrick = view.tricks.find((trick) => !trick.isUnlocked);
    const actions = make({ className: 'pa-pet-actions' });
    actions.append(
      button({ text: '🤚 摸摸頭', onClick: run(async () => {
        await act({ action: 'pat' });
        addHearts(3);
      }) }),
      button({ text: `🍎 餵食（${view.fruits}）`, title: 'agent 每完成一輪工作會掉一顆果實', isDisabled: view.fruits === 0, onClick: run(async () => {
        await act({ action: 'feed' });
        addHearts(5);
      }) }),
      button({ text: '⚾ 丟球', title: '在辦公室畫面看牠去撿', onClick: run(async () => throwBall()) }),
      ...tricks.map((trick) => button({ text: `✨ ${trick.label}`, onClick: run(async () => {
        await act({ action: 'trick', trick: trick.id });
        effects.trick = { id: trick.id, time: 0 };
      }) })),
    );
    const accessories = make({ className: 'pa-pet-actions' });
    accessories.append(
      button({ text: view.equipped ? '不戴' : '✓ 不戴', onClick: run(async () => (pet.view = await invoke('pet_equip', { accessory: null }))) }),
      ...view.accessories.map((item) =>
        button({
          text: `${view.equipped === item.id ? '✓ ' : ''}${item.isUnlocked ? item.label : `🔒 ${item.label}（${item.level} 級）`}`,
          isDisabled: !item.isUnlocked,
          onClick: run(async () => (pet.view = await invoke('pet_equip', { accessory: item.id }))),
        }),
      ),
    );
    const rename = button({ text: '✏ 改名', onClick: run(async () => {
      const name = await window.__paUi.ask({ title: '幫寵物改名', value: view.name, placeholder: '12 個字以內' });
      if (name) pet.view = await invoke('pet_rename', { name });
    }) });
    return [
      header,
      bar({ label: `經驗 ${view.xpIntoLevel}／${view.xpForNext}`, value: view.xpIntoLevel, max: view.xpForNext, color: '#8b7bff' }),
      bar({ label: `心情：${view.moodLabel}`, value: view.mood, max: 100, color: view.isSad ? '#868e96' : '#ff8fb0' }),
      ...(waiting ? [button({ text: `❗ ${app().agentNameOf?.(waiting.id) || `Agent ${waiting.id}`} 在等你`, isPrimary: true, onClick: () => {
        closePanel();
        app().activateAgent?.(waiting.id);
      } })] : []),
      actions,
      ...(nextTrick ? [make({ className: 'pa-pet-note', text: `下一個把戲：${nextTrick.label}（${nextTrick.level} 級）` })] : []),
      make({ className: 'pa-pet-section', text: '配件' }),
      accessories,
      make({ className: 'pa-pet-footer' }),
      rename,
    ];
  };

  const renderPanel = () => {
    const panel = document.getElementById(PANEL_ID);
    if (!panel || !pet.view) return;
    const content = pet.view.isAdopted ? mainContent() : adoptionContent();
    panel.replaceChildren(...content, ...(panelState.error ? [make({ className: 'pa-pet-error', text: panelState.error })] : []));
    const width = panel.offsetWidth;
    const height = panel.offsetHeight;
    panel.style.left = `${Math.max(8, Math.min(panelState.x + 12, window.innerWidth - width - 8))}px`;
    panel.style.top = `${Math.max(8, Math.min(panelState.y - height / 2, window.innerHeight - height - 8))}px`;
  };
  const closePanel = () => {
    document.getElementById(PANEL_ID)?.remove();
    document.removeEventListener('pointerdown', onOutside, true);
  };
  const onOutside = (event) => {
    // 點寵物本身由 onOfficePointer／角落畫布自己開關；改名的對話框（ui-kit.js）也不算外面
    if (event.target instanceof Element && event.target.closest(`#${PANEL_ID}, #${CORNER_ID}, #${UI_DIALOG_ID}`)) return;
    closePanel();
  };
  const openPanel = async ({ x, y }) => {
    if (document.getElementById(PANEL_ID)) return closePanel();
    Object.assign(panelState, { x, y, error: '' });
    const panel = make({ className: '', attributes: { id: PANEL_ID, role: 'dialog', 'aria-label': '寵物' } });
    document.body.append(panel);
    document.addEventListener('pointerdown', onOutside, true);
    await refreshView();
  };

  // 丟球：辦公室畫面時球飛到寵物附近，牠去撿回來（撿回來才加經驗）；終端機畫面時直接算玩過
  const throwBall = async () => {
    const office = app().officeView?.();
    if (!office || !app().isOfficeVisible?.(office.container) || walker.x === null) {
      await act({ action: 'play' });
      addHearts(4);
      effects.trick = { id: 'dance', time: 0 };
      return;
    }
    const from = { x: walker.x, y: walker.y };
    effects.ball = { x: walker.x + between({ min: -48, max: 48 }), y: walker.y + between({ min: -16, max: 16 }), from, isReturning: false };
    closePanel();
  };

  const STYLE = `
    .${OFFICE_CANVAS_CLASS} { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; z-index: 2; }
    #${CORNER_ID} { position: fixed; z-index: 35; width: ${CORNER_SIZE}px; height: ${CORNER_SIZE}px; cursor: pointer; display: none; image-rendering: pixelated; }
    #${PANEL_ID} {
      position: fixed; z-index: 1000; width: 300px; max-height: calc(100vh - 16px); overflow: auto; display: flex; flex-direction: column; gap: 8px; padding: 12px; box-sizing: border-box;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small);
    }
    #${PANEL_ID} * { font-family: inherit !important; }
    #${PANEL_ID} h3 { margin: 0; font-size: var(--pa-font-size); }
    #${PANEL_ID} .pa-pet-header { display: flex; align-items: center; gap: 10px; }
    #${PANEL_ID} .pa-pet-preview { width: 64px; height: 52px; image-rendering: pixelated; background: color-mix(in srgb, var(--color-bg-dark, #181828) 70%, transparent); }
    #${PANEL_ID} .pa-pet-note { color: var(--color-text-muted, #ffffff99); line-height: 1.5; }
    #${PANEL_ID} .pa-pet-section { color: var(--color-text-muted, #ffffff99); margin-top: 2px; }
    #${PANEL_ID} .pa-pet-bar { display: grid; grid-template-columns: 1fr; gap: 3px; }
    #${PANEL_ID} .pa-pet-track { height: 8px; background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-pet-fill { height: 100%; }
    #${PANEL_ID} .pa-pet-actions { display: flex; flex-wrap: wrap; gap: 6px; }
    #${PANEL_ID} .pa-pet-btn { padding: 4px 8px; cursor: pointer; color: inherit; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-pet-btn:hover:not(:disabled) { background: var(--color-panel-hover, #3a3a52); }
    #${PANEL_ID} .pa-pet-btn:disabled { opacity: .5; cursor: default; }
    #${PANEL_ID} .pa-pet-primary { background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); color: #fff; }
    #${PANEL_ID} .pa-pet-grid { display: grid; grid-template-columns: repeat(2, 1fr); gap: 6px; }
    #${PANEL_ID} .pa-pet-choice { display: flex; flex-direction: column; align-items: center; gap: 4px; padding: 6px; cursor: pointer; color: inherit; background: var(--color-btn-bg, #2a2a3e); border: 2px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-pet-choice[aria-pressed="true"] { border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-pet-input { padding: 6px 8px; color: inherit; background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a); outline: none; }
    #${PANEL_ID} .pa-pet-error { color: var(--color-status-error, #ff6b6b); }
    #${PANEL_ID} .pa-pet-footer { flex: none; }
  `;

  // 指令面板（command-palette.js）也能打開；位置放在畫面中間偏左
  window.__paPet = { open: () => openPanel({ x: window.innerWidth / 3, y: window.innerHeight / 2 }) };

  const start = () => {
    if (!sprites()) return;
    document.head.append(Object.assign(document.createElement('style'), { textContent: STYLE }));
    document.addEventListener('pointerdown', onOfficePointer, true);
    refreshView();
    // 心情會隨時間變：每 5 分鐘重新拿一次（視窗看不到時不拿）
    window.__paEvery(refreshView, 5 * 60 * 1000);
    window.__paEvery(checkEvents, EVENT_CHECK_MS);
    requestAnimationFrame(frame);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
