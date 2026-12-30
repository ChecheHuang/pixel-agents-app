// 辦公室裡的小怪獸夥伴：每個 agent 身邊跟一隻（原創造型，不是任何遊戲的角色），依 agent 狀態做動作。
//   工作中：在旁邊小跳步　等你回覆：用力跳　閒置：坐著打瞌睡、冒 z
// 畫在辦公室上面一張不吃滑鼠的畫布；座標換算、狀態判斷借 agent-status.js 的 officeView／waitingKindOf。
// 哪隻跟哪個 agent 用 agent key 決定並記住（接續同一個對話、/clear 之後都還是同一隻）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const PETS = {"coal":{"label":"炭球","palette":{"k":"#140c0c","c":"#3a2e2e","g":"#ff8a2a","y":"#ffd23f","w":"#ffffff","e":"#ff5a1f","r":"#ff4a1a"},"frames":[[".....y......","....yry.....","....rgr.....","...kkkkkk...","..kcgccgck..",".kccwcwccck.",".kcgcccgcck.",".kccggcccck.","..kccccgck..","...kkkkkk..."],["....y.......",".....yr.....","....rgy.....","...kkkkkk...","..kcgccgck..",".kcckckccck.",".kcgcccgcck.",".kccggcccck.","..kccccgck..","...kkkkkk..."]]},"jelly":{"label":"泡泡水母","palette":{"k":"#1d3a5c","c":"#7fd3ff","l":"#c8f0ff","w":"#ffffff","e":"#14223a","p":"#ff9fc0"},"frames":[["............","....kkkk....","...kllllk...","..klwccclk..","..kcecceck..","..kpccccpk..","..kkkkkkkk..","..c.c..c.c..","...c.cc.c...","..c..c...c.."],["............","............","....kkkk....","...kllllk...","..klwccclk..","..kcecceck..","..kpccccpk..","..kkkkkkkk..","...c.cc.c...","..c.c..c.c.."]]},"spark":{"label":"電光刺蝟","palette":{"k":"#2a1a3a","v":"#9b6bdc","s":"#6a3fb0","b":"#f2d6ff","w":"#ffffff","e":"#120a1a","z":"#ffe95c","n":"#ff8fb0"},"frames":[["...z..z.....","..zks.ks....",".ksvsvsvk...","ksvsvsvvvk..","kvsvsvvwek..","ksvsvvbbbnk.",".kvvvbbbbk..","..kvvbbbk...","...kk.kk....","............"],["z.....z.....","..zks.ks.z..",".ksvsvsvk...","ksvsvsvvvk..","kvsvsvvwek..","ksvsvvbbbnk.",".kvvvbbbbk..","..kvvbbbk...","...kk.kk....","............"]]},"shroom":{"label":"星斑菇","palette":{"k":"#2a1414","r":"#4a86e0","d":"#2c5bb0","w":"#fff27a","s":"#f5e6c8","e":"#1a1010","p":"#ff9fb0"},"frames":[["....kkkk....","..kkrwrrkk..",".krrrrrwrrk.","kwrrrrrrrrwk","kddddddddddk",".kkssssssk..","..ksesseskk.","..kpssssps..","..kssssssk..","...kk..kk..."],["............","....kkkk....","..kkrwrrkk..",".krrrrrwrrk.","kwrrrrrrrrwk","kddddddddddk",".kkssssssk..","..kskssksk..","..kpssssps..","...kk..kk..."]]}};
  const PET_IDS = Object.keys(PETS);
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
  // 迴圈停下來之後多久看一次要不要重新開始：有變動訊號時最快這麼久一次，沒訊號時的保底
  const WAKE_MS = 250;
  const WAKE_IDLE_MS = 1000;
  // 各狀態的動畫：frameSec＝換格速度，hop＝跳的高度（世界 px），hopSec＝一次跳多久
  const MOTION = {
    working: { frameSec: 0.18, hop: 2, hopSec: 0.36 },
    waiting: { frameSec: 0.12, hop: 6, hopSec: 0.5 },
    idle: { frameSec: 0.6, hop: 0, hopSec: 1 },
  };
  const ZZZ_COLOR = '#c8d0ff';

  const app = () => window.__pixelAgentsApp;

  // 別的腳本要在辦公室上疊會動的東西時跟這個迴圈共用（office-fun.js 的碎念泡泡、office-ball.js 的球），不另開一條：
  // 辦公室看不到、省電模式時這個迴圈本來就停。只在真的有東西要畫的時候登記，畫完就取消。
  // draw 收到 { ctx, map, dpr, dt, container, characters, followers }；errands：agentId → 小怪獸這一格該去的位置（不跟主人，例如追球）
  const layers = new Set();
  const errands = new Map();
  window.__paOfficeFrame = Object.freeze({
    add: (draw) => {
      layers.add(draw);
      return () => layers.delete(draw);
    },
    errands,
    // 小怪獸平常站在主人的哪裡
    homeOf: (character) => ({ x: character.x + SIDE_OFFSET_X, y: character.y + FEET_OFFSET_Y }),
  });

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

  // agent 的 session 知道了或換了：/clear 是同一個 agent，小怪獸跟著走；/resume 換成另一段對話，換成那段的
  const onSessionsChange = ({ moved }) => {
    localStorage.setItem(ASSIGN_KEY, JSON.stringify(app().rekeyStore({ store: readAssignments(), moved })));
    [...followers].forEach(([agentId, follower]) => followers.set(agentId, { ...follower, pet: petOf(agentId) }));
  };

  // 一隻小怪獸的一格動畫（某個放大倍率、某個方向）先畫成一張小圖，之後每格畫面貼一次就好；
  // 以前每格畫面每隻都一個像素一個像素填（最多 120 次），agent 一多就是每秒幾萬次
  const paintSprite = ({ pet, frame, cell, isFlipped }) => {
    const sprite = document.createElement('canvas');
    sprite.width = SPRITE_W * cell;
    sprite.height = SPRITE_H * cell;
    const ctx = sprite.getContext('2d');
    PETS[pet].frames[frame].forEach((row, y) =>
      [...row].forEach((ch, x) => {
        if (ch === '.') return;
        ctx.fillStyle = PETS[pet].palette[ch];
        const col = isFlipped ? SPRITE_W - 1 - x : x;
        ctx.fillRect(col * cell, y * cell, cell, cell);
      }),
    );
    return sprite;
  };
  // 放大倍率（縮放辦公室、換螢幕）變了就整批重畫：舊倍率的圖用不到了，不留著
  const sprites = { cell: 0, byKey: new Map() };
  const spriteOf = ({ pet, frame, cell, isFlipped }) => {
    if (sprites.cell !== cell) Object.assign(sprites, { cell, byKey: new Map() });
    const key = `${pet}:${frame}:${isFlipped}`;
    if (!sprites.byKey.has(key)) sprites.byKey.set(key, paintSprite({ pet, frame, cell, isFlipped }));
    return sprites.byKey.get(key);
  };
  // 座標都換成裝置像素再取整，每一格像素大小一致、邊緣不糊
  const drawSprite = ({ ctx, pet, frame, left, top, px, isFlipped }) => {
    const cell = Math.max(1, Math.round(px));
    ctx.drawImage(spriteOf({ pet, frame, cell, isFlipped }), Math.round(left), Math.round(top));
  };

  const step = ({ follower, character, dt }) => {
    const errand = errands.get(character.id);
    if (errand) return { ...follower, ...errand, isFlipped: errand.x === follower.x ? follower.isFlipped : errand.x < follower.x, time: follower.time + dt };
    const target = { x: character.x + SIDE_OFFSET_X, y: character.y + FEET_OFFSET_Y };
    const isFar = Math.hypot(target.x - follower.x, target.y - follower.y) > TELEPORT_DISTANCE;
    const ratio = Math.min(1, dt * FOLLOW_RATE);
    return {
      ...follower,
      lift: 0,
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
    // lift：追球時一跳一跳（office-ball.js）
    const top = map.y(follower.y - SPRITE_H - Math.round(hop) - (follower.lift ?? 0)) * dpr;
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

  const clearPets = () => document.querySelectorAll(`.${CANVAS_CLASS}`).forEach((canvas) => canvas.getContext('2d')?.clearRect(0, 0, canvas.width, canvas.height));
  // 辦公室畫面真的看得到（還沒出現、被終端機／工作區蓋住、視窗不在前景都不算）
  const visibleOffice = () => app().officeStage?.() ?? null;

  // 彈出的視窗用它自己的 rAF：app 收起來時主畫面的不會跑
  const frameHost = () => (window.__paOfficePopup && !window.__paOfficePopup.closed ? window.__paOfficePopup : window);
  const nextFrame = () => {
    loop.host = frameHost();
    loop.host.requestAnimationFrame(tick);
  };

  const tick = () => {
    // 兩個視窗的 rAF 時間起點不同，一律用主畫面的時鐘
    const now = performance.now();
    // 省電模式：清掉小怪獸、迴圈停下來；關掉省電時重新開始
    if (window.__paPowerSave?.isOn()) {
      loop.isRunning = false;
      clearPets();
      return;
    }
    if (now - (loop.last || 0) < FRAME_MS) return void nextFrame();
    const dt = Math.min(MAX_FRAME_SEC, (now - (loop.last || now)) / MS_PER_SEC);
    const view = visibleOffice();
    // 辦公室看不到：整個迴圈停下來，不是每一格醒來查一次（小怪獸停在原地，回來時由 wake 重新開始、接著走）
    if (!view) {
      Object.assign(loop, { isRunning: false, last: 0 });
      return;
    }
    loop.last = now;
    nextFrame();
    const { container, props, map } = view;
    // 換地方畫了（彈出、收回）：舊的那層清掉，不留最後一格
    if (loop.container && loop.container !== container) loop.container.querySelector(`:scope > .${CANVAS_CLASS}`)?.remove();
    loop.container = container;
    const rect = container.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return;
    const canvas = canvasOf(container);
    const dpr = container.ownerDocument.defaultView?.devicePixelRatio || 1;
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
      draw({ ctx, map, follower, motion: errands.has(character.id) ? 'working' : motionOf({ character, props }), dpr });
    });
    layers.forEach((drawLayer) => drawLayer({ ctx, map, dpr, dt, container, characters, followers }));
  };

  const start = () => {
    const style = document.createElement('style');
    // 疊在辦公室畫布上、不吃滑鼠；跟對話泡泡層同一層但放最前面，泡泡會蓋在小怪獸上面
    style.textContent = `.${CANVAS_CLASS} { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; z-index: 1; }`;
    document.head.append(style);
    app().onSessionsChange(onSessionsChange);
    const wake = () => {
      // 排著下一格的視窗被關掉了，那一格不會來：當成停了
      if ((loop.isRunning && !loop.host?.closed) || window.__paPowerSave?.isOn() || !visibleOffice()) return;
      loop.isRunning = true;
      nextFrame();
    };
    wake();
    // 迴圈停著的時候：畫面有變動訊號才看辦公室是不是回來了，沒訊號時慢慢保底（見 ticker.js 的 __paOnUiChange）
    window.__paOnUiChange({ task: wake, pollMs: WAKE_MS, idleMs: WAKE_IDLE_MS });
    window.__paPowerSave?.onChange((isOn) => {
      // 迴圈停著（辦公室被蓋住）時開省電，沒有下一格會來清：這裡直接清掉
      if (isOn) clearPets();
      else wake();
    });
  };

  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
