// 開／關示範 agent、對它們說話（錄影前的準備，不入鏡）
import { sleep } from './lib.mjs';
const idOf = (page, name) => page.run(`window.__pixelAgents.getState().agentIds.find((id) => window.__pixelAgentsApp.directoryNameOf(id) === '${name}') ?? null`);
export const closeAll = async (page) => {
  await page.run(`window.__pixelAgents.getState().agentIds.forEach((id) => window.__pixelAgents.getActions().closeAgent(id))`);
  await sleep(1500);
};
export const screenOf = (page, id) => page.run(`(() => { const b = window.__pixelAgents.getTerminal(${id})?.buffer.active; if (!b) return ''; return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').filter(Boolean).join(String.fromCharCode(10)); })()`);
export const launch = async (page, name) => {
  await page.run(`window.__pixelAgentsApp.launchClaude({ directory: window.__pixelAgents.getState().directories.find((d) => d.name === '${name}'), name: '${name}' })`);
  for (let i = 0; i < 60; i++) { const id = await idOf(page, name); if (id != null && (await screenOf(page, id)).includes('❯')) return id; await sleep(500); }
  throw new Error(`${name} 沒開起來`);
};
export const show = (page, id) => page.run(`window.__pixelAgentsApp.activateAgent ? window.__pixelAgentsApp.activateAgent(${id}) : window.__pixelAgents.getActions().selectAgent(${id})`);
export const enter = async (page) => { for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' ? { text: '\r' } : {}) }); };
// 不必先切到那個終端機：直接從它的 xterm 送
export const tell = async (page, id, text) => {
  await page.run(`window.__pixelAgents.getTerminal(${id}).paste(${JSON.stringify(text)})`);
  await sleep(500);
  await page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
  await sleep(300);
};
// 中鍵拖曳平移辦公室
export const pan = async (page, { dx, dy }) => {
  const from = { x: 850, y: 800 };
  await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...from, button: 'middle', buttons: 4, clickCount: 1 });
  for (let i = 1; i <= 8; i++) { await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: from.x + (dx * i) / 8, y: from.y + (dy * i) / 8, button: 'middle', buttons: 4 }); await sleep(30); }
  await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: from.x + dx, y: from.y + dy, button: 'middle', clickCount: 1 });
};
// 畫面靜止時截圖會一直等下一格：先放一個小點逼它重畫
export const shoot = async (page, file) => {
  const { writeFileSync } = await import('node:fs');
  await page.run(`(() => { const d = document.createElement('i'); d.style.cssText = 'position:fixed;left:0;top:0;width:2px;height:2px;background:#123;z-index:9'; document.body.append(d); let n = 0; const t = setInterval(() => { d.style.opacity = n++ % 2 ? 1 : 0.5; if (n > 60) { clearInterval(t); d.remove(); } }, 50); })()`);
  const r = await page.send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(file, Buffer.from(r.result.data, 'base64'));
};
// 找畫面上看得到、文字符合的按鈕或選單項目（給 s.click 用的運算式）
export const button = (text, scope = 'document') => `[...${scope}.querySelectorAll('button,[role=menuitem],[role=button]')].filter((b) => b.getBoundingClientRect().width && b.textContent.includes('${text}')).at(-1)`;
export const titled = (title) => `[...document.querySelectorAll('button')].find((b) => (b.ariaLabel || b.title) === '${title}' && b.getBoundingClientRect().width)`;
export const card = (id) => `[...document.querySelectorAll('[data-pa-agent-id="${id}"]')].find((el) => el.querySelector('canvas') && el.getBoundingClientRect().width)`;
export const callout = (id, kind) => `[...document.querySelectorAll('.pa-callout')].find((b) => b.dataset.agentId === '${id}' && b.dataset.kind === '${kind}' && b.getBoundingClientRect().width)`;
export const listFolder = (page, { path, name }) => page.run(`window.__paEnsureDirectoryListed({ path: ${JSON.stringify(path)}, name: '${name}' }).then(() => 1)`);
export const rename = (page, { id, name }) => page.run(`window.__paDesktop.nameAgent({ agentId: ${id}, name: '${name}' })`);
// 這個 agent 做完幾輪了：Claude 每輪結束會印「… for 12s · done」（執行中的「thought for 1s」不算）
export const waitTurn = async (page, id, { turns = 1, ms = 180000 } = {}) => {
  const end = Date.now() + ms;
  while (((await screenOf(page, id)).match(/ for (\d+m )?\d+s · done/g) ?? []).length < turns) {
    if (Date.now() > end) throw new Error('等不到它做完');
    await sleep(300);
  }
};
// 回到辦公室：先選別的 agent（正在看的那個不會跳提示），關掉終端機與對話欄，放大並擺正
export const showOffice = async (page, { selected, x = 0, y = -130 }) => {
  if (selected != null) {
    await page.run(`window.__pixelAgents.getActions().selectAgent(${selected})`);
    await sleep(900);
  }
  await page.run(`${titled('隱藏終端機')}?.click()`);
  await sleep(500);
  await page.run(`${titled('隱藏對話')}?.click()`);
  await sleep(1300);
  for (let i = 0; i < 3 && (await page.run(`window.__pixelAgents.getOffice().zoom`)) < 4; i++) {
    await page.run(`${titled('放大（Ctrl+滾輪）')}?.click()`);
    await sleep(700);
  }
  const view = await page.run(`(() => { const o = window.__pixelAgents.getOffice(); return { x: o.pan.x, y: o.pan.y }; })()`);
  await pan(page, { dx: x - view.x, dy: y - view.y });
  await sleep(600);
};
