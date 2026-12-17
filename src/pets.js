// 辦公室裡的小怪獸夥伴：每個 agent 身邊跟一隻（原創造型，不是任何遊戲的角色），依 agent 狀態做動作。
//   工作中：在旁邊小跳步　等你回覆：用力跳　閒置：坐著打瞌睡、冒 z
// 畫在辦公室上面一張不吃滑鼠的畫布；座標換算、狀態判斷借 agent-status.js 的 officeView／waitingKindOf。
// 哪隻跟哪個 agent 用 agent key 決定並記住（接續同一個對話還是同一隻）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const PETS = {"coal":{"label":"炭球","palette":{"k":"#140c0c","c":"#3a2e2e","g":"#ff8a2a","y":"#ffd23f","w":"#ffffff","e":"#ff5a1f","r":"#ff4a1a"},"frames":[[".....y......","....yry.....","....rgr.....","...kkkkkk...","..kcgccgck..",".kccwcwccck.",".kcgcccgcck.",".kccggcccck.","..kccccgck..","...kkkkkk..."],["....y.......",".....yr.....","....rgy.....","...kkkkkk...","..kcgccgck..",".kcckckccck.",".kcgcccgcck.",".kccggcccck.","..kccccgck..","...kkkkkk..."]]},"jelly":{"label":"泡泡水母","palette":{"k":"#1d3a5c","c":"#7fd3ff","l":"#c8f0ff","w":"#ffffff","e":"#14223a","p":"#ff9fc0"},"frames":[["............","....kkkk....","...kllllk...","..klwccclk..","..kcecceck..","..kpccccpk..","..kkkkkkkk..","..c.c..c.c..","...c.cc.c...","..c..c...c.."],["............","............","....kkkk....","...kllllk...","..klwccclk..","..kcecceck..","..kpccccpk..","..kkkkkkkk..","...c.cc.c...","..c.c..c.c.."]]},"spark":{"label":"電光刺蝟","palette":{"k":"#2a1a3a","v":"#9b6bdc","s":"#6a3fb0","b":"#f2d6ff","w":"#ffffff","e":"#120a1a","z":"#ffe95c","n":"#ff8fb0"},"frames":[["...z..z.....","..zks.ks....",".ksvsvsvk...","ksvsvsvvvk..","kvsvsvvwek..","ksvsvvbbbnk.",".kvvvbbbbk..","..kvvbbbk...","...kk.kk....","............"],["z.....z.....","..zks.ks.z..",".ksvsvsvk...","ksvsvsvvvk..","kvsvsvvwek..","ksvsvvbbbnk.",".kvvvbbbbk..","..kvvbbbk...","...kk.kk....","............"]]},"shroom":{"label":"星斑菇","palette":{"k":"#2a1414","r":"#4a86e0","d":"#2c5bb0","w":"#fff27a","s":"#f5e6c8","e":"#1a1010","p":"#ff9fb0"},"frames":[["....kkkk....","..kkrwrrkk..",".krrrrrwrrk.","kwrrrrrrrrwk","kddddddddddk",".kkssssssk..","..ksesseskk.","..kpssssps..","..kssssssk..","...kk..kk..."],["............","....kkkk....","..kkrwrrkk..",".krrrrrwrrk.","kwrrrrrrrrwk","kddddddddddk",".kkssssssk..","..kskssksk..","..kpssssps..","...kk..kk..."]]}};
  const PET_IDS = Object.keys(PETS);
  // 使用者自己養的寵物（pet.js）用同一套造型
  window.__paPetSprites = { PETS, SPRITE_W: 12, SPRITE_H: 10 };
  const ASSIGN_KEY = 'pixel-agents-app:pets';
  const CANVAS_CLASS = 'pa-pets';
  const SPRITE_W = 12;
  const SPRITE_H = 10;
  // 角色座標是身體中段：往下 8 是腳底（同名牌位置），小怪獸站在角色右側
  const FEET_OFFSET_Y = 8;
  const SIDE_OFFSET_X = 14;
  // 跟隨的平滑程度（每秒追上距離的比例）；切換畫面時距離很遠就直接瞬移
  const FOLLOW_RATE = 5;
  const TELEPORT_DISTANCE = 64;
  const MAX_FRAME_SEC = 0.05;
  const MS_PER_SEC = 1000;
  // 兩格切換的像素動畫，每秒 30 次就夠
  const FRAME_MS = 1000 / 30;
  // 各狀態的動畫：frameSec＝換格速度，hop＝跳的高度（世界 px），hopSec＝一次跳多久
  const MOTION = {
    working: { frameSec: 0.18, hop: 2, hopSec: 0.36 },
    waiting: { frameSec: 0.12, hop: 6, hopSec: 0.5 },
    idle: { frameSec: 0.6, hop: 0, hopSec: 1 },
  };
  const ZZZ_COLOR = '#c8d0ff';

  const app = () => window.__pixelAgentsApp;

  const readAssignments = () => {
    try {
      return JSON.parse(localStorage.getItem(ASSIGN_KEY) ?? '{}');
    } catch {
      return {};
    }
  };

  // 還沒分配的 agent：挑目前最少人用的那隻，讓辦公室裡盡量每隻都出現
  const petOf = (agentId) => {
    const key = app().keyOf(agentId);
    const assignments = readAssignments();
    if (PETS[assignments[key]]) return assignments[key];
    const counts = Object.values(assignments).reduce((acc, id) => ({ ...acc, [id]: (acc[id] ?? 0) + 1 }), {});
    const pet = [...PET_IDS].sort((a, b) => (counts[a] ?? 0) - (counts[b] ?? 0))[0];
    localStorage.setItem(ASSIGN_KEY, JSON.stringify({ ...assignments, [key]: pet }));
    return pet;
  };

  const motionOf = ({ character, props }) => {
    const tools = props.agentTools?.[character.id] ?? [];
    if (app().waitingKindOf?.({ character, tools }) || character.waitingAwaitingInput) return 'waiting';
    return character.isActive ? 'working' : 'idle';
  };

  // 每隻的位置與動畫時間；agent 消失就拿掉
  const followers = new Map();
  const loop = { last: 0 };

  const canvasOf = (container) =>
    container.querySelector(`:scope > .${CANVAS_CLASS}`) ??
    (() => {
      const canvas = document.createElement('canvas');
      canvas.className = CANVAS_CLASS;
      container.prepend(canvas);
      return canvas;
    })();

  // 座標都換成裝置像素再取整，每一格像素大小一致、邊緣不糊
  const drawSprite = ({ ctx, pet, frame, left, top, px, isFlipped }) => {
    const cell = Math.max(1, Math.round(px));
    const originX = Math.round(left);
    const originY = Math.round(top);
    PETS[pet].frames[frame].forEach((row, y) =>
      [...row].forEach((ch, x) => {
        if (ch === '.') return;
        ctx.fillStyle = PETS[pet].palette[ch];
        const col = isFlipped ? SPRITE_W - 1 - x : x;
        ctx.fillRect(originX + col * cell, originY + y * cell, cell, cell);
      }),
    );
  };

  const step = ({ follower, character, dt }) => {
    const target = { x: character.x + SIDE_OFFSET_X, y: character.y + FEET_OFFSET_Y };
    const isFar = Math.hypot(target.x - follower.x, target.y - follower.y) > TELEPORT_DISTANCE;
    const ratio = Math.min(1, dt * FOLLOW_RATE);
    return {
      ...follower,
      x: isFar ? target.x : follower.x + (target.x - follower.x) * ratio,
      y: isFar ? target.y : follower.y + (target.y - follower.y) * ratio,
      // 往左走時面向左
      isFlipped: target.x < follower.x - 0.5 ? true : target.x > follower.x + 0.5 ? false : follower.isFlipped,
      time: follower.time + dt,
    };
  };

  const draw = ({ ctx, map, follower, motion, dpr }) => {
    const spec = MOTION[motion];
    const frame = Math.floor(follower.time / spec.frameSec) % 2;
    const phase = (follower.time % spec.hopSec) / spec.hopSec;
    const hop = spec.hop * Math.sin(phase * Math.PI);
    const left = map.x(follower.x - SPRITE_W / 2) * dpr;
    const top = map.y(follower.y - SPRITE_H - Math.round(hop)) * dpr;
    drawSprite({ ctx, pet: follower.pet, frame: motion === 'idle' ? 0 : frame, left, top, px: map.px * dpr, isFlipped: follower.isFlipped });
    if (motion !== 'idle') return;
    // 打瞌睡：z 慢慢往上飄
    const rise = (follower.time % 2) / 2;
    ctx.globalAlpha = 1 - rise;
    ctx.fillStyle = ZZZ_COLOR;
    ctx.font = `bold ${Math.round(map.px * dpr * 5)}px monospace`;
    ctx.fillText('z', map.x(follower.x + 3) * dpr, map.y(follower.y - SPRITE_H - 2 - rise * 6) * dpr);
    ctx.globalAlpha = 1;
  };

  const tick = (now) => {
    // 省電模式：清掉小怪獸、迴圈停下來；關掉省電時重新開始
    if (window.__paPowerSave?.isOn()) {
      loop.isRunning = false;
      document.querySelectorAll(`.${CANVAS_CLASS}`).forEach((canvas) => canvas.getContext('2d')?.clearRect(0, 0, canvas.width, canvas.height));
      return;
    }
    loop.isRunning = true;
    requestAnimationFrame(tick);
    if (now - (loop.last || 0) < FRAME_MS) return;
    const dt = Math.min(MAX_FRAME_SEC, (now - (loop.last || now)) / MS_PER_SEC);
    loop.last = now;
    const view = app().officeView?.();
    if (!view) return;
    const { container, props, map } = view;
    // 辦公室被終端機、工作區蓋住或視窗不在前景：不畫（小怪獸停在原地，回來再接著走）
    if (!app().isOfficeVisible?.(container)) return;
    const rect = container.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return;
    const canvas = canvasOf(container);
    const dpr = window.devicePixelRatio || 1;
    const width = Math.round(rect.width * dpr);
    const height = Math.round(rect.height * dpr);
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, width, height);

    // 子代理（isSubagent）不配，免得一隻 agent 帶出一串
    const characters = [...props.officeState.characters.values()].filter((c) => !c.isSubagent);
    const aliveIds = new Set(characters.map((c) => c.id));
    [...followers.keys()].filter((id) => !aliveIds.has(id)).forEach((id) => followers.delete(id));
    characters.forEach((character) => {
      const previous = followers.get(character.id) ?? { pet: petOf(character.id), x: character.x + SIDE_OFFSET_X, y: character.y + FEET_OFFSET_Y, isFlipped: false, time: 0 };
      const follower = step({ follower: previous, character, dt });
      followers.set(character.id, follower);
      draw({ ctx, map, follower, motion: motionOf({ character, props }), dpr });
    });
  };

  const start = () => {
    const style = document.createElement('style');
    // 疊在辦公室畫布上、不吃滑鼠；跟對話泡泡層同一層但放最前面，泡泡會蓋在小怪獸上面
    style.textContent = `.${CANVAS_CLASS} { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; z-index: 1; }`;
    document.head.append(style);
    requestAnimationFrame(tick);
    window.__paPowerSave?.onChange((isOn) => {
      if (!isOn && !loop.isRunning) requestAnimationFrame(tick);
    });
  };

  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
