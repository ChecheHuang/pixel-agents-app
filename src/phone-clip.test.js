// 執行：node --test src/phone-clip.test.js
const test = require('node:test');
const assert = require('node:assert');

// phone-clip.js 掛在 window 上（頁面裡用的），這裡給它一個假的 window
global.window = {};
require('./phone-clip.js');
const { KEEP_MS, keepRecent, nextDue, framesBetween, pickFrames, cellsForRecording, fitWithin, layoutOf, secondsLabel, clockLabel, parseClock, describeClip } = global.window.__paPhoneClip;

const framesAt = (...times) => times.map((at) => ({ at }));
const everyTenth = (count) => framesAt(...Array.from({ length: count }, (_, index) => index * 100));
const timesOf = (frames) => frames.map(({ at }) => at);

test('keepRecent：只留最近 30 秒，剛好 30 秒的還在', () => {
  const now = 100_000;
  assert.deepStrictEqual(timesOf(keepRecent({ frames: framesAt(now - KEEP_MS - 1, now - KEEP_MS, now), now })), [now - KEEP_MS, now]);
});

test('nextDue：手機每秒 15 張時平均留 10 張；中斷過就從現在重新起算', () => {
  const arrivals = Array.from({ length: 150 }, (_, index) => 1000 + (index * 1000) / 15);
  const { kept } = arrivals.reduce(({ due, kept }, at) => (at < due ? { due, kept } : { due: nextDue({ due, at }), kept: kept + 1 }), { due: 0, kept: 0 });
  assert.ok(kept >= 98 && kept <= 101, `${kept}`);
  assert.strictEqual(nextDue({ due: 1000, at: 9000 }), 9100);
});

test('framesBetween：頭尾都含', () => {
  assert.deepStrictEqual(timesOf(framesBetween({ frames: everyTenth(10), from: 200, to: 400 })), [200, 300, 400]);
});

test('pickFrames：平均挑、頭尾一定在；不夠就全部；空的不會壞', () => {
  assert.deepStrictEqual(timesOf(pickFrames({ frames: everyTenth(101), count: 5 })), [0, 2500, 5000, 7500, 10000]);
  assert.strictEqual(pickFrames({ frames: everyTenth(3), count: 12 }).length, 3);
  assert.deepStrictEqual(pickFrames({ frames: [], count: 12 }), []);
});

test('pickFrames：中間有一段沒畫面時不會重複同一格，順序不變', () => {
  const picked = timesOf(pickFrames({ frames: framesAt(0, 100, 200, 9900, 10000), count: 4 }));
  assert.strictEqual(new Set(picked).size, picked.length);
  assert.deepStrictEqual(picked, [...picked].sort((a, b) => a - b));
});

test('cellsForRecording：短的 12 格，長的最多 24 格', () => {
  assert.deepStrictEqual([500, 5000, 30_000].map(cellsForRecording), [12, 15, 24]);
});

test('fitWithin：縮到最長邊以內，不放大', () => {
  assert.deepStrictEqual(fitWithin({ width: 1080, height: 1440, maxSide: 720 }), { width: 540, height: 720 });
  assert.deepStrictEqual(fitWithin({ width: 320, height: 240, maxSide: 720 }), { width: 320, height: 240 });
});

test('layoutOf：直的 4×3、橫的 3×4，整張不超過上限，格子不重疊', () => {
  const portrait = layoutOf({ count: 12, width: 540, height: 720 });
  assert.deepStrictEqual([portrait.columns, portrait.rows], [4, 3]);
  const landscape = layoutOf({ count: 12, width: 720, height: 405 });
  assert.deepStrictEqual([landscape.columns, landscape.rows], [3, 4]);
  for (let count = 1; count <= 24; count++) {
    for (const size of [{ width: 540, height: 720 }, { width: 720, height: 405 }, { width: 332, height: 720 }]) {
      const layout = layoutOf({ count, ...size });
      assert.ok(layout.width <= 1568 && layout.height <= 1568, JSON.stringify({ count, layout }));
      assert.ok(layout.columns * layout.rows >= count);
      assert.strictEqual(new Set(layout.cells.map(({ x, y }) => `${x},${y}`)).size, count);
      assert.ok(layout.cells.at(-1).y + layout.cell.height < layout.height);
    }
  }
});

test('時間標籤：秒數一位小數；時刻捨去不進位', () => {
  assert.strictEqual(secondsLabel(1349), '1.3s');
  assert.strictEqual(clockLabel(new Date(2026, 11, 24, 9, 5, 59, 960).getTime()), '09:05:59.9');
});

test('parseClock：標籤上的時刻填回來找得到同一格；剛過午夜指的是昨天；亂寫回 null', () => {
  const now = new Date(2026, 11, 24, 0, 0, 5).getTime();
  assert.strictEqual(parseClock({ clock: '00:00:03.4', now }), new Date(2026, 11, 24, 0, 0, 3, 400).getTime());
  assert.strictEqual(parseClock({ clock: '23:59:58', now }), new Date(2026, 11, 23, 23, 59, 58).getTime());
  assert.strictEqual(parseClock({ clock: '3 秒前', now }), null);
  assert.strictEqual(parseClock({ clock: '25:00:00', now }), null);
});

test('describeClip：說明有時刻、格數，挑過才教怎麼細看', () => {
  const picked = pickFrames({ frames: everyTenth(101), count: 5 });
  const layout = { columns: 3, rows: 2 };
  assert.match(describeClip({ picked, available: 101, layout }), /10\.0s.*5 格，3 欄 × 2 列[\s\S]*start_at/);
  assert.doesNotMatch(describeClip({ picked, available: 5, layout }), /start_at/);
});
