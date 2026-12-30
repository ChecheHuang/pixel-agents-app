// 執行：node --test src/avatar-mood-calc.test.js
const test = require('node:test');
const assert = require('node:assert');
const calc = require('./avatar-mood-calc.js');

const BOX = ['────────────', '❯ ', '────────────', '  ? for shortcuts'];
const REPLY = ['❯ 幫我把設定畫面的按鈕改成藍色，順便看一下測試有沒有過', '', '⏺ 改好了，按鈕現在是藍色的，另外補了一個測試確認顏色', '  設定檔沒有動到', '', '✻ Worked for 42s', ''];

test('像素圖每列一樣寬、顏色都有定義', () => {
  Object.entries(calc.SPRITES).forEach(([name, rows]) => {
    assert.ok(rows.every((row) => row.length === rows[0].length), name);
    assert.ok([...rows.join('')].every((cell) => cell === '.' || calc.COLORS[cell]), name);
  });
});

test('一輪的結尾是輸入框上面最後有字的一列；沒有輸入框就不猜', () => {
  assert.strictEqual(calc.turnEndRow([...REPLY, ...BOX]), 5);
  assert.strictEqual(calc.turnEndRow(REPLY), -1);
  assert.strictEqual(calc.turnEndRow(['要用哪一個？', '❯ 1. 第一個', '  2. 第二個']), -1);
  assert.strictEqual(calc.turnEndRow(BOX), -1);
  assert.strictEqual(calc.turnEndKey(['嗨', '', ...BOX]), null);
});

test('捲到別的位置、改了寬度重新換行、多了捲軸都認得回來', () => {
  const key = calc.turnEndKey([...REPLY, ...BOX]);
  assert.strictEqual(key.length, calc.KEY_LENGTH);
  const turns = calc.rememberTurn({ turns: new Map(), key, mood: 'happy' });
  assert.deepStrictEqual(calc.turnsOnScreen({ lines: ['別的', ...REPLY, '❯ 下一題'], turns }), [{ row: 6, mood: 'happy' }]);
  const rewrapped = ['❯ 幫我把設定畫面的按鈕改成藍色，', '  順便看一下測試有沒有過', '⏺ 改好了，按鈕現在是藍色的，另外補了    █', '  一個測試確認顏色                    █', '  設定檔沒有動到', '✻ Worked for 42s'];
  assert.deepStrictEqual(calc.turnsOnScreen({ lines: rewrapped, turns }), [{ row: 5, mood: 'happy' }]);
  // 前文捲出畫面、不夠確認時不畫
  assert.deepStrictEqual(calc.turnsOnScreen({ lines: ['✻ Worked for 42s'], turns }), []);
});

test('同一輪後來補印的結尾取代稍早的；結尾一樣但表情不同就都不畫', () => {
  const early = calc.rememberTurn({ turns: new Map(), key: 'a', mood: 'happy' });
  assert.deepStrictEqual([...calc.rememberTurn({ turns: early, key: 'b', mood: 'happy', replacedKey: 'a' })], [['b', 'happy']]);
  assert.deepStrictEqual([...calc.rememberTurn({ turns: early, key: 'a', mood: 'happy' })], [['a', 'happy']]);
  const mixed = calc.rememberTurn({ turns: early, key: 'a', mood: 'sweat' });
  assert.deepStrictEqual([...mixed], [['a', null]]);
  assert.deepStrictEqual([...calc.rememberTurn({ turns: mixed, key: 'a', mood: 'sweat' })], [['a', null]]);
  assert.deepStrictEqual([...early], [['a', 'happy']]);
});

test('只記最近的幾輪', () => {
  const turns = Array.from({ length: calc.MAX_TURNS + 3 }, (_, index) => `k${index}`).reduce((known, key) => calc.rememberTurn({ turns: known, key, mood: 'happy' }), new Map());
  assert.strictEqual(turns.size, calc.MAX_TURNS);
  assert.ok(!turns.has('k2') && turns.has('k3'));
});
