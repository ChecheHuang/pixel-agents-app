// 執行：node --test src/character-image-calc.test.js
const test = require('node:test');
const assert = require('node:assert');
const { removeBackground, boundsOf, paletteOf, sheetFrom, permissionOnScreen, headSheetFrom } = require('./character-image-calc.js');

// 白底上一個紅框，框裡是白色
const picture = () => {
  const width = 40;
  const height = 60;
  const data = new Uint8ClampedArray(width * height * 4).fill(255);
  for (let y = 10; y < 50; y += 1) {
    for (let x = 10; x < 30; x += 1) {
      const isEdge = x < 14 || x >= 26 || y < 14 || y >= 46;
      if (isEdge) data.set([200, 20, 20, 255], (y * width + x) * 4);
    }
  }
  return { width, height, data };
};
const alphaAt = (image, x, y) => image.data[(y * image.width + x) * 4 + 3];

test('只挖掉連到四邊的底色，框住的白色留著', () => {
  const cut = removeBackground({ image: picture(), tolerance: 30 });
  assert.strictEqual(alphaAt(cut, 0, 0), 0);
  assert.strictEqual(alphaAt(cut, 20, 30), 255);
  assert.deepStrictEqual(boundsOf(cut), { left: 10, top: 10, right: 29, bottom: 49 });
});

test('色盤不超過指定數量', () => {
  const colors = [[0, 0, 0], [0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];
  assert.ok(paletteOf({ colors, count: 3 }).length <= 3);
  assert.strictEqual(paletteOf({ colors: [[9, 9, 9], [9, 9, 9]], count: 8 }).length, 1);
});

test('排成 112×96，站立格腳底貼齊格子下緣且不超出格子', () => {
  const sheet = sheetFrom({ image: picture(), tolerance: 30, colorCount: 8, hasOutline: true });
  assert.deepStrictEqual([sheet.width, sheet.height], [112, 96]);
  const solid = Array.from({ length: 32 * 16 }, (_, i) => [i % 16, Math.floor(i / 16)]).filter(([x, y]) => alphaAt(sheet, 16 + x, y) > 0);
  assert.ok(solid.length > 0);
  assert.strictEqual(Math.max(...solid.map(([, y]) => y)), 31);
});

test('整張都是底色回 null', () => {
  const image = { width: 4, height: 4, data: new Uint8ClampedArray(64).fill(255) };
  assert.strictEqual(sheetFrom({ image, tolerance: 30, colorCount: 8, hasOutline: true }), null);
});

test('認得畫家正在等核准，舊的問句與一般輸出不算', () => {
  const asking = ['之前的輸出', '──────────────', ' Bash command', '   node draw.js', ' Do you want to proceed?', ' ❯ 1. Yes', '   2. No'];
  assert.strictEqual(permissionOnScreen(asking), 'Bash command\nnode draw.js\nDo you want to proceed?');
  assert.strictEqual(permissionOnScreen(['畫好了', 'Do you want to see it?']), null);
  assert.strictEqual(permissionOnScreen([...asking, ...Array.from({ length: 12 }, (_, i) => `輸出 ${i}`)]), null);
});


test('三顆頭排成 8 格 × 3 排，毛色取正面最多的亮色', () => {
  const image = { width: 48, height: 16, data: new Uint8ClampedArray(48 * 16 * 4) };
  const fill = (left, color) => {
    for (let y = 0; y < 16; y += 1) for (let x = left; x < left + 16; x += 1) image.data.set(color, (y * 48 + x) * 4);
  };
  fill(0, [240, 150, 60, 255]);
  fill(16, [10, 10, 10, 255]);
  const { sheet, skinHex } = headSheetFrom(image);
  assert.equal(skinHex, '#f0963c');
  assert.deepEqual([sheet.width, sheet.height], [128, 96]);
  const alphaAt = (x, y) => sheet.data[(y * 128 + x) * 4 + 3];
  assert.equal(alphaAt(0, 1), 0); // 正面站立的頭從第 2 列開始
  assert.equal(alphaAt(0, 2), 255);
  assert.equal(alphaAt(3 * 16, 6), 0); // 打字時低頭
  assert.equal(alphaAt(3 * 16, 7), 255);
  assert.equal(alphaAt(0, 32 + 2), 255); // 背面在第二排
  assert.equal(alphaAt(0, 64 + 3), 0); // 側面沒畫就是空的
});

test('頭的尺寸不對就說明要多大', () => {
  assert.match(headSheetFrom({ width: 16, height: 16, data: new Uint8ClampedArray(16 * 16 * 4) }).error, /48×16/);
});
