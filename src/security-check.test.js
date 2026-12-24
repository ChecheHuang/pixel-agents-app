// 執行：node --test src/security-check.test.js
const test = require('node:test');
const assert = require('node:assert');
const { CHECKS, requestText, stampOf } = require('./security-check.js');

const repo = { name: 'web', path: 'C:\\work\\shop\\web' };
const reportDir = 'C:\\work\\shop\\web\\.security-reports';
const now = new Date(2026, 11, 4, 9, 5);
const textOf = (id) => requestText({ check: CHECKS.find((check) => check.id === id), repo, reportDir, now });

test('stampOf：補零，檔名排序等於時間順序', () => {
  assert.strictEqual(stampOf(now), '2026-12-04-0905');
});

test('送出的文字用內建那份 skill（plugin 前綴），不會叫到使用者自己裝的同名 skill', () => {
  assert.match(textOf('change'), /^\/pixel-agents-app:security-audit 用 diff review /);
  assert.match(textOf('xss'), /^\/pixel-agents-app:xss-audit /);
  assert.match(textOf('full'), /^\/pixel-agents-app:security-audit .*完整健檢/);
});

test('每一種都講清楚檢查哪個 repo、報告放哪、不要改檔案', () => {
  CHECKS.forEach(({ id }) => {
    const text = textOf(id);
    assert.ok(text.includes(`「web」（${repo.path}）`));
    assert.ok(text.includes(`${reportDir}，檔名 ${id}-2026-12-04-0905.md`));
    assert.ok(text.includes('不要改專案的檔案'));
    assert.ok(text.includes('「確定」或「需要人確認」'));
  });
});

test('只有一行、路徑很長也夠短：太長會被 Claude Code 收成 [Pasted text]，斜線指令就失效', () => {
  const longPath = `C:\\${'a'.repeat(120)}`;
  CHECKS.forEach((check) => {
    const text = requestText({ check, repo: { name: 'a'.repeat(30), path: longPath }, reportDir: `${longPath}\\.security-reports`, now });
    assert.ok(!text.includes('\n'));
    assert.ok(text.length < 800, `${check.id}：${text.length} 字`);
  });
});
