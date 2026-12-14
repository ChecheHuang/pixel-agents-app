// Claude Desktop 指揮 session 時，小程式這邊的入口（pixel-agents-mcp 經由 src/desktop_ops.rs 呼叫）：
// - confirm：會動手的操作（送字給 agent、開新 agent）先在這裡跳確認，使用者按「允許」才回 true；逾時或關掉都算拒絕。
//   請求有 grantLabel 時多一顆「允許，本 session 此網域不再問」，按了回 'session'（記住的事在 MCP 那邊做，這裡只回答案）；
//   請求有 timeoutMs 時用它當等待時間（長腳本要讓人讀完）
//   每個請求有 id：系統通知上的「允許／拒絕」按鈕（notify.rs）用 answer({ id }) 答同一個請求，答到的才算
// - log／entries／onChange：遙控紀錄。每一次確認（在這裡、在通知、在 Claude Desktop 對話裡）都記下來，
//   給收件匣的「Desktop 做了什麼」分頁看；紀錄存在小黑工作室這邊，Desktop 改不到
// - projects：「+」選單裡的專案資料夾 [{ name, path }]
// - nameAgent：新開的 agent 取名
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const MODAL_ID = 'pa-desktop-confirm';
  // 預設比 Rust 那邊等的 40 秒短一點，讓逾時的拒絕由頁面先收掉視窗
  const DEFAULT_CONFIRM_MS = 38000;

  const app = () => window.__pixelAgentsApp;

  const css = `
    #${MODAL_ID} { position: fixed; inset: 0; z-index: 3000; display: flex; align-items: center; justify-content: center; background: #0009; }
    #${MODAL_ID} .pa-dc-box {
      width: min(820px, 94vw); max-height: 88vh; display: flex; flex-direction: column; gap: 10px; padding: 16px 18px; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 16px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${MODAL_ID} .pa-dc-title { font-weight: 700; font-size: 18px; }
    /* 長腳本在這個區塊裡捲動；等寬字、自動換行，才不用左右拖 */
    #${MODAL_ID} .pa-dc-detail { white-space: pre-wrap; overflow: auto; overflow-wrap: anywhere; flex: 1 1 auto; min-height: 80px; padding: 10px; background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a); font: 15px/1.5 Consolas, "Microsoft JhengHei", monospace; user-select: text; }
    #${MODAL_ID} .pa-dc-hint { font-size: 14px; color: var(--color-text-muted, #ffffff80); }
    #${MODAL_ID} .pa-dc-actions { display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; }
    #${MODAL_ID} button { cursor: pointer; padding: 8px 18px; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-btn-bg, #3a3a52); }
    #${MODAL_ID} button.pa-dc-allow { background: var(--color-accent, #5b4bd5); }
    #${MODAL_ID} button.pa-dc-grant { background: var(--color-btn-bg, #3a3a52); border: 1px solid var(--color-accent, #5b4bd5); }
  `;

  const MAX_LOG = 100;
  const history = { entries: [], listeners: new Set() };
  const log = ({ title, detail, isAllowed, place }) => {
    history.entries = [{ at: Date.now(), title: String(title), detail: String(detail), isAllowed: Boolean(isAllowed), place }, ...history.entries].slice(0, MAX_LOG);
    history.listeners.forEach((listener) => listener());
    return true;
  };
  const clearLog = () => {
    history.entries = [];
    history.listeners.forEach((listener) => listener());
  };
  const entries = () => history.entries;
  const onChange = (listener) => history.listeners.add(listener);

  // 通知按鈕先答、但頁面上的視窗還在排隊的：記著，輪到它時直接用這個答案
  const earlyAnswers = new Map();
  const current = { id: null, finish: null };
  const answer = ({ id, isAllowed }) => {
    if (current.id === id) return current.finish({ answer: Boolean(isAllowed), place: 'notify' });
    earlyAnswers.set(id, Boolean(isAllowed));
  };

  // 同一時間只跳一個確認；後面來的排隊（Desktop 連續呼叫時不會疊出一堆視窗）
  let queue = Promise.resolve();
  const confirmOnce = ({ id, title, detail, grantLabel, timeoutMs }) =>
    new Promise((resolve) => {
      if (earlyAnswers.has(id)) {
        const early = earlyAnswers.get(id);
        earlyAnswers.delete(id);
        log({ title, detail, isAllowed: early, place: 'notify' });
        return resolve(early);
      }
      const overlay = Object.assign(document.createElement('div'), { id: MODAL_ID });
      const box = Object.assign(document.createElement('div'), { className: 'pa-dc-box' });
      const heading = Object.assign(document.createElement('div'), { className: 'pa-dc-title', textContent: title });
      const body = Object.assign(document.createElement('div'), { className: 'pa-dc-detail', textContent: detail });
      const hint = Object.assign(document.createElement('div'), { className: 'pa-dc-hint', textContent: '來自其他 Claude（Claude Desktop 或別的 agent）的請求，標題寫的是來源；不確定就按「拒絕」。' });
      const deny = Object.assign(document.createElement('button'), { type: 'button', textContent: '拒絕' });
      const allow = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-dc-allow', textContent: '允許' });
      const actions = Object.assign(document.createElement('div'), { className: 'pa-dc-actions' });
      const grant = grantLabel ? Object.assign(document.createElement('button'), { type: 'button', className: 'pa-dc-grant', textContent: grantLabel }) : null;
      actions.append(...[deny, grant, allow].filter(Boolean));
      box.append(heading, body, hint, actions);
      overlay.append(box);
      const finish = ({ answer: isAllowed, place }) => {
        clearTimeout(timer);
        overlay.remove();
        Object.assign(current, { id: null, finish: null });
        log({ title, detail, isAllowed, place });
        resolve(isAllowed);
      };
      Object.assign(current, { id, finish });
      const timer = setTimeout(() => finish({ answer: false, place: 'timeout' }), timeoutMs ?? DEFAULT_CONFIRM_MS);
      deny.addEventListener('click', () => finish({ answer: false, place: 'app' }));
      allow.addEventListener('click', () => finish({ answer: true, place: 'app' }));
      grant?.addEventListener('click', () => finish({ answer: 'session', place: 'app' }));
      document.body.append(overlay);
      // 視窗自己跳出來時不搶鍵盤焦點：使用者可能正在終端機打字，焦點被搶走打的字會消失，還可能一個 Enter 就按到「拒絕」。
      // 沒有任何東西有焦點（例如剛開程式）才預設停在「拒絕」
      if (!document.activeElement || document.activeElement === document.body) deny.focus();
    });

  const confirm = (request) => {
    const answer = queue.then(() => confirmOnce(request));
    queue = answer.then(
      () => undefined,
      () => undefined,
    );
    return answer;
  };

  const projects = () => (app().launchDirectories?.() ?? []).map(({ name, path }) => ({ name, path }));

  const nameAgent = ({ agentId, name }) => {
    app().setAgentName?.({ agentId, name });
    return true;
  };

  const currentId = () => current.id;
  window.__paDesktop = { confirm, answer, currentId, log, clearLog, entries, onChange, projects, nameAgent };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
