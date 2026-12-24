// 「🛡 資安檢查」：請正在看的 Claude 檢查一個 git repo。入口是 Git 面板每個 repo 的提交列（git.js）與指令面板（command-palette.js）。
// 三種檢查都是送一行斜線指令進終端機，用工坊內建的 skill（一定要帶 plugin 前綴：使用者 ~/.claude/skills 裡可能有同名的舊版）：
// - 這次的改動：security-audit 的 diff review。不用 Claude Code 內建的 /security-review：它固定拿 origin/HEAD 比，
//   沒有遠端、或資料夾本身不是 repo（底下才有好幾個 repo）時一開始就失敗，也看不到還沒追蹤的新檔
// - 找 XSS：xss-audit
// - 整個專案健檢：security-audit 的 unit review，又久又貴，送出前先跳確認
// 報告寫在 <repo>/.security-reports（Rust 的 security_reports.rs 先建好，裡面自帶忽略全部的 .gitignore）：報告列出還沒修的漏洞，不能跟著 commit 出去。
// 掛在 window.__paSecurity：canRun()、openMenu({ x, y, repo })、pick(dir)；repo＝{ path, name }
// 測試：node --test src/security-check.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  const AUDIT_COMMAND = '/pixel-agents-app:security-audit';
  const XSS_COMMAND = '/pixel-agents-app:xss-audit';
  const CHECKS = [
    {
      id: 'change',
      label: '檢查這次的改動',
      detail: '還沒提交的，加上還沒合併回主分支的。約幾分鐘',
      requestOf: (target) =>
        `${AUDIT_COMMAND} 用 diff review 檢查 ${target} 這次的改動：--head WORKTREE（含未提交與未追蹤的檔案），--base 用 origin/HEAD，沒有就用本機的主分支，再沒有就用 HEAD。`,
    },
    {
      id: 'xss',
      label: '找 XSS 漏洞（前端專案）',
      detail: '看整個專案會不會讓別人的程式碼在網頁上執行。約 5～20 分鐘',
      requestOf: (target) => `${XSS_COMMAND} 檢查 ${target} 整個專案。`,
    },
    {
      id: 'full',
      label: '整個專案健檢…',
      detail: '開很多個 Claude 分頭讀完整個專案。可能一兩個小時，很花用量',
      requestOf: (target) => `${AUDIT_COMMAND} 對 ${target} 做整個專案的完整健檢（unit review）。先跑 advise.cjs，告訴我要開幾個 agent、估計多久，我同意才開始。`,
    },
  ];
  // 2026-12-24-1530：每次檢查一份報告，檔名看得出先後
  const stampOf = (date) => {
    const pad = (value) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}-${pad(date.getHours())}${pad(date.getMinutes())}`;
  };
  // 一定是一行、而且要短：貼上的內容太長時 Claude Code 會收成「[Pasted text]」，開頭的斜線指令就不會被當成指令
  const requestText = ({ check, repo, reportDir, now }) =>
    [
      check.requestOf(`「${repo.name}」（${repo.path}）`),
      '只檢查，不要改專案的檔案，除非我之後要求。',
      `報告用正體中文寫到 ${reportDir}，檔名 ${check.id}-${stampOf(now)}.md，過程檔也只放這個資料夾，不要 commit。`,
      '報告先說結論，每個問題標「確定」或「需要人確認」，附檔案行號、怎麼被利用、怎麼修。做完在這裡用幾句話講結論。',
    ].join('');
  if (typeof module === 'object' && module.exports) {
    module.exports = { CHECKS, requestText, stampOf };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 選單大約的寬度，只用來置中
  const MENU_WIDTH = 376;
  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const shownAgentId = () => app()?.terminalState?.().shownAgentId ?? null;
  // 普通終端機與瀏覽器角色沒有 skill 可以叫
  const NON_CLAUDE_NAME = /^(終端機|瀏覽器)( \d+)?$/;
  const canRun = () => {
    const agentId = shownAgentId();
    return agentId != null && (Boolean(app().sessionOf?.(agentId)) || !NON_CLAUDE_NAME.test(app().agentNameOf?.(agentId) ?? ''));
  };

  const confirmFull = (repo) =>
    ui().confirm({
      title: `對「${repo.name}」做整個專案健檢？`,
      lines: [
        '會開很多個 Claude 分頭讀完整個專案，再互相覆核。',
        '小專案約 20～40 分鐘；中型專案約 1～2.5 小時，用量大約值 17～51 美元（原作者的數字），都算進你的 Claude 用量。',
        '送出後 Claude 會先估要開幾個、跑多久，再問你一次才開始。',
      ],
      warning: '專案的程式碼如果來路不明，原作者建議在容器或虛擬機裡跑。',
      okText: '送出',
    });

  const run = async ({ check, repo }) => {
    const agentId = shownAgentId();
    if (check.id === 'full' && !(await confirmFull(repo))) return;
    try {
      const reportDir = await invoke('security_report_dir', { dir: repo.path });
      // 確認視窗開著時可能切到別的 agent：只送給按下去那時看的那一個
      if (shownAgentId() !== agentId || !canRun()) return ui().notice({ title: '沒有送出', lines: ['正在看的 Claude 換了，請再按一次。'] });
      window.__paSkills.send(requestText({ check, repo, reportDir, now: new Date() }));
    } catch (error) {
      ui().notice({ title: '沒有送出資安檢查', lines: [String(error?.message ?? error)] });
    }
  };

  const openMenu = ({ x, y, repo }) => {
    const choices = CHECKS.map((check) => ({ label: check.label, detail: check.detail, onClick: () => run({ check, repo }) }));
    window.__paGitMenu.show({ x, y, items: [{ label: `🛡 檢查「${repo.name}」這個 repo`, isDisabled: true }, ...choices] });
  };

  // 指令面板用：不必先打開 Git 面板。資料夾底下有好幾個 repo 時先問是哪一個
  const pick = async (dir) => {
    const repos = dir ? await invoke('git_repos', { dir }) : [];
    if (repos.length === 0) return ui().notice({ title: '這個資料夾沒有 git repo', lines: ['資安檢查以 git repo 為單位。'] });
    const path = repos.length === 1 ? repos[0].path : await ui().choose({ title: '要檢查哪一個 repo？', options: repos.map((repo) => ({ text: repo.name, value: repo.path })) });
    const repo = repos.find((candidate) => candidate.path === path);
    // 從指令面板來沒有按鈕可以對齊：開在畫面中間偏上，跟面板差不多的位置
    if (repo) openMenu({ x: window.innerWidth / 2 - MENU_WIDTH / 2, y: window.innerHeight / 4, repo });
  };

  window.__paSecurity = { canRun, openMenu, pick };
})();
