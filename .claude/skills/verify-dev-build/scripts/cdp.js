// 用法：node cdp.js eval "<表達式>" ｜ node cdp.js shot <輸出.png>
const [, , cmd, arg] = process.argv;
const main = async () => {
  const targets = await (await fetch(`http://127.0.0.1:${process.env.PA_CDP_PORT ?? 9333}/json`)).json();
  const page = targets.find((t) => t.type === 'page' && t.url.includes(`127.0.0.1:${process.env.PIXEL_AGENTS_APP_PORT ?? 3199}`));
  if (!page) throw new Error('找不到主頁面');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  let id = 0; const waiting = new Map();
  ws.onmessage = (event) => { const message = JSON.parse(event.data); waiting.get(message.id)?.(message); };
  const send = (method, params = {}) => new Promise((resolve) => { const n = ++id; waiting.set(n, resolve); ws.send(JSON.stringify({ id: n, method, params })); });
  if (cmd === 'eval') {
    const result = await send('Runtime.evaluate', { expression: arg, awaitPromise: true, returnByValue: true });
    console.log(JSON.stringify(result.result?.result?.value ?? result.result?.exceptionDetails ?? result.result, null, 2));
  } else if (cmd === 'shot') {
    const result = await send('Page.captureScreenshot', { format: 'png' });
    require('fs').writeFileSync(arg, Buffer.from(result.result.data, 'base64'));
    console.log('已存', arg);
  }
  ws.close();
};
main().catch((error) => { console.error(String(error)); process.exit(1); });
