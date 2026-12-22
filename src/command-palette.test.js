// 執行：node --test src/command-palette.test.js
const test = require('node:test');
const assert = require('node:assert');
const { matchCommands, bumpedUsage, MAX_RESULTS } = require('./command-palette.js');

const command = (id, title, extra = {}) => ({ id, title, group: '視窗', keywords: '', isEnabled: true, ...extra });
const idsOf = (commands) => commands.map(({ id }) => id);

test('沒打字：只列能用的，常用的排前面，次數一樣維持原本順序', () => {
  const commands = [command('a', '設定'), command('b', '收件匣'), command('c', 'Git', { isEnabled: false }), command('d', '檔案')];
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: '', usage: { d: 5, b: 2 } })), ['d', 'b', 'a']);
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: '  ' })), ['a', 'b', 'd']);
});

test('有打字：符合程度優先，同分才看常用', () => {
  const commands = [command('kw', '外觀', { keywords: '設定 主題' }), command('in', '手機設定'), command('start', '設定'), command('start2', '設定備份')];
  // start2 用得多，但跟 start 同分才比次數；in、kw 分數較低，用再多也排後面
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: '設定', usage: { kw: 99, in: 50, start2: 3 } })), ['start2', 'start', 'in', 'kw']);
});

test('不能用的留在搜尋結果裡，但排在能用的後面', () => {
  const commands = [command('off', 'Git 提交', { isEnabled: false }), command('on', 'Git')];
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: 'git', usage: { off: 10 } })), ['on', 'off']);
});

test('每個字都要出現才算符合，最多回 MAX_RESULTS 筆', () => {
  const commands = [command('a', '開新視窗'), command('b', '開終端機')];
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: '開 新' })), ['a']);
  // 類別（group）也算在搜尋範圍裡
  assert.deepStrictEqual(idsOf(matchCommands({ commands, query: '開 視窗' })), ['a', 'b']);
  const many = Array.from({ length: MAX_RESULTS + 5 }, (_, index) => command(`n${index}`, `指令 ${index}`));
  assert.strictEqual(matchCommands({ commands: many, query: '' }).length, MAX_RESULTS);
});

test('bumpedUsage 加一且不改到原本的物件', () => {
  const usage = { a: 1 };
  assert.deepStrictEqual(bumpedUsage({ usage, id: 'a' }), { a: 2 });
  assert.deepStrictEqual(bumpedUsage({ usage, id: 'b' }), { a: 1, b: 1 });
  assert.deepStrictEqual(usage, { a: 1 });
});
