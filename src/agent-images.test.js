// 執行：node --test src/agent-images.test.js
const test = require('node:test');
const assert = require('node:assert');
const { unseenOf, withImages, MAX_KEPT } = require('./agent-images.js');

const image = (path, modifiedMs = 1) => ({ path, modifiedMs });

test('unseenOf：沒記過的、或同一個檔案改過的才算新的', () => {
  const kept = [image('a.png', 1), image('b.png', 1)];
  assert.deepStrictEqual(unseenOf({ kept, found: [image('a.png', 1), image('b.png', 2), image('c.png', 1)] }), [image('b.png', 2), image('c.png', 1)]);
  assert.deepStrictEqual(unseenOf({ kept, found: [] }), []);
});

test('withImages：同一個檔案只留最新的並排到最後', () => {
  const kept = [image('a.png', 1), image('b.png', 1)];
  assert.deepStrictEqual(withImages({ kept, found: [image('a.png', 5)] }), [image('b.png', 1), image('a.png', 5)]);
});

test('withImages：超過上限丟最舊的', () => {
  const kept = Array.from({ length: MAX_KEPT }, (_, n) => image(`${n}.png`));
  const next = withImages({ kept, found: [image('new.png')] });
  assert.strictEqual(next.length, MAX_KEPT);
  assert.strictEqual(next[0].path, '1.png');
  assert.strictEqual(next.at(-1).path, 'new.png');
});
