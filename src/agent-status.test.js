// 執行：node --test src/agent-status.test.js
const test = require('node:test');
const assert = require('node:assert');
const { namesByAgent, legacySessionNames } = require('./agent-status.js');

const S1 = '11111111-1111-4111-8111-111111111111';
const S2 = '22222222-2222-4222-8222-222222222222';

test('namesByAgent：agent id 轉成數字，沒取名的是空字串', () => {
  const names = namesByAgent({
    type: 'agentNames',
    agents: { 3: { sessionId: S1, name: '小明', chosen: true }, 10: { sessionId: S2, chosen: false } },
    sessions: { [S1]: '小明' },
  });
  assert.deepStrictEqual([...names], [
    [3, { name: '小明', isChosen: true }],
    [10, { name: '', isChosen: false }],
  ]);
  assert.deepStrictEqual([...namesByAgent({})], []);
});

test('legacySessionNames：只搬 session key 的名字，帶上「自己取的」標記', () => {
  const sessions = legacySessionNames({
    names: { [`session:${S1}`]: '小明', [`session:${S2}`]: '自動取的', 'agent:123:4': '暫時的', 'session:x': '   ', 'session:y': 3 },
    chosen: { [`session:${S1}`]: true, 'agent:123:4': true },
  });
  assert.deepStrictEqual(sessions, {
    [S1]: { name: '小明', chosen: true },
    [S2]: { name: '自動取的', chosen: false },
  });
  assert.deepStrictEqual(legacySessionNames({ names: null, chosen: null }), {});
});
