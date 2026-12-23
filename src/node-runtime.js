// 電腦上沒有 Node.js 時提示並提供安裝（Rust 在 src/node_runtime.rs）。
// 工坊自己不需要 Node；HTML 回答頁面與瀏覽器驗證工具是別人寫的 Node 程式，沒有 Node 就用不了。
// - 頁面載入時查一次：缺的話跳一次對話框（按「稍後」就記住，不再每次開都問；之後從設定面板裝）
// - 設定面板一列（settings-integration.js 呼叫 __paNode.settingsRow）：顯示有沒有、按了重查，缺就問要不要裝
// 沒有計時器：只在載入與使用者按下時查
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const DISMISSED_KEY = 'pixel-agents-app:node-notice-dismissed';
  const ROW_LABEL = 'Node.js';
  const NEEDS = 'HTML 回答頁面、瀏覽器驗證工具（chrome-devtools）要用 Node.js；工坊其他功能不受影響。';

  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);
  const isComplete = (status) => status.hasNode && status.hasNpx;
  const statusText = (status) => (isComplete(status) ? '已安裝' : status.hasNode ? '缺 npx' : '未安裝');
  const isDismissed = () => {
    try {
      return localStorage.getItem(DISMISSED_KEY) === '1';
    } catch {
      return false;
    }
  };
  const rememberDismissed = () => {
    try {
      localStorage.setItem(DISMISSED_KEY, '1');
    } catch {
      // 記不起來頂多下次再問一次
    }
  };

  const NEXT_STEP = {
    winget: ['已經開了一個安裝視窗，照畫面完成安裝。', '裝完後把工坊全部關掉再開一次，才找得到 Node.js。'],
    page: ['已經打開 Node.js 官網，下載 LTS 版安裝。', '裝完後把工坊全部關掉再開一次，才找得到 Node.js。'],
  };

  const install = async () => {
    try {
      const how = await invoke('node_runtime_install');
      await ui().notice({ title: '安裝 Node.js', lines: NEXT_STEP[how] ?? NEXT_STEP.page });
    } catch (error) {
      await ui().notice({ title: '沒辦法開始安裝', lines: [errorText(error)] });
    }
  };

  // 回傳使用者有沒有選擇安裝
  const offerInstall = async () => {
    const isOk = await ui().confirm({ title: '這台電腦沒有 Node.js', lines: [NEEDS, '要現在安裝嗎？'], okText: '安裝', cancelText: '稍後' });
    if (isOk) await install();
    return isOk;
  };

  const readStatus = () => invoke('node_runtime_status');

  const checkOnLoad = async () => {
    if (isDismissed()) return;
    const status = await readStatus().catch((error) => {
      console.warn('查不到有沒有 Node.js：', error);
      return undefined;
    });
    if (!status || isComplete(status)) return;
    // 問過一次就記住，不管選哪個：選了安裝也要重開才查得到，這段期間不要每次載入都再問
    rememberDismissed();
    await offerInstall();
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', checkOnLoad, { once: true });
  else checkOnLoad();

  // 設定面板的一列（樣式複製面板裡既有的列，同 update-check.js）
  const settingsRow = (template) => {
    const node = template.cloneNode(false);
    node.setAttribute('data-pa-node', 'true');
    node.title = NEEDS;
    node.append(Object.assign(document.createElement('span'), { textContent: ROW_LABEL }));
    const show = (status) => ui().setRowTail({ row: node, status: statusText(status) });
    const refresh = () => readStatus().then(show);
    refresh().catch((error) => console.warn('查不到有沒有 Node.js：', error));
    node.addEventListener('click', async () => {
      try {
        const status = await readStatus();
        show(status);
        if (!isComplete(status)) await offerInstall();
      } catch (error) {
        await ui().notice({ title: '查不到有沒有 Node.js', lines: [errorText(error)] });
      }
    });
    return node;
  };

  window.__paNode = { settingsRow };
})();
