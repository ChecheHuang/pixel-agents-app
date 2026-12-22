// 檢查有沒有新版（Rust 在 src/update_check.rs，問 GitHub 最新 Release）：
// - 設定面板一列「檢查更新…」（settings-integration.js 呼叫 __paUpdate.settingsRow）：馬上查；有新版問要不要開下載頁
// - 自動查：排程在 Rust（update_watch）：啟動後稍等一下查一次，之後每 24 小時一次；同一個新版只跳一次提示（Rust 記在檔案）。
//   有要提示的新版 Rust 才通知（__paUpdateChanged），這裡來拿並跳對話框；頁面載入時也拿一次，當下沒在聽也不會漏
// - 只通知並開 Release 頁，不自己下載或換檔
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const CHECK_LABEL = '檢查更新…';
  const RESULT_SHOW_MS = 3000;
  // 舊版在頁面記的「提示過的版本」：交給 Rust 接手後清掉
  const LEGACY_NOTIFIED_KEY = 'pixel-agents-app:update-notified';

  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);
  const read = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const remove = (key) => {
    try {
      localStorage.removeItem(key);
    } catch {
      // 清不掉也沒關係：Rust 已經有自己的紀錄就不再看它
    }
  };

  const state = { isChecking: false };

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

  // 自動檢查的結果：Rust 查到還沒提示過的新版才會交出來（拿走就算提示過，所以不會重複跳）
  const takeOffer = async () => {
    const offer = await invoke('update_watch', { legacyNotified: read(LEGACY_NOTIFIED_KEY) }).catch((error) => {
      console.warn('檢查新版失敗：', error);
      return undefined;
    });
    if (offer === undefined) return;
    remove(LEGACY_NOTIFIED_KEY);
    if (offer) await offerDownload(offer);
  };

  // 已經是最新版不跳對話框：只把設定面板那一列的字暫時換成結果，讓人知道有查過
  const checkNow = async (label) => {
    if (state.isChecking) return;
    state.isChecking = true;
    try {
      const result = await invoke('check_update');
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

  window.__paUpdateChanged = takeOffer;
  // 頁面載入時拿一次（上次頁面沒在聽時查到的）；對話框要等 __paUi（ui-kit.js）載入，所以等 DOM 好了再拿
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', takeOffer, { once: true });
  else takeOffer();
  // 辦公室右下角的「v1.x」是 pixel-agents 的版本，常被當成工坊的版本：滑過去說清楚。
  // 徽章是 React 畫的、可能重畫：畫面有元素增減時（__paOnDomChange）補；上次補的那個還在而且字一樣就什麼都不查
  const versionBadge = { node: null };
  const labelVersionBadge = () => {
    const isLabeled = versionBadge.node?.isConnected && versionBadge.node.title.includes(versionBadge.node.textContent.trim());
    if (isLabeled) return;
    const badge = [...document.querySelectorAll('.sr-only')].find((node) => /^v\d+(\.\d+)*$/.test(node.textContent.trim()))?.closest('div');
    if (!badge) return;
    const title = `這是 pixel-agents（辦公室畫面）的版本 ${badge.textContent.trim()}；工坊本身是 ${window.__PA_APP_VERSION ?? '?'}（設定 → 工具與整合 → 檢查更新）`;
    if (badge.title !== title) badge.title = title;
    versionBadge.node = badge;
  };
  window.__paOnDomChange(labelVersionBadge);
  labelVersionBadge();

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
