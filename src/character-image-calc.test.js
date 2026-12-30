// 執行：node --test src/character-image-calc.test.js
const test = require('node:test');
const assert = require('node:assert');
const { removeBackground, boundsOf, paletteOf, sheetFrom } = require('./character-image-calc.js');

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
