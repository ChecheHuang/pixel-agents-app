// 檢查有沒有新版（Rust 在 src/update_check.rs，問 GitHub 最新 Release）：
// - 設定面板一列「檢查更新…」（settings-integration.js 呼叫 __paUpdate.settingsRow）：馬上查；有新版問要不要開下載頁
// - 自動查：啟動後稍等一下查一次，之後每 24 小時一次（視窗看不到時不查）；同一個新版只跳一次提示（記在 localStorage）
// - 只通知並開 Release 頁，不自己下載或換檔
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const STARTUP_DELAY_MS = 20_000;
  const TICK_MS = 60 * 60 * 1000;
  const CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000;
  const CHECK_LABEL = '檢查更新…';
  const RESULT_SHOW_MS = 3000;
  const NOTIFIED_KEY = 'pixel-agents-app:update-notified';

  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);
  const read = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const write = ({ key, value }) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      // 存不了就下次再提示一次，不影響功能
    }
  };

  const state = { isChecking: false, lastCheckedAt: 0 };

  // 有新版就問要不要開下載頁；回傳使用者有沒有同意
  const offerDownload = async ({ latest, current }) => {
    const isOk = await ui().confirm({
      title: `有新版 ${latest}`,
      lines: [`你現在用的是 ${current}。要打開下載頁嗎？`, '下載新版後，關掉工坊再換成新檔（裡面開著的對話之後可以從「以前的對話」接回）。'],
      okText: '前往下載',
      cancelText: '稍後',
    });
    if (isOk) await invoke('open_update_page').catch((error) => ui().notice({ title: '打不開下載頁', lines: [errorText(error)] }));
  };

  // 自動檢查：沒網路、GitHub 沒回都安靜略過；同一個版本只提示一次
  const autoCheck = async () => {
    if (state.isChecking || Date.now() - state.lastCheckedAt < CHECK_INTERVAL_MS) return;
    state.isChecking = true;
    try {
      const result = await invoke('check_update');
      state.lastCheckedAt = Date.now();
      if (!result.isNewer || read(NOTIFIED_KEY) === result.latest) return;
      write({ key: NOTIFIED_KEY, value: result.latest });
      await offerDownload(result);
    } catch (error) {
      console.warn('檢查新版失敗：', error);
    } finally {
      state.isChecking = false;
    }
  };

  // 已經是最新版不跳對話框：只把設定面板那一列的字暫時換成結果，讓人知道有查過
  const checkNow = async (label) => {
    if (state.isChecking) return;
    state.isChecking = true;
    try {
      const result = await invoke('check_update');
      state.lastCheckedAt = Date.now();
      if (result.isNewer) await offerDownload(result);
      else if (label) {
        label.textContent = `已是最新版（${result.current}）`;
        setTimeout(() => (label.textContent = CHECK_LABEL), RESULT_SHOW_MS);
      }
    } catch (error) {
      await ui().notice({ title: '查不到新版', lines: [errorText(error)] });
    } finally {
      state.isChecking = false;
    }
  };

  // 週期性工作用 __paEvery（視窗看不到時不跑）；每小時看一眼，距離上次超過 24 小時才真的查
  setTimeout(autoCheck, STARTUP_DELAY_MS);
  window.__paEvery(autoCheck, TICK_MS);
  // 辦公室右下角的「v1.x」是 pixel-agents 的版本，常被當成工坊的版本：滑過去說清楚。徽章是 React 畫的、可能重畫，隔一陣子補一次（值一樣就不寫）
  const VERSION_BADGE_MS = 10_000;
  const labelVersionBadge = () => {
    const badge = [...document.querySelectorAll('.sr-only')].find((node) => /^v\d+(\.\d+)*$/.test(node.textContent.trim()))?.closest('div');
    const title = `這是 pixel-agents（辦公室畫面）的版本 ${badge?.textContent.trim() ?? ''}；工坊本身是 ${window.__PA_APP_VERSION ?? '?'}（設定 → 工具與整合 → 檢查更新）`;
    if (badge && badge.title !== title) badge.title = title;
  };
  window.__paEvery(labelVersionBadge, VERSION_BADGE_MS);

  // 設定面板的一列（樣式複製面板裡既有的列，同 lan.js）
  const settingsRow = (template) => {
    const node = template.cloneNode(false);
    node.setAttribute('data-pa-update', 'true');
    node.title = '到 GitHub 看有沒有新版';
    const label = Object.assign(document.createElement('span'), { textContent: CHECK_LABEL });
    node.append(label);
    if (window.__PA_APP_VERSION) ui().setRowTail({ row: node, status: `目前 ${window.__PA_APP_VERSION}` });
    node.addEventListener('click', () => checkNow(label));
    return node;
  };

  window.__paUpdate = { settingsRow, checkNow };
})();
