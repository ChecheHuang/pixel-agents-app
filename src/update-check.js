// 檢查有沒有新版（Rust 在 src/update_check.rs，問 GitHub 最新 Release）：
// - 設定面板一列「檢查更新…」（settings-integration.js 呼叫 __paUpdate.settingsRow）：馬上查；有新版問要不要開下載頁
// - 自動查：排程在 Rust（update_watch）：啟動後稍等一下查一次，之後每 24 小時一次；同一個新版只跳一次提示（Rust 記在檔案）。
//   有要提示的新版 Rust 才通知（__paUpdateChanged），這裡來拿並跳對話框；頁面載入時也拿一次，當下沒在聽也不會漏
// - Windows 免安裝版與 Mac 可以一鍵更新（canInstall，Rust 在 src/self_update.rs）：下載、驗證、換檔，再問要不要現在重開；其他版本開下載頁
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

  // isOffering：新版的對話框（或下載）正在進行。對話框一次只能開一個，後來的會把前面的關掉，所以同時只走一次
  const state = { isChecking: false, isOffering: false };

  // 下載要一陣子：畫面下方中間掛一條狀態，不擋住操作
  const showProgress = (text) => {
    const pill = Object.assign(document.createElement('div'), { textContent: text });
    pill.setAttribute('role', 'status');
    pill.style.cssText =
      'position:fixed;left:50%;bottom:16px;transform:translateX(-50%);z-index:1000;padding:8px 14px;font:13px var(--pa-font,system-ui,sans-serif);color:var(--color-text,#ffffffe6);background:var(--color-bg,#1e1e2e);border:2px solid var(--color-accent-bright,#746fff);pointer-events:none;';
    document.body.append(pill);
    return () => pill.remove();
  };

  const openPage = () => invoke('open_update_page').catch((error) => ui().notice({ title: '打不開下載頁', lines: [errorText(error)] }));

  // 換好檔案後問要不要現在重開；不重開的話，下次打開就是新版
  const offerRestart = async ({ version, canRestart }) => {
    if (!canRestart) return ui().notice({ title: `已更新到 ${version}`, lines: ['還有別的工坊視窗開著：全部關掉再打開，就是新版。'] });
    const running = window.__pixelAgentsApp?.terminalState?.().agentIds.length ?? 0;
    const isOk = await ui().confirm({
      title: `已更新到 ${version}，現在重開？`,
      lines: [
        ...(running > 0 ? [`有 ${running} 個 agent 或終端機開著，重開會結束它們；重開後會問要不要接回剛才的對話。`] : []),
        '選「稍後」也可以，下次打開工坊就是新版。',
      ],
      okText: '現在重開',
      cancelText: '稍後',
    });
    if (isOk) await invoke('update_restart').catch((error) => ui().notice({ title: '沒辦法自動重開', lines: [errorText(error), '自己關掉再打開就是新版。'] }));
  };

  const install = async (latest) => {
    const hideProgress = showProgress(`正在下載工坊 ${latest}…`);
    const result = await invoke('update_install').catch((error) => ({ error: errorText(error) }));
    hideProgress();
    if (!result.error) return offerRestart(result);
    const isOk = await ui().confirm({ title: '沒有更新成功', lines: [result.error, '現在的版本照常可以用。要改到下載頁自己下載嗎？'], okText: '前往下載', cancelText: '關閉' });
    if (isOk) await openPage();
  };

  // 有新版：能一鍵更新的問要不要更新，其他的問要不要開下載頁
  const offerDownload = async (offer) => {
    if (state.isOffering) return;
    state.isOffering = true;
    try {
      await askAndUpdate(offer);
    } finally {
      state.isOffering = false;
    }
  };
  const askAndUpdate = async ({ latest, current, canInstall }) => {
    if (canInstall) {
      const isOk = await ui().confirm({
        title: `有新版 ${latest}`,
        lines: [`你現在用的是 ${current}。更新會在背景下載，換好後再問你要不要重開，不會打斷正在做的事。`],
        okText: '更新',
        cancelText: '稍後',
      });
      return isOk ? install(latest) : undefined;
    }
    const isOk = await ui().confirm({
      title: `有新版 ${latest}`,
      lines: [`你現在用的是 ${current}。要打開下載頁嗎？`, '下載新版後，關掉工坊再換成新檔（裡面開著的對話之後可以從「以前的對話」接回）。'],
      okText: '前往下載',
      cancelText: '稍後',
    });
    if (isOk) await openPage();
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
