// perf-snapshot.ps1 在開發版的頁面裡執行（經 CDP）：開一個不跑 Claude 的終端機，讓它每 30 毫秒印一列，
// 回報有沒有真的在輸出、頁面是不是看得到（看不到時畫面不會重畫，量到的數字不能用）。
// __DIR__ 由 perf-snapshot.ps1 換成暫存資料夾。這個檔案裡不要用雙引號：整段是當成一個命令列參數傳給 node 的。
(async () => {
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const LAUNCH_TIMEOUT_MS = 30000;
  const api = window.__pixelAgents;
  const before = new Set(api.getState().agentIds);
  await window.__pixelAgentsApp.launchSpecial({ name: `量測`, directory: { name: `perf`, path: `__DIR__` } });
  const deadline = Date.now() + LAUNCH_TIMEOUT_MS;
  const launched = () => api.getState().agentIds.find((id) => !before.has(id));
  while (launched() === undefined && Date.now() < deadline) await wait(500);
  const agentId = launched();
  if (agentId === undefined) return { error: `終端機沒有開起來` };
  api.getActions().selectAgent(agentId);
  await wait(4000);
  const terminal = api.getTerminal(agentId);
  if (!terminal) return { error: `拿不到終端機` };
  terminal.input(`node -e 'setInterval(()=>console.log(Date.now(),String(Math.random()).repeat(3)),30)'\r`, true);
  await wait(3000);
  const row = () => terminal.buffer.active.baseY + terminal.buffer.active.cursorY;
  const first = row();
  await wait(1000);
  return { agentId, isStreaming: row() !== first, visibility: document.visibilityState };
})()
