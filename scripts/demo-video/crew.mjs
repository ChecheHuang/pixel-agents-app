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
