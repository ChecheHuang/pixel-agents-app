// agent 從「沒在等」變成「在等你」（問問題、等權限核准）時發系統通知，並讓工作列／Dock 圖示提醒：
// - 同一次等待只通知一次；視窗在前景、而且正在看那個 agent 的終端機時不通知
// - 點通知切到該 agent：Windows 由 Rust 端收到點擊後呼叫 activateAgent；
//   macOS 收不到點擊，改成視窗取得焦點時切到最近一則通知的 agent（點通知會啟用 app，所以等於點通知）
// 啟動時已經在等的 agent 只記下來不通知，避免重開程式就被舊的等待洗版
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const POLL_MS = 1000;
  // 偵測偶爾會有一兩個 frame 讀不到（切頁、React 重畫），離開等待狀態超過這段時間才當作「這次等待結束」
  const GRACE_MS = 3000;
  // macOS 備援：超過這段時間才回到視窗，就不再自動切換，避免多久以前的通知把人拉走
  const PENDING_TTL_MS = 5 * 60 * 1000;
  const NAME_MAX_LENGTH = 30;

  const TITLE_SUFFIX = { question: '在問你問題', permission: '在等你核准權限' };
  const BODY_TEXT = { question: '回到小黑工作室回答它', permission: '回到小黑工作室核准或拒絕' };

  const app = () => window.__pixelAgentsApp;
  const invoke = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);

  // 還在等的 agent → 最後一次看到的時間；超過 GRACE_MS 沒看到才移除
  const lastSeenAt = new Map();
  // macOS 備援用：最近一則通知 { agentId, at }；只有原生端回報「不支援點擊」時才會設
  const pending = { value: null };
  const isFirstScan = { value: true };

  const isWatching = (agentId) =>
    document.hasFocus() && !document.hidden && app().terminalState().shownAgentId === agentId;

  const shortName = (name) => (name.length > NAME_MAX_LENGTH ? `${name.slice(0, NAME_MAX_LENGTH)}…` : name);

  // 切到某個 agent：卡片的單擊只選取、第二下才進終端機（agent-status.js），所以小程式自己開的 agent 連點兩下；
  // 外部開的 agent 沒有終端機，單擊選取並讓鏡頭跟著它就好。直接送 click 事件，走跟使用者點擊同一條路
  const activate = (agentId) => {
    const card = app().cardOf(agentId)?.firstElementChild;
    if (!card) return;
    const hasTerminal = app().terminalState().agentIds.includes(agentId);
    const clicksOf = (detail) => new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, detail });
    card.dispatchEvent(clicksOf(1));
    if (hasTerminal) card.dispatchEvent(clicksOf(2));
  };

  const notify = async ({ agentId, kind, name }) => {
    try {
      const isClickHandledNatively = await invoke('notify_agent', {
        agentId,
        title: `${shortName(name)}${TITLE_SUFFIX[kind]}`,
        body: BODY_TEXT[kind],
      });
      pending.value = isClickHandledNatively ? null : { agentId, at: Date.now() };
    } catch (error) {
      // 通知權限被關、系統不支援等：要看得出來，不吞掉
      console.error('[pixel-agents-app] 系統通知失敗：', error);
    }
  };

  const scan = () => {
    const now = Date.now();
    const waiting = app().waitingAgents();
    const isNew = ({ agentId }) => !lastSeenAt.has(agentId);
    const added = isFirstScan.value ? [] : waiting.filter(isNew);
    const fresh = added.filter(({ agentId }) => !isWatching(agentId));
    isFirstScan.value = false;
    // 手機通知自己判斷人在不在電腦前（Rust 看鍵盤滑鼠），不看這裡「有沒有在看這個 agent」
    added.forEach((entry) => window.__paPhonePush?.waiting(entry));
    waiting.forEach(({ agentId }) => lastSeenAt.set(agentId, now));
    [...lastSeenAt].filter(([, seenAt]) => now - seenAt > GRACE_MS).forEach(([agentId]) => lastSeenAt.delete(agentId));
    fresh.forEach(notify);
  };

  const onFocus = () => {
    const target = pending.value;
    pending.value = null;
    if (!target || Date.now() - target.at > PENDING_TTL_MS) return;
    // 在等的狀態已經解除（使用者在別處回答了）就不必切過去
    if (!app().waitingAgents().some(({ agentId }) => agentId === target.agentId)) return;
    activate(target.agentId);
  };

  const start = () => {
    app().activateAgent = activate;
    window.addEventListener('focus', onFocus);
    setInterval(scan, POLL_MS);
  };

  // agent-status.js 在後面才掛 waitingAgents，等到它出現再開始，不然 scan 會讀到 undefined
  const startWhenReady = () => {
    if (typeof app()?.waitingAgents === 'function') return start();
    setTimeout(startWhenReady, POLL_MS);
  };

  if (document.body) startWhenReady();
  else document.addEventListener('DOMContentLoaded', startWhenReady, { once: true });
})();
