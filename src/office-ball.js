// 丟球跟寵物玩：辦公室裡一位小人把球丟出去（選到誰就誰丟，沒選就隨機），牠的小怪獸（pets.js）追過去叼回來；
// 丟的人沒有小怪獸時，換離落點最近的那隻。可以同時丟好幾顆：一隻小怪獸追一顆，不夠分的球先躺在地上等。
// 只有使用者丟的時候才跑，借 pets.js 的迴圈畫，玩完就取消登記。不記次數、不算分數
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const calc = window.__paOfficeFunCalc;
  // 丟出去之後辦公室一直沒有畫面（例如被終端機蓋住）：過這麼久就告訴使用者
  const NO_OFFICE_MS = 2500;
  const TILE = calc.TILE;
  // 毛線球，右下角拖一小段線頭
  const BALL = ['..kkk..', '.kppPk.', 'kpPPppk', 'kPpppPk', 'kppPPpk', '.kPppk.', '..kkk.P'];
  const BALL_COLORS = { k: '#3b4766', p: '#ff9fb0', P: '#e0668a' };
  const HEART = ['r.r', 'rrr', '.r.'];
  const HEART_COLORS = { r: '#ff6b8f' };
  const SHADOW_COLOR = '#00000040';
  // 小怪獸的嘴邊、頭上（以腳底中心為準）
  const MOUTH = { x: 6, y: -3 };
  const HEART_Y = -16;
  // 一起追的其他小怪獸最多幾隻、第一次沒接好的機率
  const MAX_RIVALS = 2;
  // 場上同時最多幾顆；多丟的排隊，前面的玩完才丟出去（每一顆都會玩完整）
  const MAX_BALLS = 8;
  const CLUMSY_CHANCE = 0.35;
  // 沒接好時球滾多遠（格）
  const SLIP_TILES = { from: 1.5, to: 3.5 };
  // 辦公室的狗叼著球跑多久；球要落到多低牠們才碰得到
  const CARRY_SEC = 2.5;
  const TOUCH_LIFT = 3;
  // 球落在腳邊多近會嚇一跳
  const STARTLE_PX = 18;

  const app = () => window.__pixelAgentsApp;
  // games：每顆球一局（agentId 是 null 代表還沒有寵物接手）；throws：按了還沒丟出去的
  const state = { games: [], throws: [], rivals: [], stopDrawing: null, timer: null };

  const releaseRivals = () => {
    // 剛接到球的跟班已經有自己的差事，不要收掉
    const busy = new Set(state.games.map(({ agentId }) => agentId));
    state.rivals.filter((id) => !busy.has(id)).forEach((id) => window.__paOfficeFrame.errands.delete(id));
    state.rivals = [];
  };
  const finish = () => {
    releaseRivals();
    state.games.forEach(({ agentId }) => window.__paOfficeFrame.errands.delete(agentId));
    state.stopDrawing?.();
    clearTimeout(state.timer);
    Object.assign(state, { games: [], throws: [], stopDrawing: null, timer: null });
  };

  const petOwners = () => [...(app()?.officeView?.()?.props.officeState.characters.values() ?? [])].filter((character) => !character.isSubagent);
  // 開著指令面板時辦公室被面板蓋著，不能用 isOfficeVisible 判斷：只看畫布有沒有寬度
  const hasStage = () => (app()?.officeView?.()?.container.clientWidth ?? 0) > 0 || Boolean(document.querySelector('[data-office-window-view]')) || Boolean(window.__paOfficePopup);
  const canThrow = () => !window.__paPowerSave?.isOn() && hasStage() && petOwners().length > 0;

  const paint = ({ ctx, map, dpr, rows, colors, x, y }) => {
    const cell = Math.max(1, Math.round(map.px * dpr));
    const left = Math.round(map.x(x) * dpr) - Math.floor((rows[0].length * cell) / 2);
    const top = Math.round(map.y(y) * dpr) - rows.length * cell;
    rows.forEach((row, rowIndex) =>
      [...row].forEach((name, column) => {
        if (name === '.') return;
        ctx.fillStyle = colors[name];
        ctx.fillRect(left + column * cell, top + rowIndex * cell, cell, cell);
      }),
    );
  };

  // 閒著的寵物優先，再挑離落點最近的
  const chooseOwner = ({ characters, followers, to }) => {
    const gapOf = ({ id }) => {
      const pet = followers.get(id);
      return pet ? Math.hypot(pet.x - to.x, pet.y - to.y) : Infinity;
    };
    return [...characters].sort((a, b) => Number(a.isActive) - Number(b.isActive) || gapOf(a) - gapOf(b))[0] ?? null;
  };
  const pointOf = (tile) => ({ x: (tile.col + 0.5) * TILE, y: (tile.row + 1) * TILE });
  // 沒接好時球滾去哪：落點附近走得到的格子
  const slipFrom = ({ tiles, to }) => (Math.random() < CLUMSY_CHANCE ? rollTarget({ tiles, to }) : null);
  const rollTarget = ({ tiles, to }) => {
    const near = tiles.map(pointOf).filter((point) => {
      const gap = Math.hypot(point.x - to.x, point.y - to.y) / TILE;
      return gap >= SLIP_TILES.from && gap <= SLIP_TILES.to;
    });
    return calc.pickOne({ items: near, roll: Math.random() }) ?? null;
  };
  // 沒球可追的小怪獸裡，離第一顆球近的幾隻跟著跑
  const chooseRivals = ({ followers, busy, to }) =>
    [...followers]
      .filter(([id]) => !busy.has(id))
      .sort(([, a], [, b]) => Math.hypot(a.x - to.x, a.y - to.y) - Math.hypot(b.x - to.x, b.y - to.y))
      .slice(0, MAX_RIVALS)
      .map(([id]) => id);

  // 辦公室裡的貓狗碰到地上的球：貓用前腳撥走，狗叼著跑一段才放下。每隻對同一顆球只玩一次
  const meddle = ({ game }) => {
    const { officeState } = app().officeView().props;
    if (game.carrier) {
      const at = officeState.petPosition(game.carrier.id);
      if (!at || game.elapsedSec >= game.carrier.untilSec) return { ...game, carrier: null, isHeld: false };
      // 球跟著狗走
      return { ...game, from: at, to: at, rolledAt: 0, slipTo: null, isHeld: true };
    }
    if (game.phase !== 'chase') return game;
    const ball = calc.ballAt(game);
    const pet = ball.isLanded && ball.lift <= TOUCH_LIFT ? officeState.petAtBall?.(ball.x, ball.y) : null;
    if (!pet || (game.touched ?? []).includes(pet.id)) return game;
    const next = { ...game, touched: [...(game.touched ?? []), pet.id] };
    if (!pet.isBatting) {
      officeState.petRunsOff(pet.id);
      return { ...next, carrier: { id: pet.id, untilSec: game.elapsedSec + CARRY_SEC }, isHeld: true };
    }
    const to = rollTarget({ tiles: officeState.walkableTiles, to: ball });
    return to ? { ...next, from: { x: ball.x, y: ball.y }, to, rolledAt: game.elapsedSec, slipTo: null } : next;
  };

  // 閒著的角色跟著球轉頭；球剛落地的腳邊那位嚇一跳、叼回來時大家歡呼
  const react = ({ before, game, ball }) => {
    const { officeState } = app().officeView().props;
    officeState.watchPoint?.(ball.x, ball.y);
    const people = [...officeState.characters.values()].filter((character) => !character.isSubagent);
    const hasJustLanded = game.rolledAt === null && ball.isLanded && !calc.ballAt(before).isLanded;
    if (hasJustLanded)
      people.filter((character) => Math.hypot(character.x - ball.x, character.y - ball.y) <= STARTLE_PX).forEach(({ id }) => officeState.playMotion?.(id, 'hop'));
    if (before.phase !== 'return' || game.phase !== 'happy') return;
    people.forEach(({ id }) => officeState.playMotion?.(id, 'cheer'));
    officeState.petsCheer?.();
  };

  const busyPets = () => new Set(state.games.map(({ agentId }) => agentId).filter((id) => id !== null));
  // 手上沒球的主人裡挑一位接手；都在忙回 null
  const freeOwner = ({ characters, followers, to }) => {
    const busy = busyPets();
    return chooseOwner({ characters: characters.filter(({ id }) => !busy.has(id)), followers, to })?.id ?? null;
  };
  const newGame = ({ characters, followers, throwerId }) => {
    const { officeState } = app().officeView().props;
    const tile = calc.pickOne({ items: officeState.walkableTiles, roll: Math.random() });
    if (!tile) return null;
    const to = pointOf(tile);
    const people = characters.filter((character) => !character.isSubagent);
    const thrower = people.find(({ id }) => id === throwerId) ?? calc.pickOne({ items: people, roll: Math.random() });
    if (!thrower) return null;
    const isOwnPetFree = followers.has(thrower.id) && !busyPets().has(thrower.id);
    // 丟的人跟著比個手勢（正在忙就不動）
    officeState.playMotion?.(thrower.id, 'cheer');
    // 辦公室裡的貓狗（不跟著人的那些）跑去落點湊熱鬧
    officeState.petsNotice?.(to.x, to.y);
    const slipTo = slipFrom({ tiles: officeState.walkableTiles, to });
    return calc.startGame({ agentId: isOwnPetFree ? thrower.id : freeOwner({ characters, followers, to }), from: { x: thrower.x, y: thrower.y }, to, slipTo });
  };

  const paintBall = ({ ctx, map, dpr, ball }) => {
    ctx.fillStyle = SHADOW_COLOR;
    ctx.fillRect(Math.round(map.x(ball.x - 2) * dpr), Math.round(map.y(ball.y) * dpr), Math.round(4 * map.px * dpr), Math.max(1, Math.round(map.px * dpr)));
    paint({ ctx, map, dpr, rows: BALL, colors: BALL_COLORS, x: ball.x, y: ball.y - ball.lift });
  };

  // 一顆球的一格：畫出來、叫寵物過去；回傳下一格的局面，結束了回 null
  const playGame = ({ current, ctx, map, dpr, dt, characters, followers }) => {
    const { errands } = window.__paOfficeFrame;
    // 還沒有寵物接手：球照樣飛、落地，有空的來撿
    const waiting = current.agentId === null ? { ...current, elapsedSec: current.elapsedSec + dt } : null;
    if (waiting) {
      const ball = calc.ballAt(waiting);
      paintBall({ ctx, map, dpr, ball });
      react({ before: current, game: waiting, ball });
      return meddle({ game: { ...waiting, agentId: freeOwner({ characters, followers, to: ball }) } });
    }
    const owner = characters.find(({ id }) => id === current.agentId);
    const pet = followers.get(current.agentId);
    const stepped = calc.stepGame({ game: current, dt, pet, home: owner && window.__paOfficeFrame.homeOf(owner) });
    if (!stepped) {
      errands.delete(current.agentId);
      return null;
    }
    const game = meddle({ game: stepped });
    errands.set(game.agentId, game.target);
    const ball = game.phase === 'chase' ? calc.ballAt(game) : game.target;
    react({ before: current, game, ball });
    if (game.phase === 'chase') paintBall({ ctx, map, dpr, ball });
    else paint({ ctx, map, dpr, rows: BALL, colors: BALL_COLORS, x: pet.x + (pet.isFlipped ? -MOUTH.x : MOUTH.x), y: pet.y + MOUTH.y - (pet.lift ?? 0) });
    if (game.phase !== 'happy') return game;
    // 兩顆愛心一前一後往上飄
    [0, 0.5].filter((delay) => game.happySec > delay).forEach((delay, index) =>
      paint({ ctx, map, dpr, rows: HEART, colors: HEART_COLORS, x: pet.x + (index ? 5 : -2), y: pet.y + HEART_Y - Math.round((game.happySec - delay) * 6) }),
    );
    return game;
  };

  // 沒球的小怪獸跟在第一顆有主的球後面
  const chaseAlong = ({ followers, dt }) => {
    releaseRivals();
    const first = state.games.find(({ agentId }) => agentId !== null);
    const leader = first && followers.get(first.agentId);
    if (!leader) return;
    state.rivals = chooseRivals({ followers, busy: busyPets(), to: first.to });
    state.rivals.forEach((id, place) =>
      window.__paOfficeFrame.errands.set(id, calc.rivalStep({ rival: followers.get(id), leader, place, elapsedSec: first.elapsedSec, dt })),
    );
  };

  const draw = ({ ctx, map, dpr, dt, characters, followers }) => {
    clearTimeout(state.timer);
    state.throws.splice(0, MAX_BALLS - state.games.length).forEach((throwerId) => {
      const game = newGame({ characters, followers, throwerId });
      if (game) state.games = [...state.games, game];
    });
    // 一顆一顆推進：前面接手的寵物，後面的球要知道牠在忙
    for (let index = 0; index < state.games.length; index += 1) state.games[index] = playGame({ current: state.games[index], ctx, map, dpr, dt, characters, followers }) ?? { agentId: null, isDone: true };
    state.games = state.games.filter(({ isDone }) => !isDone);
    if (state.games.length === 0 && state.throws.length === 0) return finish();
    chaseAlong({ followers, dt });
  };

  const throwBall = ({ agentId = null } = {}) => {
    state.throws = [...state.throws, agentId];
    state.stopDrawing ??= window.__paOfficeFrame.add(draw);
    clearTimeout(state.timer);
    state.timer = setTimeout(() => {
      finish();
      window.__paUi.notice({ title: '現在看不到辦公室', lines: ['先回到辦公室畫面，再丟一次球。'] });
    }, NO_OFFICE_MS);
    window.__paUiChanged();
  };

  window.__paOfficeBall = Object.freeze({ canThrow, throwBall });
  window.__paPowerSave?.onChange((isOn) => isOn && finish());
})();
