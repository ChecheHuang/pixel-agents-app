// 執行：node --test src/office-fun-calc.test.js
const test = require('node:test');
const assert = require('node:assert');
const calc = require('./office-fun-calc.js');

const on = (text, days = { leadDays: 0, trailDays: 0 }) => {
  const [year, month, day] = text.split('-').map(Number);
  // 半夜與深夜都要算同一天
  const ids = [0, 23].map((hour) => calc.festivalOn({ date: new Date(year, month - 1, day, hour, 59), ...days }));
  assert.strictEqual(ids[0], ids[1]);
  return ids[0];
};

test('國曆節日：元旦、聖誕固定月日', () => {
  assert.strictEqual(on('2027-01-01'), 'newYear');
  assert.strictEqual(on('2027-01-02'), null);
  assert.strictEqual(on('2026-12-24'), 'christmas');
  assert.strictEqual(on('2026-12-25'), 'christmas');
  assert.strictEqual(on('2026-12-26'), null);
  // 內建表以外的年份，國曆節日照常
  assert.strictEqual(on('2035-12-25'), 'christmas');
});

test('農曆節日照內建表（2027 春節是 2/6），過年從除夕到初五', () => {
  assert.strictEqual(on('2027-02-04'), null);
  assert.strictEqual(on('2027-02-05'), 'lunarNewYear');
  assert.strictEqual(on('2027-02-06'), 'lunarNewYear');
  assert.strictEqual(on('2027-02-10'), 'lunarNewYear');
  assert.strictEqual(on('2027-02-11'), null);
  const days = {
    lunarNewYear: ['2028-01-26', '2029-02-13', '2030-02-03'],
    dragonBoat: ['2027-06-09', '2028-05-28', '2029-06-16', '2030-06-05'],
    midAutumn: ['2027-09-15', '2028-10-03', '2029-09-22', '2030-09-12'],
  };
  Object.entries(days).forEach(([id, dates]) => dates.forEach((date) => assert.strictEqual(on(date), id, date)));
  assert.strictEqual(on('2031-06-24'), null);
});

test('提前與延後的天數；跨年、重疊時取比較近的，一樣近取接下來的', () => {
  const days = { leadDays: 3, trailDays: 1 };
  assert.strictEqual(on('2026-12-28', days), null);
  assert.strictEqual(on('2026-12-29', days), 'newYear');
  assert.strictEqual(on('2027-01-02', days), 'newYear');
  assert.strictEqual(on('2027-01-03', days), null);
  const wide = { leadDays: 14, trailDays: 14 };
  assert.strictEqual(on('2026-12-27', wide), 'christmas');
  assert.strictEqual(on('2026-12-30', wide), 'newYear');
  assert.strictEqual(on('2026-12-25', wide), 'christmas');
  // 12/25 之後第 3 天、1/1 之前第 4 天 → 聖誕；第 4 天與第 3 天 → 元旦
  assert.strictEqual(on('2026-12-28', wide), 'christmas');
  assert.strictEqual(on('2026-12-29', wide), 'newYear');
});

test('沒存過、不是 JSON、型別不對：退回預設', () => {
  const defaults = calc.defaultSettings();
  assert.deepStrictEqual(calc.parseSettings(null), defaults);
  assert.deepStrictEqual(calc.parseSettings('{壞掉'), defaults);
  ['[]', '3', '"x"', '{"categories":5}', '{"categories":{"idle":{"lines":[1,2],"isOn":"yes"}},"chatMinutes":{"from":"abc"}}'].forEach((text) =>
    assert.deepStrictEqual(calc.parseSettings(text), defaults, text),
  );
  // 預設全部開著、每一類都有台詞，而且預設台詞自己也過得了驗證
  calc.CATEGORIES.forEach(({ id, lines }) => {
    assert.strictEqual(defaults.categories[id].isOn, true);
    assert.ok(lines.length > 0);
    assert.deepStrictEqual(calc.parseLines(lines.join('\n')), { lines, isCut: false });
  });
});

test('清空的類別不講話，跟壞掉的不一樣；一類壞掉不影響別類', () => {
  const settings = calc.parseSettings(JSON.stringify({ categories: { idle: { isOn: true, lines: [] }, turnDone: { isOn: false, lines: ['嗨'] }, lightsOn: 'x' } }));
  assert.deepStrictEqual(settings.categories.idle.lines, []);
  assert.deepStrictEqual(settings.categories.turnDone, { isOn: false, lines: ['嗨'] });
  assert.deepStrictEqual(settings.categories.lightsOn, calc.defaultSettings().categories.lightsOn);
  assert.deepStrictEqual(calc.linesOf({ settings, id: 'idle' }), []);
  assert.deepStrictEqual(calc.linesOf({ settings, id: 'turnDone' }), []);
  assert.deepStrictEqual(calc.linesOf({ settings, id: null }), []);
});

test('台詞：去頭尾空白、丟空行、限制長度與句數，表情符號不會切一半', () => {
  assert.deepStrictEqual(calc.parseLines('  早安 \r\n\n　\n<b>嗨</b>\t喔'), { lines: ['早安', '<b>嗨</b> 喔'], isCut: false });
  const long = calc.parseLines('😀'.repeat(calc.MAX_LINE_LENGTH + 5));
  assert.deepStrictEqual(long, { lines: ['😀'.repeat(calc.MAX_LINE_LENGTH)], isCut: true });
  const many = calc.parseLines(Array.from({ length: calc.MAX_LINES + 1 }, (_, index) => `第 ${index} 句`).join('\n'));
  assert.strictEqual(many.lines.length, calc.MAX_LINES);
  assert.strictEqual(many.isCut, true);
});

test('數字：夾在上下限裡、最短最長顛倒就對調、空白用預設', () => {
  const settings = calc.settingsOf({ chatMinutes: { from: 0, to: 99999 }, motionMinutes: { from: '30', to: '5' }, festivalDays: { lead: -2, trail: '' } });
  assert.deepStrictEqual(settings.chatMinutes, { from: calc.RANGES.chatMinutes.min, to: calc.RANGES.chatMinutes.max });
  assert.deepStrictEqual(settings.motionMinutes, { from: 5, to: 30 });
  assert.deepStrictEqual(settings.festivalDays, { lead: 0, trail: calc.FESTIVAL_DAYS.defaults.trail });
  // 存下去再讀回來不變
  assert.deepStrictEqual(calc.parseSettings(JSON.stringify(settings)), settings);
});

test('閒著時講哪一類：節日一半機會，關掉或清空就講另一類', () => {
  const settings = calc.settingsOf({ categories: { idle: { lines: ['平常'] }, christmas: { lines: ['聖誕'] }, newYear: { isOn: false } } });
  assert.deepStrictEqual(calc.idleLines({ settings, festivalId: 'christmas', roll: 0 }), ['聖誕']);
  assert.deepStrictEqual(calc.idleLines({ settings, festivalId: 'christmas', roll: 0.9 }), ['平常']);
  assert.deepStrictEqual(calc.idleLines({ settings, festivalId: 'newYear', roll: 0 }), ['平常']);
  assert.deepStrictEqual(calc.idleLines({ settings, festivalId: null, roll: 0 }), ['平常']);
  const quiet = calc.settingsOf({ categories: { idle: { lines: [] } } });
  assert.deepStrictEqual(calc.idleLines({ settings: quiet, festivalId: null, roll: 0 }), []);
  assert.ok(calc.idleLines({ settings: quiet, festivalId: 'christmas', roll: 0.9 }).length > 0);
});

test('不連講同一句；沒有台詞回 null；間隔落在範圍裡', () => {
  assert.strictEqual(calc.pickLine({ lines: ['a', 'b'], last: 'a', roll: 0 }), 'b');
  assert.strictEqual(calc.pickLine({ lines: ['a'], last: 'a', roll: 0.99 }), 'a');
  assert.strictEqual(calc.pickLine({ lines: [], last: null, roll: 0 }), null);
  assert.strictEqual(calc.waitMsOf({ minutes: { from: 10, to: 25 }, roll: 0 }), 600_000);
  assert.strictEqual(calc.waitMsOf({ minutes: { from: 10, to: 25 }, roll: 1 }), 1_500_000);
});

test('只有閒著、頭上沒泡泡、沒在示意的角色會碎念', () => {
  const idle = { isSubagent: false, isActive: false, bubbleType: null };
  assert.strictEqual(calc.canChat({ character: idle, waitingKind: null }), true);
  assert.strictEqual(calc.canChat({ character: idle, waitingKind: 'question' }), false);
  [{ isActive: true }, { isSubagent: true }, { bubbleType: 'waiting' }, { usageLimit: {} }, { gesture: 'holdHead' }, { turnFailedSec: 5 }, { matrixEffect: 'spawn' }].forEach((extra) =>
    assert.strictEqual(calc.canChat({ character: { ...idle, ...extra }, waitingKind: null }), false, JSON.stringify(extra)),
  );
});

test('丟球：寵物追到落地的球、叼回主人身邊，然後結束', () => {
  const dt = 1 / 30;
  const home = { x: 20, y: 20 };
  const play = ({ game, pet, phases, frames }) => {
    const next = calc.stepGame({ game, dt, pet, home });
    if (!next || frames > 2000) return { phases, pet, frames };
    return play({ game: next, pet: next.target, phases: phases.includes(next.phase) ? phases : [...phases, next.phase], frames: frames + 1 });
  };
  const result = play({ game: calc.startGame({ agentId: 1, from: { x: 100, y: 300 }, to: { x: 200, y: 100 } }), pet: home, phases: [], frames: 0 });
  assert.deepStrictEqual(result.phases, ['chase', 'return', 'happy']);
  assert.ok(Math.hypot(result.pet.x - home.x, result.pet.y - home.y) < 5);
  assert.ok(result.frames < 25 * 30);
  // agent 中途關掉：這一局直接結束
  assert.strictEqual(calc.stepGame({ game: calc.startGame({ agentId: 1, from: home, to: home }), dt, pet: null, home }), null);
});

test('丟球：沒接好會滾走再追一次；落地會彈；跟班排在後面', () => {
  const to = { x: 200, y: 100 };
  const slipTo = { x: 240, y: 100 };
  const game = calc.startGame({ agentId: 1, from: { x: 100, y: 300 }, to, slipTo });
  const caught = calc.stepGame({ game: { ...game, elapsedSec: 2 }, dt: 0.01, pet: to, home: to });
  assert.deepStrictEqual([caught.phase, caught.from, caught.to, caught.slipTo], ['chase', to, slipTo, null]);
  assert.strictEqual(calc.ballAt({ ...caught, elapsedSec: caught.elapsedSec + 1 }).x, slipTo.x);
  assert.ok(calc.ballAt({ ...game, elapsedSec: 1.07 }).lift > 5);
  assert.strictEqual(calc.ballAt({ ...game, elapsedSec: 3 }).lift, 0);
  // 球在地上等很久才有寵物接手：追的時間從接手開始算
  assert.ok(calc.stepGame({ game: { ...game, elapsedSec: 60 }, dt: 0.01, pet: { x: 0, y: 0 }, home: to }));
  // 球叼在狗嘴裡：追到了也還搶不下來
  const held = calc.stepGame({ game: { ...game, elapsedSec: 2, slipTo: null, isHeld: true }, dt: 0.01, pet: to, home: to });
  assert.strictEqual(held.phase, 'chase');
  const rival = calc.rivalStep({ rival: { x: 0, y: 0 }, leader: { x: 100, y: 0 }, place: 1, elapsedSec: 0, dt: 100 });
  assert.deepStrictEqual([rival.x, rival.y], [80, 0]);
});

test('裝飾只掛在夠長的牆正面，像素都在範圍裡', () => {
  // 0＝牆、1＝地板、255＝空：上牆 5 格，中間隔間 1 格寬
  const tiles = [0, 0, 0, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
  assert.deepStrictEqual(calc.wallRuns({ tiles: [0, 0, 0, 0, 0, 1, 1, 1, 1, 1], cols: 5, rows: 2 }), [{ row: 0, col: 0, tiles: 5 }]);
  // 中間那格下面是隔間牆，兩邊各剩 2 格：太短不掛；最下面那排牆外面是空的也不掛
  assert.deepStrictEqual(calc.wallRuns({ tiles, cols: 5, rows: 4 }), []);
  calc.FESTIVALS.forEach(({ id }) => {
    const pixels = calc.decorPixels({ festivalId: id, tiles: 6 });
    assert.ok(pixels.length > 0);
    pixels.forEach(({ x, y, color }) => {
      assert.ok(x >= 0 && x < 6 * calc.TILE && y >= 0 && y < calc.DECOR_HEIGHT, `${id} ${x},${y}`);
      assert.match(color, /^#[0-9a-f]{6}$/);
    });
    const [strip] = calc.decorInstances({ festivalId: id, layout: { tiles: [0, 0, 0, 1, 1, 1], cols: 3, rows: 2 } });
    assert.strictEqual(strip.sprite.length, calc.DECOR_HEIGHT);
    assert.ok(strip.sprite.every((row) => row.length === 3 * calc.TILE));
  });
});

test('下班小結：同一天累加、跨日歸零、照輪數排序', () => {
  const first = calc.addTurn({ tally: null, day: '2026-12-30', folder: 'shop' });
  const second = calc.addTurn({ tally: calc.addTurn({ tally: first, day: '2026-12-30', folder: 'blog' }), day: '2026-12-30', folder: 'blog' });
  assert.deepEqual(calc.tallyOf({ tally: second, day: '2026-12-30' }), { total: 3, busiest: [{ name: 'blog', turns: 2 }, { name: 'shop', turns: 1 }] });
  assert.equal(calc.tallyOf({ tally: second, day: '2026-12-31' }), null);
  assert.deepEqual(calc.addTurn({ tally: second, day: '2026-12-31', folder: 'shop' }).folders, { shop: 1 });
});

test('小人嚮導：一天一句、講過不再講、關掉的功能不提', () => {
  const all = () => true;
  const day = '2026-12-30';
  assert.equal(calc.nextTip({ seen: [], lastDay: null, day, isOn: all }).id, 'look');
  assert.equal(calc.nextTip({ seen: ['look'], lastDay: day, day, isOn: all }), null);
  assert.equal(calc.nextTip({ seen: ['look', 'folderLook'], lastDay: null, day, isOn: () => false }).id, 'terminal');
  assert.equal(calc.nextTip({ seen: calc.TIPS.map(({ id }) => id), lastDay: null, day, isOn: all }), null);
});

test('下午點心：三點前等到三點、點心時間內馬上、發過或過了就等明天', () => {
  const at = (hour, minute = 0) => new Date(2027, 0, 5, hour, minute);
  const HOUR = 3_600_000;
  assert.equal(calc.msUntilSnack({ now: at(14), lastDay: null }), HOUR);
  assert.equal(calc.msUntilSnack({ now: at(15, 30), lastDay: null }), 0);
  assert.equal(calc.msUntilSnack({ now: at(15, 30), lastDay: calc.dayKeyOf(at(15)) }), 23.5 * HOUR);
  assert.equal(calc.msUntilSnack({ now: at(16), lastDay: null }), 23 * HOUR);
});
