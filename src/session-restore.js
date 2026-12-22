// 重開工坊時接回上次開著的對話：工坊裡開的 agent 跟著工坊一起結束，重開後原本要自己去「以前的對話」一個一個接回。
// - 平常每幾秒記一次「現在開著哪些對話、正在看哪一個」（只在有變時才寫 localStorage；外部 agent 不記，它們不會跟著工坊結束）
// - 重開時有記錄就跳一個勾選清單，預設全勾；接回用 pixel-agents 的「繼續對話」（chat-tools.js 的 __paResumeConversation），
//   一個一個接，上次正在看的那個最後接，接完畫面就停在它
// - 問完（接回或不用）才開始記新的狀態，不然一啟動就會被「現在什麼都沒開」蓋掉
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const STORAGE_KEY = 'pixel-agents-app:open-sessions';
  const RECORD_MS = 3000;
  const READY_POLL_MS = 1000;
  const READY_MAX_TRIES = 90;
  // 一個一個接：同時起一堆 Claude 程序會讓電腦卡一下
  const RESUME_GAP_MS = 1500;

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // ---- 純計算 ----
  // 還沒開著的才要接；上次正在看的排最後（最後接的會停在畫面上）
  const sessionsToOffer = ({ saved, openSessionIds }) => {
    const pending = saved.sessions.filter(({ sessionId }) => !openSessionIds.has(sessionId));
    return [...pending.filter(({ sessionId }) => sessionId !== saved.shownSessionId), ...pending.filter(({ sessionId }) => sessionId === saved.shownSessionId)];
  };
  const isSavedShape = (data) => Array.isArray(data?.sessions) && data.sessions.every((session) => typeof session?.sessionId === 'string' && typeof session?.directory === 'string');

  // ---- 讀寫記錄 ----
  const readSaved = () => {
    try {
      const data = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
      return isSavedShape(data) ? data : null;
    } catch {
      return null;
    }
  };
  // 辦公室畫面還沒畫出來時讀不到 agent，回 null（不要當成「什麼都沒開」寫進去）
  const currentSnapshot = () => {
    if (!app()?.officeView?.() || !app().agentSummaries) return null;
    const sessions = app()
      .agentSummaries()
      .filter(({ isExternal }) => !isExternal)
      .map(({ agentId, name }) => ({
        sessionId: app().sessionOf?.(agentId) ?? null,
        directory: app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId) ?? null,
        name: name ?? '',
      }))
      .filter(({ sessionId, directory }) => sessionId && directory);
    const shownAgentId = app().terminalState().shownAgentId;
    return { sessions, shownSessionId: shownAgentId == null ? null : (app().sessionOf?.(shownAgentId) ?? null) };
  };
  const recorder = { lastKey: null };
  const record = () => {
    const snapshot = currentSnapshot();
    if (!snapshot) return;
    const key = JSON.stringify(snapshot);
    if (key === recorder.lastKey) return;
    recorder.lastKey = key;
    try {
      localStorage.setItem(STORAGE_KEY, key);
    } catch {
      // 存不了就這次沒得接回，不影響其他功能
    }
  };
  // 視窗看不到時也要記（使用者可能在背景開了新的對話，然後直接關掉工坊），所以用 setInterval；只讀幾個 props，很輕
  const beginRecording = () => {
    record();
    setInterval(record, RECORD_MS);
  };

  // ---- 重開時問要不要接回 ----
  const isReady = () => Boolean(app()?.officeView?.() && app().agentSummaries && window.__paResumeConversation && window.__paUi?.chooseMany && app().launchDirectories?.().length);
  const waitUntilReady = async (tries = 0) => {
    if (isReady()) return true;
    if (tries >= READY_MAX_TRIES) return false;
    await sleep(READY_POLL_MS);
    return waitUntilReady(tries + 1);
  };
  const folderLabelOf = (directory) => app().directoryLabelOf?.(directory) ?? app().folderNameOf?.(directory) ?? directory;
  const resumeAll = (sessions) =>
    sessions.reduce(async (pending, { sessionId, directory, name }, index) => {
      const failures = await pending;
      if (index > 0) await sleep(RESUME_GAP_MS);
      try {
        window.__paResumeConversation({ sessionId, directory });
        return failures;
      } catch (error) {
        return [...failures, `${name || sessionId}：${String(error?.message ?? error)}`];
      }
    }, Promise.resolve([]));
  const offerRestore = async (saved) => {
    if (!(await waitUntilReady())) return;
    const openSessionIds = new Set((currentSnapshot()?.sessions ?? []).map(({ sessionId }) => sessionId));
    const offered = sessionsToOffer({ saved, openSessionIds });
    if (!offered.length) return;
    const chosen = await ui().chooseMany({
      title: '要接回上次開著的對話嗎？',
      lines: ['上次關掉工坊時，這些對話還開著。勾選要接回的（之後也能從「以前的對話」接回）：'],
      options: offered.map(({ name, directory, sessionId }) => ({ text: `${name || '（沒有名字）'}　·　${folderLabelOf(directory)}${sessionId === saved.shownSessionId ? '　（上次正在看）' : ''}`, isChecked: true })),
      okText: '接回',
      cancelText: '都不用',
    });
    if (!chosen?.length) return;
    const failures = await resumeAll(chosen.map((index) => offered[index]));
    if (failures.length) await ui().notice({ title: '有幾段對話接不回來', lines: [...failures, '可以從「以前的對話」再試一次。'] });
  };

  const start = async () => {
    const saved = readSaved();
    try {
      if (saved?.sessions.length) await offerRestore(saved);
    } catch (error) {
      // 接回失敗不能擋住之後的記錄，但要讓人知道
      ui()?.notice({ title: '接回上次的對話失敗', lines: [String(error?.message ?? error), '可以從「以前的對話」自己接回。'] });
    }
    beginRecording();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
