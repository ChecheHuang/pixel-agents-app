// 執行：node --test src/session-restore.test.js
const test = require('node:test');
const assert = require('node:assert');
const { sessionsToOffer, isSavedShape, planRecord, SHRINK_CONFIRM_MS } = require('./session-restore.js');

const session = (sessionId) => ({ sessionId, directory: `C:\\work\\${sessionId}`, name: sessionId });
const snapshotOf = (ids, shownSessionId = null) => ({ sessions: ids.map(session), shownSessionId });
const writtenOf = (snapshot) => ({ key: JSON.stringify(snapshot), sessionIds: snapshot.sessions.map(({ sessionId }) => sessionId) });

test('已經開著的不再問，上次正在看的排最後', () => {
  const saved = snapshotOf(['a', 'b', 'c'], 'a');
  const offered = sessionsToOffer({ saved, openSessionIds: new Set(['b']) });
  assert.deepStrictEqual(offered.map(({ sessionId }) => sessionId), ['c', 'a']);
});

test('全部都開著就沒有東西要問', () => {
  assert.deepStrictEqual(sessionsToOffer({ saved: snapshotOf(['a']), openSessionIds: new Set(['a']) }), []);
});

test('記錄格式不對就不採用', () => {
  assert.strictEqual(isSavedShape(snapshotOf(['a'])), true);
  assert.strictEqual(isSavedShape({ sessions: [] }), true);
  for (const bad of [null, {}, { sessions: 'x' }, { sessions: [{ sessionId: 'a' }] }, { sessions: [{ sessionId: 1, directory: 'C:\\x' }] }]) assert.strictEqual(isSavedShape(bad), false, JSON.stringify(bad));
});

test('沒變就不寫', () => {
  const snapshot = snapshotOf(['a']);
  assert.deepStrictEqual(planRecord({ written: writtenOf(snapshot), snapshot, shrinkSince: null, now: 0 }), { keyToWrite: null, shrinkSince: null });
});

test('多開一段、或只是換了正在看的，馬上寫', () => {
  const written = writtenOf(snapshotOf(['a'], 'a'));
  for (const snapshot of [snapshotOf(['a', 'b'], 'a'), snapshotOf(['a'], null)]) {
    assert.deepStrictEqual(planRecord({ written, snapshot, shrinkSince: null, now: 0 }), { keyToWrite: JSON.stringify(snapshot), shrinkSince: null });
  }
});

test('對話變少：先等，滿了確認時間才寫（關工坊的瞬間不會被空清單蓋掉）', () => {
  const written = writtenOf(snapshotOf(['a', 'b']));
  const empty = snapshotOf([]);
  const first = planRecord({ written, snapshot: empty, shrinkSince: null, now: 1000 });
  assert.deepStrictEqual(first, { keyToWrite: null, shrinkSince: 1000 });
  const waiting = planRecord({ written, snapshot: empty, shrinkSince: first.shrinkSince, now: 1000 + SHRINK_CONFIRM_MS - 1 });
  assert.deepStrictEqual(waiting, { keyToWrite: null, shrinkSince: 1000 });
  const confirmed = planRecord({ written, snapshot: empty, shrinkSince: 1000, now: 1000 + SHRINK_CONFIRM_MS });
  assert.deepStrictEqual(confirmed, { keyToWrite: JSON.stringify(empty), shrinkSince: null });
});

test('等的期間對話又回來了，就取消等待', () => {
  const snapshot = snapshotOf(['a', 'b']);
  assert.deepStrictEqual(planRecord({ written: writtenOf(snapshot), snapshot, shrinkSince: 1000, now: 2000 }), { keyToWrite: null, shrinkSince: null });
});

test('第一次記錄（還沒寫過）不算變少，馬上寫', () => {
  const snapshot = snapshotOf([]);
  assert.deepStrictEqual(planRecord({ written: { key: null, sessionIds: [] }, snapshot, shrinkSince: null, now: 0 }), { keyToWrite: JSON.stringify(snapshot), shrinkSince: null });
});
