// 從「+」的資料夾選單選一個資料夾啟動 agent 時，自動用資料夾名稱幫 agent 取名（不再是「Agent 3」）；
// 名字已經有人用就加空格＋編號：demo-webapp、demo-webapp 2、demo-webapp 3…
// 資料夾選單的每一列（data-testid="directory-row"）裡，資料夾名稱的 <span> 的 title 是路徑、文字是名字；
// 點這一列（含列右邊挑角色的圖示）就會啟動，所以在捕獲階段先記下名字，等新的 agent 出現再取名（已經有名字的不蓋掉）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const DIRECTORY_ROW = '[data-testid="directory-row"]';
  // 左邊資料夾面板每一列的「＋」；同一個 section 的第一個 <span> 是資料夾名稱
  const FOLDER_LAUNCH = '[data-testid="folder-launch"]';
  const NAME_MAX_LENGTH = 20;
  // 跟 shell-terminal.js 一樣：新 agent 通常幾秒內出現
  const NAME_WAIT_MS = 15000;
  const NAME_POLL_MS = 300;

  const app = () => window.__pixelAgentsApp;

  // 第一個沒人用的名字：base、base 2、base 3…；編號會讓名字變長，所以 base 要先留出位置
  const uniqueName = ({ base, used }) => {
    const free = (n) => {
      const suffix = n === 1 ? '' : ` ${n}`;
      return `${base.slice(0, NAME_MAX_LENGTH - suffix.length)}${suffix}`;
    };
    const number = Array.from({ length: used.size + 1 }, (_, index) => index + 1).find((n) => !used.has(free(n)));
    return free(number);
  };

  // 目前所有 agent 已經在用的名字（有終端機的，加上頭像欄裡看得到的）
  const namesInUse = () => {
    const ids = new Set([
      ...app().terminalState().agentIds,
      ...[...document.querySelectorAll('[data-pa-agent-id]')].map((el) => Number(el.dataset.paAgentId)),
    ]);
    return new Set([...ids].map((id) => app().agentNameOf?.(id)).filter(Boolean));
  };

  // 已經決定、但新 agent 還沒出現的名字：連續很快開兩個同資料夾的 agent 時，第二個要接著編號
  const pendingNames = new Set();
  // 已經分配過名字的新 agent：連續啟動時，每一次啟動各認領一個不同的新 agent
  const claimedAgents = new Set();

  const nameNewAgent = ({ before, folderName }) => {
    const name = uniqueName({ base: folderName, used: new Set([...namesInUse(), ...pendingNames]) });
    pendingNames.add(name);
    const deadline = Date.now() + NAME_WAIT_MS;
    const poll = () => {
      const agentId = app().terminalState().agentIds.find((id) => !before.has(id) && !claimedAgents.has(id));
      if (agentId == null) {
        if (Date.now() < deadline) return setTimeout(poll, NAME_POLL_MS);
        return pendingNames.delete(name);
      }
      claimedAgents.add(agentId);
      if (!app().agentNameOf?.(agentId)) app().setAgentName?.({ agentId, name });
      pendingNames.delete(name);
    };
    poll();
  };

  // 給其他腳本（例如 shell-terminal.js 開「終端機」）用：拿一個沒人用的名字並先保留一陣子，新 agent 出現前不會被別人拿走
  app().reserveAgentName = (base) => {
    const name = uniqueName({ base, used: new Set([...namesInUse(), ...pendingNames]) });
    pendingNames.add(name);
    setTimeout(() => pendingNames.delete(name), NAME_WAIT_MS);
    return name;
  };

  // 捕獲階段先記下來：點下去後選單會關掉、元件就拿不到了
  const onClick = (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const nameEl = target?.closest(DIRECTORY_ROW)?.querySelector('span[title]') ?? target?.closest(FOLDER_LAUNCH)?.closest('section')?.querySelector('span');
    const folderName = nameEl?.textContent?.trim();
    if (!folderName) return;
    nameNewAgent({ before: new Set(app().terminalState().agentIds), folderName });
  };

  document.addEventListener('click', onClick, true);
})();
