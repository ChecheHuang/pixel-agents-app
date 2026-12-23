// 執行：node --test src/diff-review.test.js
const test = require('node:test');
const assert = require('node:assert');
const { withComment, withoutComment, commentAt, composeMessage } = require('./diff-review.js');

const comment = (overrides) => ({ scope: 'unstaged:src/a.js', path: 'src/a.js', side: 'right', no: 12, line: 'const a = 1;', text: '改成 2', version: '未暫存的變更', ...overrides });

test('withComment：同一個 diff 同一側同一行只留一則，文字去頭尾空白，不改原本的清單', () => {
  const first = [comment({})];
  const next = withComment({ comments: first, comment: comment({ text: '  還是 3 好了 ' }) });
  assert.deepStrictEqual(next.map((entry) => entry.text), ['還是 3 好了']);
  assert.deepStrictEqual(first.map((entry) => entry.text), ['改成 2']);
});

test('withComment：另一側、另一行、另一個 diff 都算不同的留言', () => {
  const comments = [comment({}), comment({ side: 'left' }), comment({ no: 13 }), comment({ scope: 'staged:src/a.js' })].reduce(
    (all, entry) => withComment({ comments: all, comment: entry }),
    [],
  );
  assert.strictEqual(comments.length, 4);
});

test('withComment：存成空白等於刪掉那一則', () => {
  assert.deepStrictEqual(withComment({ comments: [comment({})], comment: comment({ text: '   ' }) }), []);
});

test('withoutComment／commentAt：用 scope、side、no 找', () => {
  const comments = [comment({}), comment({ no: 20, text: '這行不該刪' })];
  const target = { scope: 'unstaged:src/a.js', side: 'right', no: 20 };
  assert.strictEqual(commentAt({ comments, target }).text, '這行不該刪');
  assert.strictEqual(commentAt({ comments, target: { ...target, side: 'left' } }), null);
  assert.deepStrictEqual(withoutComment({ comments, target }).map((entry) => entry.no), [12]);
});

test('composeMessage：沒有留言是空字串', () => {
  assert.strictEqual(composeMessage([]), '');
});

test('composeMessage：同一個檔案排在一起、照行號，附上哪一側與那行的原文', () => {
  const message = composeMessage([
    comment({ no: 40, text: '這裡會漏掉空陣列' }),
    comment({ scope: 'abc1234:src/b.rs', path: 'src/b.rs', side: 'left', no: 7, line: '    let x = old();', text: '為什麼拿掉？', version: 'commit abc1234' }),
    comment({ no: 12 }),
  ]);
  assert.strictEqual(
    message,
    [
      '我看了 diff，有 3 則意見：',
      '',
      'src/a.js（未暫存的變更）',
      '- 第 12 行（新版）`const a = 1;`',
      '  改成 2',
      '- 第 40 行（新版）`const a = 1;`',
      '  這裡會漏掉空陣列',
      '',
      'src/b.rs（commit abc1234）',
      '- 第 7 行（舊版）`let x = old();`',
      '  為什麼拿掉？',
    ].join('\n'),
  );
});

test('composeMessage：引用的那一行太長會截掉；沒有版本說明就不寫括號', () => {
  const message = composeMessage([comment({ line: 'x'.repeat(300), version: null })]);
  assert.ok(message.includes(`\`${'x'.repeat(160)}…\``));
  assert.ok(message.includes('\nsrc/a.js\n'));
});

test('composeMessage：多行的留言每一行都縮排，看得出是同一則', () => {
  assert.ok(composeMessage([comment({ text: '第一行\n第二行' })]).endsWith('\n  第一行\n  第二行'));
});
