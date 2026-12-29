// 執行：node --test src/git-calc.test.js
const test = require('node:test');
const assert = require('node:assert');

// git-calc.js 掛在 window 上（頁面裡用的），這裡給它一個假的 window
global.window = {};
require('./git-calc.js');
const { remoteErrorSummary, isSameLogHead, isWatchCheckDue, lastFetchAfter } = global.window.__paGitCalc;
const { groupChanges, letterOf, followSelection, operationSummary, conflictRequest } = global.window.__paGitCalc;

test('groupChanges：衝突中的檔案只放在「合併變更」，而且排最前面', () => {
  const changes = [
    { path: 'a.ts', index: 'M', worktree: ' ' },
    { path: 'both.ts', index: 'U', worktree: 'U' },
    { path: 'added-twice.ts', index: 'A', worktree: 'A' },
    { path: 'gone.ts', index: 'U', worktree: 'D' },
    { path: 'b.ts', index: ' ', worktree: 'M' },
  ];
  const groups = groupChanges(changes);
  assert.deepStrictEqual(groups.map(({ kind, files }) => [kind, files.map((file) => file.path)]), [
    ['conflict', ['both.ts', 'added-twice.ts', 'gone.ts']],
    ['staged', ['a.ts']],
    ['unstaged', ['b.ts']],
  ]);
  assert.strictEqual(letterOf({ kind: 'conflict', file: changes[1] }), '!');
});

test('followSelection：衝突解完（暫存）後，選取跟著檔案到「暫存的變更」', () => {
  const groups = groupChanges([{ path: 'both.ts', index: 'M', worktree: ' ' }]);
  assert.deepStrictEqual(followSelection({ groups, selected: { kind: 'conflict', path: 'both.ts' } }), { kind: 'staged', path: 'both.ts' });
});

test('operationSummary：還有衝突時說剩幾個，解完提示按繼續', () => {
  assert.strictEqual(operationSummary({ operation: { kind: 'merge' }, conflicts: 3 }), '合併到一半：還有 3 個檔案有衝突');
  assert.strictEqual(operationSummary({ operation: { kind: 'rebase' }, conflicts: 0 }), 'rebase到一半：衝突都解完了，按「繼續」完成');
});

test('conflictRequest：一行、列出檔案，太多就只列前面幾個', () => {
  const few = conflictRequest({ root: 'C:/repo', operation: { kind: 'merge' }, paths: ['a.ts', 'b.ts'] });
  assert.ok(!few.includes('\n') && few.includes('a.ts、b.ts。') && few.includes('不要 commit'));
  const many = conflictRequest({ root: 'C:/repo', operation: { kind: 'rebase' }, paths: Array.from({ length: 25 }, (_, index) => `f${index}.ts`) });
  assert.ok(many.includes('f19.ts等 25 個') && !many.includes('f20.ts') && many.includes('rebase到一半'));
});

test('remoteErrorSummary：推不上去時留下被拒絕的原因，不要 hint', () => {
  const output = [
    'To ../../remotes/alpha.git',
    ' ! [rejected]        main -> main (fetch first)',
    "error: failed to push some refs to '../../remotes/alpha.git'",
    'hint: Updates were rejected because the remote contains work that you do not',
    "hint: have locally. This is usually caused by another repository pushing to",
    "hint: 'git pull' before pushing again.",
    "hint: See the 'Note about fast-forwards' in 'git push --help' for details.",
  ].join('\n');
  assert.strictEqual(remoteErrorSummary(output), "! [rejected]        main -> main (fetch first) error: failed to push some refs to '../../remotes/alpha.git'");
});

test('remoteErrorSummary：沒有遠端時留下 fatal 那兩行', () => {
  const output = ["fatal: 'origin' does not appear to be a git repository", 'fatal: Could not read from remote repository.', '', 'Please make sure you have the correct access rights', 'and the repository exists.'].join('\n');
  assert.strictEqual(remoteErrorSummary(output), "fatal: 'origin' does not appear to be a git repository fatal: Could not read from remote repository.");
});

test('remoteErrorSummary：沒有 fatal／error 的訊息（沒設定上游）取開頭說明原因的兩行', () => {
  const output = [
    'There is no tracking information for the current branch.',
    'Please specify which branch you want to merge with.',
    'See git-pull(1) for details.',
    '',
    '    git pull <remote> <branch>',
    '',
    'If you wish to set tracking information for this branch you can do so with:',
    '',
    '    git branch --set-upstream-to=<remote>/<branch> main',
  ].join('\n');
  assert.strictEqual(remoteErrorSummary(output), 'There is no tracking information for the current branch. Please specify which branch you want to merge with.');
});

test('remoteErrorSummary：合併衝突與本機有變更擋住時，留下那一行', () => {
  assert.strictEqual(remoteErrorSummary('Auto-merging a.txt\nCONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed; fix conflicts and then commit the result.'), 'CONFLICT (content): Merge conflict in a.txt');
  assert.strictEqual(
    remoteErrorSummary('error: Your local changes to the following files would be overwritten by merge:\n\ta.txt\nPlease commit your changes or stash them before you merge.\nAborting'),
    'error: Your local changes to the following files would be overwritten by merge:',
  );
});

test('remoteErrorSummary：只有一行、或不是字串（Tauri 丟回來的錯誤）也可以', () => {
  assert.strictEqual(remoteErrorSummary('git 執行失敗'), 'git 執行失敗');
  assert.strictEqual(remoteErrorSummary(new Error('boom')), 'Error: boom');
});

const commit = ({ hash, refs = [] }) => ({ hash, refs });

test('isSameLogHead：重讀的那一段跟手上已載入的開頭一樣（commit 與分支、標籤都一樣）', () => {
  const loaded = [commit({ hash: 'c', refs: ['HEAD -> refs/heads/main'] }), commit({ hash: 'b' }), commit({ hash: 'a', refs: ['tag: refs/tags/v1'] })];
  assert.strictEqual(isSameLogHead({ loaded, head: [commit({ hash: 'c', refs: ['HEAD -> refs/heads/main'] }), commit({ hash: 'b' })] }), true);
});

test('isSameLogHead：多了新 commit、分支移動、或手上的比較短，都算不一樣', () => {
  const loaded = [commit({ hash: 'c', refs: ['HEAD -> refs/heads/main'] }), commit({ hash: 'b' })];
  assert.strictEqual(isSameLogHead({ loaded, head: [commit({ hash: 'd', refs: ['HEAD -> refs/heads/main'] }), commit({ hash: 'c' })] }), false);
  assert.strictEqual(isSameLogHead({ loaded, head: [commit({ hash: 'c' }), commit({ hash: 'b', refs: ['HEAD -> refs/heads/main'] })] }), false);
  assert.strictEqual(isSameLogHead({ loaded, head: [...loaded, commit({ hash: 'a' })] }), false);
});

test('isWatchCheckDue：沒登記過就要；登記中不重複；監看中的 30 秒確認一次，失敗的 10 秒就再試', () => {
  const entry = ({ isWatched, isChecking = false }) => ({ isWatched, isChecking, checkedAt: 1000 });
  assert.strictEqual(isWatchCheckDue({ entry: undefined, now: 1000 }), true);
  assert.strictEqual(isWatchCheckDue({ entry: entry({ isWatched: false, isChecking: true }), now: 99000 }), false);
  assert.strictEqual(isWatchCheckDue({ entry: entry({ isWatched: true }), now: 30999 }), false);
  assert.strictEqual(isWatchCheckDue({ entry: entry({ isWatched: true }), now: 31000 }), true);
  assert.strictEqual(isWatchCheckDue({ entry: entry({ isWatched: false }), now: 10999 }), false);
  assert.strictEqual(isWatchCheckDue({ entry: entry({ isWatched: false }), now: 11000 }), true);
});

test('lastFetchAfter：讀的途中又有變動就回 0（馬上再讀），否則是讀完的時間', () => {
  assert.strictEqual(lastFetchAfter({ startedAt: 100, changedAt: undefined, now: 200 }), 200);
  assert.strictEqual(lastFetchAfter({ startedAt: 100, changedAt: 99, now: 200 }), 200);
  assert.strictEqual(lastFetchAfter({ startedAt: 100, changedAt: 150, now: 200 }), 0);
});

// ---- Git Graph 工具列 ----

const { branchLabelOf, keptBranches, branchSummary, matchCommits, stepMatch } = global.window.__paGitCalc;

test('branchLabelOf／branchSummary：完整名稱變成給人看的名字，選單按鈕顯示選了什麼', () => {
  assert.strictEqual(branchLabelOf('refs/heads/feature/login'), 'feature/login');
  assert.strictEqual(branchLabelOf('refs/remotes/origin/main'), 'origin/main');
  assert.strictEqual(branchSummary([]), '全部分支');
  assert.strictEqual(branchSummary(['refs/remotes/origin/main']), 'origin/main');
  assert.strictEqual(branchSummary(['refs/heads/a', 'refs/heads/b']), '2 個分支');
});

test('keptBranches：被刪掉的分支、關掉遠端後的遠端分支都從選取裡拿掉', () => {
  const branches = ['refs/heads/main', 'refs/heads/dev', 'refs/remotes/origin/main'];
  const chosen = ['refs/heads/dev', 'refs/heads/gone', 'refs/remotes/origin/main'];
  assert.deepStrictEqual(keptBranches({ chosen, branches, isRemoteShown: true }), ['refs/heads/dev', 'refs/remotes/origin/main']);
  assert.deepStrictEqual(keptBranches({ chosen, branches, isRemoteShown: false }), ['refs/heads/dev']);
});

test('matchCommits：找標題、作者、分支與標籤（不分大小寫），hash 只認開頭', () => {
  const commits = [
    { hash: 'abc1234', subject: 'Fix Login bug', author: 'Amy', refs: ['HEAD -> refs/heads/main'] },
    { hash: 'def5678', subject: '調整版面', author: 'Bob', refs: ['tag: refs/tags/v1.2', 'refs/remotes/origin/release'] },
    { hash: '9990abc', subject: 'docs', author: 'amy', refs: [] },
  ];
  const find = (query) => matchCommits({ commits, query });
  assert.deepStrictEqual(find('login'), ['abc1234']);
  assert.deepStrictEqual(find('AMY'), ['abc1234', '9990abc']);
  assert.deepStrictEqual(find('版面'), ['def5678']);
  assert.deepStrictEqual(find('origin/rel'), ['def5678']);
  assert.deepStrictEqual(find('v1.2'), ['def5678']);
  // hash 中間有 abc 的不算（9990abc），開頭是 abc 的才算
  assert.deepStrictEqual(find('abc'), ['abc1234']);
  assert.deepStrictEqual(find('   '), []);
});

test('stepMatch：上一筆／下一筆會繞回去；目前那筆不在結果裡就從第一筆開始', () => {
  const hashes = ['a', 'b', 'c'];
  assert.strictEqual(stepMatch({ hashes, current: 'a', step: 1 }), 'b');
  assert.strictEqual(stepMatch({ hashes, current: 'c', step: 1 }), 'a');
  assert.strictEqual(stepMatch({ hashes, current: 'a', step: -1 }), 'c');
  assert.strictEqual(stepMatch({ hashes, current: 'gone', step: 1 }), 'a');
  assert.strictEqual(stepMatch({ hashes: [], current: null, step: 1 }), null);
});
