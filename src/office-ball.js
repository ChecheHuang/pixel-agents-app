// 丟球跟寵物玩：辦公室裡一位小人把球丟出去（選到誰就誰丟，沒選就隨機），牠的小怪獸（pets.js）追過去叼回來；
// 丟的人沒有小怪獸時，換離落點最近的那隻。
// 只有使用者丟的時候才跑，借 pets.js 的迴圈畫，玩完就取消登記。不記次數、不算分數
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const calc = window.__paOfficeFunCalc;
  // 丟出去之後辦公室一直沒有畫面（例如被終端機蓋住）：過這麼久就告訴使用者
  const NO_OFFICE_MS = 2500;
  const TILE = calc.TILE;
  const BALL = ['.ggg.', 'gGwgg', 'gwggw', 'ggwwg', '.ggg.'];
  const BALL_COLORS = { g: '#b6e34a', G: '#e6ff9a', w: '#ffffff' };
  const HEART = ['r.r', 'rrr', '.r.'];
  const HEART_COLORS = { r: '#ff6b8f' };
  const SHADOW_COLOR = '#00000040';
  // 小怪獸的嘴邊、頭上（以腳底中心為準）
  const MOUTH = { x: 6, y: -3 };
  const HEART_Y = -16;

  const app = () => window.__pixelAgentsApp;
  const state = { game: null, stopDrawing: null, timer: null, throwerId: null };

  const finish = () => {
    if (state.game) window.__paOfficeFrame.errands.delete(state.game.agentId);
    state.stopDrawing?.();
    clearTimeout(state.timer);
    Object.assign(state, { game: null, stopDrawing: null, timer: null });
  };

  const petOwners = () => [...(app()?.officeView?.()?.props.officeState.characters.values() ?? [])].filter((character) => !character.isSubagent);
  // 開著指令面板時辦公室被面板蓋著，不能用 isOfficeVisible 判斷：只看畫布有沒有寬度
  const canThrow = () => !window.__paPowerSave?.isOn() && (app()?.officeView?.()?.container.clientWidth ?? 0) > 0 && petOwners().length > 0;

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
  const newGame = ({ characters, followers }) => {
    const { officeState } = app().officeView().props;
    const tile = calc.pickOne({ items: officeState.walkableTiles, roll: Math.random() });
    if (!tile) return null;
    const to = { x: (tile.col + 0.5) * TILE, y: (tile.row + 1) * TILE };
    const people = characters.filter((character) => !character.isSubagent);
    const thrower = people.find(({ id }) => id === state.throwerId) ?? calc.pickOne({ items: people, roll: Math.random() });
    if (!thrower) return null;
    const owner = followers.has(thrower.id) ? thrower : chooseOwner({ characters, followers, to });
    // 丟的人跟著比個手勢（正在忙就不動）
    officeState.playMotion?.(thrower.id, 'cheer');
    return owner && calc.startGame({ agentId: owner.id, from: { x: thrower.x, y: thrower.y }, to });
  };

  const draw = ({ ctx, map, dpr, dt, characters, followers }) => {
    clearTimeout(state.timer);
    const current = state.game ?? newGame({ characters, followers });
    if (!current) return finish();
    const owner = characters.find(({ id }) => id === current.agentId);
    const pet = followers.get(current.agentId);
    const game = calc.stepGame({ game: current, dt, pet, home: owner && window.__paOfficeFrame.homeOf(owner) });
    // finish 要知道是誰的寵物才能放牠回去
    state.game = current;
    if (!game) return finish();
    state.game = game;
    window.__paOfficeFrame.errands.set(game.agentId, game.target);
    if (game.phase === 'chase') {
      const ball = calc.ballAt(game);
      ctx.fillStyle = SHADOW_COLOR;
      ctx.fillRect(Math.round(map.x(ball.x - 2) * dpr), Math.round(map.y(ball.y) * dpr), Math.round(4 * map.px * dpr), Math.max(1, Math.round(map.px * dpr)));
      return paint({ ctx, map, dpr, rows: BALL, colors: BALL_COLORS, x: ball.x, y: ball.y - ball.lift });
    }
    paint({ ctx, map, dpr, rows: BALL, colors: BALL_COLORS, x: pet.x + (pet.isFlipped ? -MOUTH.x : MOUTH.x), y: pet.y + MOUTH.y });
    if (game.phase === 'happy') paint({ ctx, map, dpr, rows: HEART, colors: HEART_COLORS, x: pet.x, y: pet.y + HEART_Y - Math.round(game.happySec * 4) });
  };

  const throwBall = ({ agentId = null } = {}) => {
    // 上一顆還沒玩完就換這一顆
    finish();
    state.throwerId = agentId;
    state.stopDrawing = window.__paOfficeFrame.add(draw);
    state.timer = setTimeout(() => {
      finish();
      window.__paUi.notice({ title: '現在看不到辦公室', lines: ['先回到辦公室畫面，再丟一次球。'] });
    }, NO_OFFICE_MS);
    window.__paUiChanged();
  };

  window.__paOfficeBall = Object.freeze({ canThrow, throwBall });
  window.__paPowerSave?.onChange((isOn) => isOn && finish());
})();
