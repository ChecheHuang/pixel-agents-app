// 執行：node --test src/settings-backup.test.js
const test = require('node:test');
const assert = require('node:assert');
const { isBackedUpKey, storageOf, parseBackup, fileNameOf, base64Of, APP_ID, FORMAT } = require('./settings-backup.js');

test('只備份工坊自己的設定，快取與一次性的狀態不備份', () => {
  for (const key of ['pixel-agents-app:power-save', 'pa-chats-collapsed', 'pixel-agents.conversationExpandedDirectories']) assert.strictEqual(isBackedUpKey(key), true, key);
  for (const key of ['pixel-agents-app:worktree-setup', 'pixel-agents-app:live-weather-cache', 'pixel-agents-app:update-notified', 'pixel-agents-app:workspace', 'other-site-token', 'debug']) assert.strictEqual(isBackedUpKey(key), false, key);
});

test('storageOf 只留要備份的項目', () => {
  const entries = [['pixel-agents-app:power-save', '1'], ['pixel-agents-app:live-weather-cache', '{}'], ['unrelated', 'x']];
  assert.deepStrictEqual(storageOf(entries), { 'pixel-agents-app:power-save': '1' });
});

test('看得懂的備份檔：缺的欄位補預設值', () => {
  const backup = parseBackup(JSON.stringify({ app: APP_ID, format: FORMAT, storage: { 'pa-x': '1' } }));
  assert.deepStrictEqual(backup, { storage: { 'pa-x': '1' }, backend: {}, theme: null, folderNames: [], version: '?' });
});

test('不是 JSON、不是工坊的檔、格式版本不對，各有說明', () => {
  assert.throws(() => parseBackup('not json'), /不是 JSON/);
  assert.throws(() => parseBackup('null'), /不是工坊匯出的/);
  assert.throws(() => parseBackup(JSON.stringify({ app: 'other', format: FORMAT })), /不是工坊匯出的/);
  assert.throws(() => parseBackup(JSON.stringify({ app: APP_ID, format: FORMAT + 1 })), /看不懂這個格式/);
});

test('檔名帶日期', () => {
  assert.strictEqual(fileNameOf(new Date('2026-12-22T10:00:00Z')), '工坊設定-2026-12-22.json');
});

test('base64 轉換：中文與超過一段的大內容都能還原', () => {
  for (const text of ['', '工坊設定 ✓', 'a'.repeat(100_000) + '結尾']) {
    assert.strictEqual(Buffer.from(base64Of(text), 'base64').toString('utf8'), text);
  }
});
