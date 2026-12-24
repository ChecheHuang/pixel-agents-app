// 執行：node --test src/git-calc.test.js
const test = require('node:test');
const assert = require('node:assert');

// git-calc.js 掛在 window 上（頁面裡用的），這裡給它一個假的 window
global.window = {};
require('./git-calc.js');
const { remoteErrorSummary, isSameLogHead, isWatchCheckDue, lastFetchAfter } = global.window.__paGitCalc;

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
