// Git 面板（git.js）用的純計算：整理變更清單、分支徽章、時間文字，不碰畫面也不呼叫 Tauri，所以可以直接用 node 測。
// 比較重的計算（並排 diff 解析與折疊、圖譜線排版）在 Rust（src/git/diffview.rs、graph.rs）。
// 掛在 window.__paGitCalc。
(() => {
  // ---- 變更清單 ----

  // 合併衝突中的檔案：git status 的兩個狀態字元是這幾種組合（兩邊都改 UU、兩邊都新增 AA、一邊刪一邊改 UD／DU…）
  const CONFLICT_STATES = new Set(['DD', 'AU', 'UD', 'UA', 'DU', 'AA', 'UU']);
  const isConflict = ({ index, worktree }) => CONFLICT_STATES.has(`${index}${worktree}`);
  // 一個檔案可以同時在「已暫存」與「未暫存」（暫存後又改了）；衝突中的只放在「合併變更」，解完（暫存）才會移到「暫存的變更」
  const GROUPS = [
    { kind: 'conflict', title: '合併變更', has: isConflict },
    { kind: 'staged', title: '暫存的變更', has: (file) => !isConflict(file) && file.index !== ' ' && file.index !== '?' },
    { kind: 'unstaged', title: '變更', has: (file) => !isConflict(file) && file.worktree !== ' ' && file.index !== '?' },
    { kind: 'untracked', title: '未追蹤', has: ({ index }) => index === '?' },
  ];
  const groupChanges = (changes) =>
    GROUPS.map(({ kind, title, has }) => ({ kind, title, files: changes.filter(has) })).filter(
      ({ files }) => files.length > 0,
    );

  // 狀態字元：已暫存看 index，其他看 worktree；未追蹤顯示成 U、衝突顯示成 !（跟 VS Code 一樣）
  const LETTER_LABELS = { M: '修改', A: '新增', D: '刪除', R: '改名', C: '複製', U: '衝突', T: '型態變更', '!': '衝突' };
  const letterOf = ({ kind, file }) => {
    if (kind === 'conflict') return '!';
    const raw = kind === 'staged' ? file.index : file.worktree === ' ' ? file.index : file.worktree;
    return raw === '?' ? 'U' : raw;
  };

  // 「src/main.rs」→ { name: 'main.rs', dir: 'src' }：檔名醒目、資料夾淡色放後面
  const splitPath = (path) => {
    const cut = path.lastIndexOf('/');
    return cut < 0 ? { name: path, dir: '' } : { name: path.slice(cut + 1), dir: path.slice(0, cut) };
  };

  // ---- 進行到一半的操作（合併、rebase…）----

  // status.operation.kind → 畫面上怎麼稱呼
  const OPERATION_LABELS = { merge: '合併', rebase: 'rebase', 'cherry-pick': 'cherry-pick', revert: 'revert' };
  // 提交框上方那一行：現在在做什麼、還剩幾個衝突
  const operationSummary = ({ operation, conflicts }) => {
    const label = OPERATION_LABELS[operation.kind] ?? operation.kind;
    return conflicts > 0 ? `${label}到一半：還有 ${conflicts} 個檔案有衝突` : `${label}到一半：衝突都解完了，按「繼續」完成`;
  };
  // 請 agent 解衝突時列出的檔案上限（一定要一行、而且要短，見 security-check.js 的 requestText）
  const MAX_LISTED_CONFLICTS = 20;
  const conflictRequest = ({ root, operation, paths }) => {
    const label = OPERATION_LABELS[operation?.kind] ?? '合併';
    const listed = paths.slice(0, MAX_LISTED_CONFLICTS).join('、');
    const more = paths.length > MAX_LISTED_CONFLICTS ? `等 ${paths.length} 個` : '';
    return [
      `${root} 這個 repo ${label}到一半，這些檔案有衝突：${listed}${more}。`,
      '請逐一解掉衝突標記，兩邊的意圖都要保留；拿不準該留哪一邊的先問我。',
      '解完的檔案用 git add 標記為已解決，但不要 commit、也不要 --continue，我看過再自己繼續。',
    ].join('');
  };

  // 還沒追蹤的整個資料夾 git 只列「dir/」一筆，沒有 diff 可看：不能選
  const isFolderPath = (path) => path.endsWith('/');
  const isStillListed = ({ groups, selected }) =>
    selected != null &&
    groups.some((group) => group.kind === selected.kind && group.files.some((file) => file.path === selected.path));

  // 重新讀到狀態後要選哪一個：還在同一組就維持；檔案移到別組（暫存／取消暫存後）就跟著它過去；
  // 都找不到（已經提交或還原）就是 null：分頁留著，顯示「沒有變更」，不會自己跳去別的檔案
  const followSelection = ({ groups, selected }) => {
    if (isStillListed({ groups, selected })) return selected;
    const moved = selected && groups.find((group) => group.files.some((file) => file.path === selected.path));
    return moved ? { kind: moved.kind, path: selected.path } : null;
  };

  // ---- 檢視區的分頁（像 VS Code 的編輯器分頁）----
  // editor = { tabs: [{ id, kind: 'graph'|'file'|'change'|'commit'|'page', path?, group?, hash?, repo?, isPreview }], activeId }
  // repo：變更、commit、Graph 分頁屬於哪個 repo（資料夾底下有好幾個時；null＝資料夾本身）。不同 repo 的同一個檔案是不同分頁
  // page：Claude 用 HTML 回答產生的頁面（path 是絕對路徑，內容由 page-view.js 蓋在檢視區上）

  const localTabIdOf = ({ kind, path, group, hash }) =>
    kind === 'graph' ? 'graph' : kind === 'change' ? `change:${group}:${path}` : kind === 'commit' ? `commit:${hash}:${path}` : `${kind}:${path}`;
  const tabIdOf = ({ repo, ...tab }) => (repo ? `${repo}|${localTabIdOf(tab)}` : localTabIdOf(tab));
  const makeTab = ({ kind, path = null, group = null, hash = null, repo = null }) => ({ id: tabIdOf({ kind, path, group, hash, repo }), kind, path, group, hash, repo, isPreview: kind !== 'graph' });
  // 內容跟著 repo 走的分頁；檔案、頁面分頁不分 repo
  const isRepoTab = ({ kind }) => kind === 'graph' || kind === 'change' || kind === 'commit';
  const pinned = (tab) => ({ ...tab, isPreview: false });

  // 開分頁：已經開著就切過去（isPinned 時順便固定）；預覽開法會取代原本的預覽分頁（同一個位置），沒有預覽分頁才加在目前分頁右邊
  const openTab = ({ editor, tab, isPinned }) => {
    const existing = editor.tabs.find((candidate) => candidate.id === tab.id);
    if (existing) {
      const tabs = isPinned ? editor.tabs.map((candidate) => (candidate.id === tab.id ? pinned(candidate) : candidate)) : editor.tabs;
      return { tabs, activeId: tab.id };
    }
    const next = isPinned ? pinned(tab) : tab;
    const previewIndex = next.isPreview ? editor.tabs.findIndex((candidate) => candidate.isPreview) : -1;
    if (previewIndex >= 0) return { tabs: editor.tabs.map((candidate, index) => (index === previewIndex ? next : candidate)), activeId: next.id };
    const activeIndex = editor.tabs.findIndex((candidate) => candidate.id === editor.activeId);
    const at = activeIndex < 0 ? editor.tabs.length : activeIndex + 1;
    return { tabs: [...editor.tabs.slice(0, at), next, ...editor.tabs.slice(at)], activeId: next.id };
  };

  // 關分頁：關的是目前分頁就切到右邊那個，沒有就左邊
  const closeTab = ({ editor, id }) => {
    const index = editor.tabs.findIndex((candidate) => candidate.id === id);
    if (index < 0) return editor;
    const tabs = editor.tabs.filter((candidate) => candidate.id !== id);
    if (editor.activeId !== id) return { tabs, activeId: editor.activeId };
    return { tabs, activeId: (tabs[index] ?? tabs[index - 1])?.id ?? null };
  };

  const pinTab = ({ editor, id }) => ({ ...editor, tabs: editor.tabs.map((candidate) => (candidate.id === id ? pinned(candidate) : candidate)) });

  // 變更的檔案移到別組（暫存後）：分頁跟著換成新的那組，位置不變
  const retargetTab = ({ editor, id, tab }) => ({
    tabs: editor.tabs.map((candidate) => (candidate.id === id ? { ...tab, isPreview: candidate.isPreview } : candidate)),
    activeId: editor.activeId === id ? tab.id : editor.activeId,
  });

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

  // git pull／push 失敗時要給使用者看的原因。git 的輸出很長：真正的原因在 fatal:／error:／! [rejected]／CONFLICT 開頭的那幾行，
  // hint: 是建議做法。有原因就只留原因（最多兩行）；沒有這種行（例如沒設定上游）時，原因寫在最前面，取開頭兩行
  const REASON_LINE = /^(fatal:|error:|CONFLICT |! \[)/;
  const SUMMARY_LINES = 2;
  const remoteErrorSummary = (text) => {
    const lines = String(text)
      .split('\n')
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith('hint:'));
    const reasons = lines.filter((line) => REASON_LINE.test(line));
    return (reasons.length > 0 ? reasons : lines).slice(0, SUMMARY_LINES).join(' ');
  };

  // 重讀回來的最前面一段（head）跟手上已經載入的（loaded）開頭一樣嗎：同樣的 commit、同樣的分支與標籤
  const isSameLogHead = ({ loaded, head }) =>
    head.every((commit, index) => loaded[index]?.hash === commit.hash && loaded[index].refs.join('\n') === commit.refs.join('\n'));

  // ---- Git Graph 上方的工具列（分支篩選、搜尋） ----

  const REMOTE_REF_PREFIX = 'refs/remotes/';
  const LOCAL_REF_PREFIX = 'refs/heads/';
  const isRemoteRef = (ref) => ref.startsWith(REMOTE_REF_PREFIX);
  // 分支的完整名稱 → 給人看的名字：refs/heads/main → main、refs/remotes/origin/main → origin/main
  const branchLabelOf = (ref) => ref.slice((isRemoteRef(ref) ? REMOTE_REF_PREFIX : LOCAL_REF_PREFIX).length);
  // 選過的分支裡現在還選得到的：分支被刪掉、或關掉「顯示遠端分支」之後，選著的遠端分支要拿掉
  const keptBranches = ({ chosen, branches, isRemoteShown }) => chosen.filter((ref) => branches.includes(ref) && (isRemoteShown || !isRemoteRef(ref)));
  // 分支選單按鈕上的字
  const branchSummary = (chosen) => (chosen.length === 0 ? '全部分支' : chosen.length === 1 ? branchLabelOf(chosen[0]) : `${chosen.length} 個分支`);

  // 搜尋 commit：標題、作者、分支／標籤名稱有這段字（不分大小寫），或 hash 以它開頭；回符合的 hash（照清單順序）
  const matchCommits = ({ commits, query }) => {
    const needle = query.trim().toLowerCase();
    if (!needle) return [];
    const isMatch = (commit) =>
      commit.hash.startsWith(needle) || [commit.subject, commit.author, ...parseRefs(commit.refs).map(({ name }) => name)].some((text) => text.toLowerCase().includes(needle));
    return commits.filter(isMatch).map((commit) => commit.hash);
  };
  // 上一筆／下一筆（到頭尾就繞回去）；目前那筆已經不在結果裡就從第一筆開始。沒有結果回 null
  const stepMatch = ({ hashes, current, step }) => {
    if (hashes.length === 0) return null;
    const index = hashes.indexOf(current);
    return index === -1 ? hashes[0] : hashes[(index + step + hashes.length) % hashes.length];
  };

  // commit 詳情的檔案樹：files（[{ path, ... }]）→ 依顯示順序排好的列。
  // 只有一個子資料夾、本身沒有檔案的資料夾合併成一列（apps / M901_New），跟 VS Code Git Graph 一樣；
  // collapsed 是收起來的資料夾 key（完整路徑），它底下的列不列出
  const fileTree = ({ files, collapsed }) => {
    const root = { dirs: new Map(), files: [] };
    files.forEach((file) => {
      const parts = file.path.split('/');
      const folder = parts.slice(0, -1).reduce((node, name) => {
        if (!node.dirs.has(name)) node.dirs.set(name, { dirs: new Map(), files: [] });
        return node.dirs.get(name);
      }, root);
      folder.files.push({ file, name: parts.at(-1) });
    });
    const byName = (a, b) => a.localeCompare(b, 'en', { sensitivity: 'base' });
    const walk = ({ node, depth, prefix }) =>
      [...node.dirs.keys()].sort(byName).flatMap((name) => {
        // 一路往下合併只有單一子資料夾的鏈
        const merge = ({ names, current }) =>
          current.files.length === 0 && current.dirs.size === 1
            ? merge({ names: [...names, [...current.dirs.keys()][0]], current: [...current.dirs.values()][0] })
            : { names, current };
        const { names, current } = merge({ names: [name], current: node.dirs.get(name) });
        const key = [prefix, ...names].filter(Boolean).join('/');
        const isCollapsed = collapsed.has(key);
        const row = { kind: 'dir', key, name: names.join(' / '), depth, isCollapsed };
        return isCollapsed ? [row] : [row, ...walk({ node: current, depth: depth + 1, prefix: key })];
      }).concat(
        [...node.files].sort((a, b) => byName(a.name, b.name)).map(({ file, name }) => ({ kind: 'file', key: file.path, name, depth, file })),
      );
    return walk({ node: root, depth: 0, prefix: '' });
  };

  // ---- 時間 ----

  // 圖譜的日期欄：2026-12-16 13:54（本地時間）
  const formatDateTime = (unixSeconds) => {
    const date = new Date(unixSeconds * 1000);
    const pad = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  };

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

  // 行尾 blame 的文字與滑鼠提示（檔案檢視、diff 共用）；entry 是 git_blame 回傳的 commits 之一，now 是秒
  const UNCOMMITTED_BLAME = '你，尚未提交的修改';
  const blameLabel = ({ entry, now }) =>
    entry.isUncommitted
      ? { text: UNCOMMITTED_BLAME, title: UNCOMMITTED_BLAME }
      : {
          text: `${entry.author}，${relativeTime({ time: entry.time, now })} • ${entry.summary}`,
          title: `${entry.summary}\n${entry.author} · ${new Date(entry.time * 1000).toLocaleString('zh-TW')}\n${entry.hash.slice(0, 8)}`,
        };

  // ---- 檔案監看 ----

  // 監看可能悄悄失效（repo 資料夾被搬走、換成另一個），所以監看中的也隔一陣子向 Rust 確認一次；沒監看成功的早點再試（資料夾可能剛重建好）
  const WATCH_RECHECK_MS = 30000;
  const WATCH_RETRY_MS = 10000;
  // entry＝{ isWatched, isChecking, checkedAt }，沒登記過是 undefined
  const isWatchCheckDue = ({ entry, now }) => {
    if (!entry) return true;
    return !entry.isChecking && now - entry.checkedAt >= (entry.isWatched ? WATCH_RECHECK_MS : WATCH_RETRY_MS);
  };
  // 讀完之後「上次讀的時間」：讀的途中又有變動的話，讀到的可能是舊的，回 0 讓下一輪馬上再讀
  const lastFetchAfter = ({ startedAt, changedAt, now }) => (changedAt != null && changedAt >= startedAt ? 0 : now);

  window.__paGitCalc = {
    isWatchCheckDue,
    lastFetchAfter,
    LETTER_LABELS,
    groupChanges,
    isConflict,
    OPERATION_LABELS,
    operationSummary,
    conflictRequest,
    letterOf,
    splitPath,
    isStillListed,
    followSelection,
    isFolderPath,
    makeTab,
    isRepoTab,
    openTab,
    closeTab,
    pinTab,
    retargetTab,
    parseRefs,
    isRemoteRef,
    branchLabelOf,
    keptBranches,
    branchSummary,
    matchCommits,
    stepMatch,
    remoteErrorSummary,
    isSameLogHead,
    fileTree,
    formatDateTime,
    relativeTime,
    blameLabel,
  };
})();
