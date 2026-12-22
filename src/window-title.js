// 視窗標題列顯示目前正在看的 agent：「pixel-agents-app — 工坊」。
// 標題列是系統畫的，網頁畫不進去，所以改的是視窗標題文字；工作列、Alt+Tab 看到的也是它，同時開好幾個視窗時比較分得出來。
// 名字跟頭像卡片下面的一樣（agent 的名字，沒取名就是資料夾名稱）；沒有在看哪個 agent 就只有原本的標題。
// 只有主視窗載入（工作區彈出視窗不載），不用在意別的視窗的標題。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const internals = window.__TAURI_INTERNALS__;
  const windowLabel = internals?.metadata?.currentWindow?.label;
  if (!internals || !windowLabel) return;

  const SEPARATOR = ' — ';
  // 切換 agent、改名都是頁面自己的狀態：交給 __paOnUiChange，畫面有變才對（最快每 CHECK_MS 一次）；沒訊號時每 IDLE_MS 保底一次
  const CHECK_MS = 500;
  const IDLE_MS = 5000;

  const app = () => window.__pixelAgentsApp;
  const state = { baseTitle: null, lastTitle: null, isRunning: false, isBroken: false };

  const nameOf = (agentId) => {
    if (agentId == null) return null;
    const folder = app().directoryOf?.(agentId);
    return app().agentNameOf?.(agentId) || (folder ? app().folderNameOf?.(folder) : null) || app().titleOf?.(agentId) || null;
  };

  // 純計算：原本的標題＋目前 agent 的名字 → 要顯示的標題
  // 提示（card-callout.js 的「誰在等你」）接在最後：滑到工作列圖示上看得到，不用點進去
  const titleOf = ({ baseTitle, name, tip }) => `${name ? `${name}${SEPARATOR}${baseTitle}` : baseTitle}${tip?.trim() ? ` · ${tip.trim()}` : ''}`;

  // 只在標題真的變了才問系統（畫面有變才看，絕大多數時候什麼都不做）
  const sync = async () => {
    if (state.isRunning || state.isBroken || !app()?.terminalState) return;
    state.isRunning = true;
    try {
      // 原本的標題（正式版「工坊」、開發版「工坊（開發版）」）第一次用到才問，之後都在它前面加名字
      state.baseTitle ??= await internals.invoke('plugin:window|title', { label: windowLabel });
      const next = titleOf({ baseTitle: state.baseTitle, name: nameOf(app().terminalState().shownAgentId), tip: window.__paAttentionTip ?? null });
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

  // 提示變了馬上寫（視窗看不到時 __paEvery 不跑，但工作列上正需要看到提示）
  window.__paWindowTitleSync = sync;
  window.__paOnUiChange({ task: sync, pollMs: CHECK_MS, idleMs: IDLE_MS });
})();
