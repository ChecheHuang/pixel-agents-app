// 開在獨立分支（git worktree）的 agent：同一個 repo 開好幾個 agent 時各改各的，不會互相蓋掉檔案（後端見 src/git/worktree.rs）。
// - 開：「+」選單每列右邊的「獨立分支」、資料夾清單右鍵、或指令面板「在 X 開 Claude（獨立分支）」→ 取名字 → 建 worktree
//   → 有填準備指令就先跑完（src/git/setup.rs）→ 加進「+」清單（pixel-agents 才給 sessionId）→ 開 Claude
// - 準備指令只有使用者自己在視窗裡填的那一行，每個專案各記一份在這台電腦；不從專案的檔案讀（專案可能是別人的）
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

  // ---- 準備指令 ----
  // 匯出／匯入設定時會跳過這個 key（settings-backup.js）：別人給的設定檔不該帶指令進來
  const SETUP_KEY = 'pixel-agents-app:worktree-setup';
  const setupKeyOf = (path) => path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
  const readSetups = () => {
    try {
      return JSON.parse(localStorage.getItem(SETUP_KEY) ?? '{}');
    } catch {
      return {};
    }
  };
  const setupOf = (path) => readSetups()[setupKeyOf(path)] ?? '';
  const rememberSetup = ({ path, command }) => {
    const { [setupKeyOf(path)]: _previous, ...others } = readSetups();
    localStorage.setItem(SETUP_KEY, JSON.stringify(command ? { ...others, [setupKeyOf(path)]: command } : others));
  };

  // 跑的時候在畫面下方留一條，不擋操作；可以同時有好幾條
  const PROGRESS_ID = 'pa-worktree-progress';
  const showProgress = ({ slug, command, onSkip }) => {
    const host =
      document.getElementById(PROGRESS_ID) ??
      (() => {
        const created = Object.assign(document.createElement('div'), { id: PROGRESS_ID });
        Object.assign(created.style, { position: 'fixed', left: '50%', bottom: '24px', transform: 'translateX(-50%)', zIndex: '1500', display: 'flex', flexDirection: 'column', gap: '8px', maxWidth: 'calc(100vw - 32px)' });
        document.body.append(created);
        return created;
      })();
    const row = document.createElement('div');
    row.setAttribute('role', 'status');
    Object.assign(row.style, {
      display: 'flex', alignItems: 'center', gap: '12px', padding: '8px 12px', boxSizing: 'border-box', fontFamily: 'var(--pa-font)', fontSize: 'var(--pa-font-size, 16px)',
      color: 'var(--color-text, #ffffffe6)', background: 'var(--color-bg, #1e1e2e)', border: '2px solid var(--color-border, #4a4a6a)', boxShadow: '4px 4px 0 var(--color-shadow, #0008)',
    });
    const text = Object.assign(document.createElement('span'), { textContent: `正在準備「${slug}」：${command}`, title: command });
    Object.assign(text.style, { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', minWidth: '0' });
    const skip = ui().button({ text: '不等了，直接開', title: '停止這個指令，馬上開 Claude', onClick: () => { skip.disabled = true; onSkip(); } });
    skip.style.flex = 'none';
    row.append(text, skip);
    host.append(row);
    return () => row.remove();
  };

  const SETUP_PROBLEM = {
    failed: ({ code }) => `指令失敗了${code == null ? '' : `（代碼 ${code}）`}，Claude 照樣開好了。最後幾行：`,
    timeout: () => '指令跑太久，已經停掉，Claude 照樣開好了。最後幾行：',
  };
  // 失敗不擋著開 Claude（它可以自己看情況補裝），只說明
  const runSetup = async ({ created, command }) => {
    const hide = showProgress({ slug: created.slug, command, onSkip: () => invoke('worktree_setup_cancel', { dir: created.path }) });
    try {
      const done = await invoke('worktree_setup', { dir: created.path, command });
      const problem = SETUP_PROBLEM[done.result]?.(done);
      return problem ? [`${command}`, problem, ...done.output] : null;
    } catch (error) {
      return [errorText(error)];
    } finally {
      hide();
    }
  };

  const launch = async ({ directory }) => {
    const answers = await ui().askFields({
      title: `在「${directory.name}」開獨立分支`,
      lines: ['新的 agent 會在自己的資料夾、自己的分支上改，不會跟其他 agent 互相蓋掉。', '分支從目前的分支最新的 commit 開始；還沒 commit 的改動不會帶過去。', '.env 這類被 git 忽略的檔案，要在專案根目錄的 .worktreeinclude 列出來才會一起複製（寫法跟 .gitignore 一樣）。'],
      fields: [
        { label: '名字（會拿來當分支名稱：英文、數字、-）', placeholder: '例如：fix-login' },
        { label: '準備指令（可不填；開 Claude 之前先在新資料夾跑，這個專案下次會自動帶入）', placeholder: '例如：npm ci', value: setupOf(directory.path) },
      ],
      okText: '開始',
    });
    if (!answers) return;
    const [name, command] = answers;
    try {
      const created = await invoke('worktree_create', { dir: directory.path, name });
      rememberSetup({ path: directory.path, command });
      if (created.copyFailed.length) ui().notice({ title: '有些檔案沒帶到獨立分支', lines: ['分支已經開好了，但 .worktreeinclude 列的這些檔案沒複製成功：', ...created.copyFailed] });
      const setupProblem = command ? await runSetup({ created, command }) : null;
      // ⎇ 這類符號一般字型沒有，名稱用中文標示
      const label = `${directory.name}（分支 ${created.slug}）`;
      const listed = (await window.__paEnsureDirectoryListed?.({ path: created.path, name: label })) ?? { name: label, path: created.path };
      await app().launchClaude({ directory: listed, name: created.slug });
      if (setupProblem) ui().notice({ title: '準備指令沒有完成', lines: setupProblem });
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
