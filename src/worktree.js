// 開在獨立分支（git worktree）的 agent：同一個 repo 開好幾個 agent 時各改各的，不會互相蓋掉檔案（後端見 src/git/worktree.rs）。
// - 開：「+」資料夾清單右鍵、或指令面板「在 X 開 Claude（獨立分支）」→ 取名字 → 建 worktree → 加進「+」清單（pixel-agents 才給 sessionId）→ 開 Claude
// - 收：頭像卡片右鍵「合併回 <原分支>」「丟棄這個分支」。合併有衝突就停下來說明，不自動解；
//   合併完或丟棄後，關掉這個 agent、刪掉工作樹與分支，並從「+」清單拿掉
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const WORKTREE_PATH = /[\\/]\.claude[\\/]worktrees[\\/][a-z0-9-]+[\\/]?$/;
  // 關掉 agent 後等它的程序真的結束、放開資料夾，再刪工作樹；Windows 上資料夾被佔用會刪不掉，所以多試幾次
  const CLOSE_WAIT_MS = 15000;
  const CLOSE_POLL_MS = 300;
  const REMOVE_RETRIES = 4;
  const REMOVE_RETRY_MS = 1500;

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const folderNameOf = (path) => path.replace(/[\\/]+$/, '').split(/[\\/]/).pop();

  const pathOf = (agentId) => app().launchedDirectoryOf?.(agentId) ?? app().directoryOf?.(agentId) ?? null;
  const isWorktreeAgent = (agentId) => WORKTREE_PATH.test(pathOf(agentId) ?? '');

  const launch = async ({ directory }) => {
    const name = await ui().ask({
      title: `在「${directory.name}」開獨立分支`,
      lines: ['新的 agent 會在自己的資料夾、自己的分支上改，不會跟其他 agent 互相蓋掉。', '分支從目前的分支最新的 commit 開始；還沒 commit 的改動不會帶過去。', '.env 這類被 git 忽略的檔案，要在專案根目錄的 .worktreeinclude 列出來才會一起複製（寫法跟 .gitignore 一樣）。', '名字會拿來當分支名稱（英文、數字、-）：'],
      placeholder: '例如：fix-login',
      okText: '開始',
    });
    if (!name) return;
    try {
      const created = await invoke('worktree_create', { dir: directory.path, name });
      if (created.copyFailed.length) ui().notice({ title: '有些檔案沒帶到獨立分支', lines: ['分支已經開好了，但 .worktreeinclude 列的這些檔案沒複製成功：', ...created.copyFailed] });
      // ⎇ 這類符號一般字型沒有，名稱用中文標示
      const label = `${directory.name}（分支 ${created.slug}）`;
      const listed = (await window.__paEnsureDirectoryListed?.({ path: created.path, name: label })) ?? { name: label, path: created.path };
      await app().launchClaude({ directory: listed, name: created.slug });
    } catch (error) {
      ui().notice({ title: '開不了獨立分支', lines: [errorText(error)] });
    }
  };

  // 關掉 agent，等它從清單消失（Claude 程序結束、放開資料夾）
  const closeAgent = async (agentId) => {
    const onCloseAgent = app().officeView?.()?.props.onCloseAgent;
    if (!onCloseAgent) throw new Error('現在關不了這個 agent（辦公室畫面還沒準備好）');
    onCloseAgent(agentId);
    const deadline = Date.now() + CLOSE_WAIT_MS;
    const isGone = () => !app().terminalState().agentIds.includes(agentId);
    while (!isGone() && Date.now() < deadline) await sleep(CLOSE_POLL_MS);
    // 沒關成功就不能繼續：後面會把它的工作樹刪掉，它還在跑的話會一起丟掉它的檔案
    if (!isGone()) throw new Error('這個 agent 還沒關掉');
  };

  const removeWorktree = async ({ command, path }) => {
    const attempt = async (left) => {
      try {
        return await invoke(command, { dir: path });
      } catch (error) {
        if (left <= 1) throw error;
        await sleep(REMOVE_RETRY_MS);
        return attempt(left - 1);
      }
    };
    await attempt(REMOVE_RETRIES);
    app().sendToServer({ type: 'removeDirectory', path });
  };

  const finishUp = async ({ agentId, path, command }) => {
    try {
      await closeAgent(agentId);
      await removeWorktree({ command, path });
    } catch (error) {
      ui().notice({ title: '工作樹沒刪掉', lines: [errorText(error), `資料夾還在：${path}`, '等開著它的程式（編輯器、終端機）關掉後，可以在 Git 面板或用 git worktree remove 自己刪。'] });
    }
  };

  const mergeBack = async (agentId) => {
    const path = pathOf(agentId);
    try {
      const info = await invoke('worktree_info', { dir: path });
      if (info.isDirty) return ui().notice({ title: '還有沒 commit 的改動', lines: [`「${info.branch}」還有沒 commit 的改動。先請 agent commit（或在 Git 面板提交），再合併。`] });
      if (!info.ahead) {
        const isSure = await ui().confirm({ title: `「${info.branch}」沒有新的 commit`, lines: ['沒有東西要合併。要直接關掉這個 agent、刪掉這個獨立分支嗎？'], okText: '關掉並刪除' });
        return isSure && finishUp({ agentId, path, command: 'worktree_remove' });
      }
      const isSure = await ui().confirm({ title: `合併回「${info.base}」？`, lines: [`把「${info.branch}」的 ${info.ahead} 個 commit 合併回主資料夾的「${info.base}」。`, '有衝突會自動還原、什麼都不改，並告訴你哪些檔案衝突。'], okText: '合併' });
      if (!isSure) return;
      const message = await invoke('worktree_merge', { dir: path });
      const isDone = await ui().confirm({ title: '合併好了', lines: [message, '要關掉這個 agent、刪掉這個獨立分支的資料夾嗎？（commit 已經在主分支上了）'], okText: '關掉並刪除', cancelText: '先留著' });
      if (isDone) await finishUp({ agentId, path, command: 'worktree_remove' });
    } catch (error) {
      ui().notice({ title: '沒有合併', lines: [errorText(error)] });
    }
  };

  const discard = async (agentId) => {
    const path = pathOf(agentId);
    const isSure = await ui().confirm({
      title: '丟棄這個獨立分支？',
      lines: [`會關掉這個 agent，並刪掉「${folderNameOf(path)}」的資料夾與分支。`],
      warning: '還沒合併的 commit 與沒 commit 的改動都會不見，沒辦法復原。',
      okText: '丟棄',
    });
    if (isSure) await finishUp({ agentId, path, command: 'worktree_discard' });
  };

  // 頭像卡片右鍵選單的項目（agent-handoff.js 加進去）：只有開在獨立分支的 agent 才有
  const menuItemsFor = (agentId) =>
    isWorktreeAgent(agentId)
      ? [
          { text: '⎇ 合併回原分支…', title: '把這個 agent 在獨立分支上的 commit 合併回當初開它的分支', onClick: () => mergeBack(agentId) },
          { text: '🗑 丟棄這個分支…', title: '關掉這個 agent，刪掉它的資料夾與分支（沒合併的改動會不見）', onClick: () => discard(agentId) },
        ]
      : [];

  window.__paWorktree = { launch, menuItemsFor, isWorktreeAgent };
})();
