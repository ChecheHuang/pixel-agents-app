// 執行：node --test src/inbox.test.js
const test = require('node:test');
const assert = require('node:assert');
const { folderOfPath, tokensText, percentText, usageGroups, recentDays } = require('./inbox.js');

test('folderOfPath 取路徑最後一段，斜線方向與結尾斜線都行', () => {
  assert.strictEqual(folderOfPath('C:\\work\\demo'), 'demo');
  assert.strictEqual(folderOfPath('/home/me/app/'), 'app');
  assert.strictEqual(folderOfPath(null), '');
});

test('tokensText、percentText 的顯示', () => {
  assert.strictEqual(tokensText(999), '999');
  assert.strictEqual(tokensText(45_600), '46K');
  assert.strictEqual(tokensText(1_250_000), '1.3M');
  assert.strictEqual(percentText(0.426), '43%');
  assert.strictEqual(percentText(0.004), '<1%');
  assert.strictEqual(percentText(0), '0%');
});

test('usageGroups 依專案分組、由多到少，沒有用量的不列', () => {
  const sessions = [
    { sessionId: 'a1', cwd: 'A', tokens: 100 },
    { sessionId: 'b1', cwd: 'B', tokens: 500 },
    { sessionId: 'a2', cwd: 'A', tokens: 300 },
    { sessionId: 'c1', cwd: 'C', tokens: 0 },
  ];
  const groups = usageGroups({ sessions, labelOf: ({ cwd }) => `專案 ${cwd}` });
  assert.deepStrictEqual(groups.map(({ label, tokens }) => [label, tokens]), [['專案 B', 500], ['專案 A', 400]]);
  assert.deepStrictEqual(groups[1].sessions.map(({ sessionId }) => sessionId), ['a2', 'a1']);
  // 佔比都是對全部（900）算的
  assert.strictEqual(groups[0].share, 500 / 900);
  assert.strictEqual(groups[1].sessions[0].share, 300 / 900);
  assert.deepStrictEqual(usageGroups({ sessions: [], labelOf: () => '' }), []);
});

test('recentDays 只留今天與昨天，新的在前，沒有的那天不列', () => {
  const now = new Date(2026, 11, 22, 10, 0).getTime();
  const at = (day, hour) => new Date(2026, 11, day, hour, 0).getTime();
  const sessions = [
    { sessionId: 'old', lastActiveMs: at(20, 23) },
    { sessionId: 'y1', lastActiveMs: at(21, 0) },
    { sessionId: 't1', lastActiveMs: at(22, 0) },
    { sessionId: 't2', lastActiveMs: at(22, 9) },
    { sessionId: 'y2', lastActiveMs: at(21, 23) },
  ];
  const days = recentDays({ sessions, now });
  assert.deepStrictEqual(days.map(({ heading, sessions: list }) => [heading, list.map(({ sessionId }) => sessionId)]), [['今天', ['t2', 't1']], ['昨天', ['y2', 'y1']]]);
  assert.deepStrictEqual(recentDays({ sessions: [sessions[0]], now }), []);
});
