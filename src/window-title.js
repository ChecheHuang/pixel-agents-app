// 視窗標題列顯示目前正在看的 agent：「pixel-agents-app — 小黑工作室」。
// 標題列是系統畫的，網頁畫不進去，所以改的是視窗標題文字；工作列、Alt+Tab 看到的也是它，同時開好幾個視窗時比較分得出來。
// 名字跟頭像卡片下面的一樣（agent 的名字，沒取名就是資料夾名稱）；沒有在看哪個 agent 就只有原本的標題。
// 只有主視窗載入（工作區彈出視窗不載），不用在意別的視窗的標題。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const internals = window.__TAURI_INTERNALS__;
  const windowLabel = internals?.metadata?.currentWindow?.label;
  if (!internals || !windowLabel) return;

  const SEPARATOR = ' — ';
  const CHECK_MS = 500;

  const app = () => window.__pixelAgentsApp;
  const state = { baseTitle: null, lastTitle: null, isRunning: false, isBroken: false };

  const nameOf = (agentId) => {
    if (agentId == null) return null;
    const folder = app().directoryOf?.(agentId);
    return app().agentNameOf?.(agentId) || (folder ? app().folderNameOf?.(folder) : null) || app().titleOf?.(agentId) || null;
  };

  // 純計算：原本的標題＋目前 agent 的名字 → 要顯示的標題
  const titleOf = ({ baseTitle, name }) => (name ? `${name}${SEPARATOR}${baseTitle}` : baseTitle);

  // 只在標題真的變了才問系統（每半秒看一次，絕大多數時候什麼都不做）
  const sync = async () => {
    if (state.isRunning || state.isBroken || !app()?.terminalState) return;
    state.isRunning = true;
    try {
      // 原本的標題（正式版「小黑工作室」、開發版「小黑工作室（開發版）」）第一次用到才問，之後都在它前面加名字
      state.baseTitle ??= await internals.invoke('plugin:window|title', { label: windowLabel });
      const next = titleOf({ baseTitle: state.baseTitle, name: nameOf(app().terminalState().shownAgentId) });
      if (next === state.lastTitle) return;
      await internals.invoke('plugin:window|set_title', { label: windowLabel, value: next });
      state.lastTitle = next;
    } catch (error) {
      // 沒有權限或視窗已關：記一次就停，不要每半秒重試、洗版
      state.isBroken = true;
      console.warn('設定視窗標題失敗', error);
    } finally {
      state.isRunning = false;
    }
  };

  window.__paEvery(sync, CHECK_MS);
})();
