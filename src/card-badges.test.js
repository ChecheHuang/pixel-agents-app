// 執行：node --test src/card-badges.test.js
const test = require('node:test');
const assert = require('node:assert');
const { factsOf, badgesByAgent } = require('./card-badges.js');

const NO_LINKS = { incoming: [], outgoing: [] };

test('factsOf 只留有值的欄位', () => {
  assert.deepStrictEqual(factsOf({ pages: 0, isBrowserBusy: false, host: null, links: NO_LINKS, peer: null }), {});
  assert.deepStrictEqual(
    factsOf({
      pages: 2,
      isBrowserBusy: true,
      host: { short: 'VS Code', full: 'VS Code：C:\\work', extra: 'x' },
      links: { incoming: [null, 3], outgoing: [4] },
      peer: 5,
    }),
    { pages: 2, browserBusy: true, host: { short: 'VS Code', full: 'VS Code：C:\\work' }, handedFrom: [null, 3], handedTo: [4], linkedWith: 5 },
  );
});

test('factsOf：連結對象是 0 號 agent 也要送', () => {
  assert.deepStrictEqual(factsOf({ pages: 0, isBrowserBusy: false, host: null, links: NO_LINKS, peer: 0 }), { linkedWith: 0 });
});

test('factsOf：有做圖才送張數', () => {
  assert.deepStrictEqual(factsOf({ pages: 0, images: 3, isBrowserBusy: false, host: null, links: NO_LINKS, peer: null }), { images: 3 });
  assert.deepStrictEqual(factsOf({ pages: 0, images: 0, isBrowserBusy: false, host: null, links: NO_LINKS, peer: null }), {});
});

test('badgesByAgent 沒有任何事實的 agent 不列', () => {
  assert.deepStrictEqual(badgesByAgent([[1, {}], [2, { pages: 1 }]]), { 2: { pages: 1 } });
  assert.deepStrictEqual(badgesByAgent([]), {});
});
