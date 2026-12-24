// 執行：node --test src/agent-info.test.js
const test = require('node:test');
const assert = require('node:assert');
const { withSessionMoved } = require('./agent-info.js');

test('withSessionMoved：/clear 後值搬到新的 session，舊的不留、別人的不動', () => {
  const store = { 'session:old': 'coal', 'session:other': 'leaf', 'agent:1:2': 'temp' };
  assert.deepStrictEqual(withSessionMoved({ store, from: 'old', to: 'new' }), { 'session:other': 'leaf', 'agent:1:2': 'temp', 'session:new': 'coal' });
  assert.strictEqual(store['session:old'], 'coal', '不改傳進來的');
});

test('withSessionMoved：新 session 已經有值、舊的沒有值、同一個 session 都不動', () => {
  const store = { 'session:old': 'coal', 'session:new': 'leaf' };
  assert.strictEqual(withSessionMoved({ store, from: 'old', to: 'new' }), store);
  assert.strictEqual(withSessionMoved({ store, from: 'none', to: 'x' }), store);
  assert.strictEqual(withSessionMoved({ store, from: 'old', to: 'old' }), store);
});
