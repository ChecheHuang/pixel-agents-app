// 用法：node mcp.js <工具名> '<JSON 參數>'（路徑用正斜線）；NOAUTO=1 不自動按允許；PA_MCP_EXE 可指定其他執行檔
// 工具會跳確認視窗時，同時用 CDP 在開發版裡按「允許」（只在這支開發版做，且只在使用者要求自動驗收時）
const { spawn } = require('child_process');
const EXE = process.env.PA_MCP_EXE ?? require('path').resolve(__dirname, '../../../../target/debug/pixel-agents-mcp.exe');
const [, , tool, argJson] = process.argv;
const CDP = async (expression) => {
  const page = (await (await fetch(`http://127.0.0.1:${process.env.PA_CDP_PORT ?? 9333}/json`)).json()).find((t) => t.type === 'page' && t.url.includes(`127.0.0.1:${process.env.PIXEL_AGENTS_APP_PORT ?? 3100}`));
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve) => { ws.onopen = resolve; });
  const result = await new Promise((resolve) => { ws.onmessage = (e) => resolve(JSON.parse(e.data)); ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true } })); });
  ws.close();
  return result.result?.result?.value;
};
const child = spawn(EXE, [], { stdio: ['pipe', 'pipe', 'inherit'] });
let buffer = ''; const waiting = new Map(); let id = 0;
child.stdout.on('data', (chunk) => { buffer += chunk; let at; while ((at = buffer.indexOf('\n')) >= 0) { const line = buffer.slice(0, at); buffer = buffer.slice(at + 1); if (!line.trim()) continue; const m = JSON.parse(line); waiting.get(m.id)?.(m); } });
const rpc = (method, params) => new Promise((resolve) => { const n = ++id; waiting.set(n, resolve); child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
(async () => {
  await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'self-verify', version: '1' } });
  child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n');
  const call = rpc('tools/call', { name: tool, arguments: argJson ? JSON.parse(argJson) : {} });
  // 每 0.5 秒看有沒有確認視窗，有就按允許
  const timer = process.env.NOAUTO ? null : setInterval(async () => {
    const pending = await CDP('window.__paDesktop?.currentId?.() ?? null').catch(() => null);
    if (pending != null) { await CDP(`window.__paDesktop.answer({ id: ${pending}, isAllowed: true })`); console.error('[自動按允許] 確認 id', pending); }
  }, 500);
  const result = await call;
  if (timer) clearInterval(timer);
  console.log(result.result?.content?.map((c) => c.text).join('\n') ?? JSON.stringify(result));
  console.log('isError =', result.result?.isError);
  child.kill(); process.exit(0);
})();
