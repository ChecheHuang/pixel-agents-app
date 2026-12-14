// Git 面板（git.js）用的純計算：整理變更清單、分支徽章、時間文字，不碰畫面也不呼叫 Tauri，所以可以直接用 node 測。
// 比較重的計算（並排 diff 解析與折疊、圖譜線排版）在 Rust（src/git/diffview.rs、graph.rs）。
// 掛在 window.__paGitCalc。
(() => {
  // ---- 變更清單 ----

  // 一個檔案可以同時在「已暫存」與「未暫存」（暫存後又改了）
  const GROUPS = [
    { kind: 'staged', title: '暫存的變更', has: ({ index }) => index !== ' ' && index !== '?' },
    { kind: 'unstaged', title: '變更', has: ({ index, worktree }) => worktree !== ' ' && index !== '?' },
    { kind: 'untracked', title: '未追蹤', has: ({ index }) => index === '?' },
  ];
  const groupChanges = (changes) =>
    GROUPS.map(({ kind, title, has }) => ({ kind, title, files: changes.filter(has) })).filter(
      ({ files }) => files.length > 0,
    );

  // 狀態字元：已暫存看 index，其他看 worktree；未追蹤顯示成 U（跟 VS Code 一樣）
  const LETTER_LABELS = { M: '修改', A: '新增', D: '刪除', R: '改名', C: '複製', U: '衝突', T: '型態變更' };
  const letterOf = ({ kind, file }) => {
    const raw = kind === 'staged' ? file.index : file.worktree === ' ' ? file.index : file.worktree;
    return raw === '?' ? 'U' : raw;
  };

  // 「src/main.rs」→ { name: 'main.rs', dir: 'src' }：檔名醒目、資料夾淡色放後面
  const splitPath = (path) => {
    const cut = path.lastIndexOf('/');
    return cut < 0 ? { name: path, dir: '' } : { name: path.slice(cut + 1), dir: path.slice(0, cut) };
  };

  // 還沒追蹤的整個資料夾 git 只列「dir/」一筆，沒有 diff 可看：不能選、自動選取時也跳過
  const isFolderPath = (path) => path.endsWith('/');
  const firstSelection = (groups) => {
    const group = groups.find((candidate) => candidate.files.some((file) => !isFolderPath(file.path)));
    return group ? { kind: group.kind, path: group.files.find((file) => !isFolderPath(file.path)).path } : null;
  };
  const isStillListed = ({ groups, selected }) =>
    selected != null &&
    groups.some((group) => group.kind === selected.kind && group.files.some((file) => file.path === selected.path));

  // 重新讀到狀態後要選哪一個：還在同一組就維持；檔案移到別組（暫存／取消暫存後）就跟著它過去；都找不到才選第一個
  const followSelection = ({ groups, selected }) => {
    if (isStillListed({ groups, selected })) return selected;
    const moved = selected && groups.find((group) => group.files.some((file) => file.path === selected.path));
    return moved ? { kind: moved.kind, path: selected.path } : firstSelection(groups);
  };

  // ---- Git Graph ----

  // git log 的 %D（--decorate=full）→ 徽章：HEAD -> refs/heads/main、refs/remotes/origin/main、tag: refs/tags/v1
  const parseRefs = (refs) =>
    refs.map((ref) => {
      const isHead = ref.startsWith('HEAD -> ');
      const name = isHead ? ref.slice('HEAD -> '.length) : ref;
      if (name === 'HEAD') return { name: 'HEAD', kind: 'head' };
      if (name.startsWith('tag: ')) return { name: name.slice('tag: refs/tags/'.length), kind: 'tag' };
      if (name.startsWith('refs/remotes/')) return { name: name.slice('refs/remotes/'.length), kind: 'remote' };
      if (name.startsWith('refs/heads/')) return { name: name.slice('refs/heads/'.length), kind: isHead ? 'head' : 'branch' };
      return { name: name.replace(/^refs\//, ''), kind: 'other' };
    });

  // ---- 時間 ----

  const RELATIVE_UNITS = [
    { seconds: 365 * 24 * 3600, label: '年' },
    { seconds: 30 * 24 * 3600, label: '個月' },
    { seconds: 24 * 3600, label: '天' },
    { seconds: 3600, label: '小時' },
    { seconds: 60, label: '分鐘' },
  ];
  const relativeTime = ({ time, now }) => {
    const elapsed = Math.max(0, now - time);
    const unit = RELATIVE_UNITS.find(({ seconds }) => elapsed >= seconds);
    return unit ? `${Math.floor(elapsed / unit.seconds)} ${unit.label}前` : '剛剛';
  };

  window.__paGitCalc = {
    LETTER_LABELS,
    groupChanges,
    letterOf,
    splitPath,
    firstSelection,
    isStillListed,
    followSelection,
    isFolderPath,
    parseRefs,
    relativeTime,
  };
})();
