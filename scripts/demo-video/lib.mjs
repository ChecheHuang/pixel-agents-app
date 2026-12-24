// 錄示範影片的共用工具：連上示範工坊（CDP）、畫游標、錄畫面、記下鏡頭／字幕／快轉的時間點
import { execFileSync } from 'node:child_process';
import { writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const CDP_PORT = 9333;

export const targets = async () => (await fetch(`http://127.0.0.1:${CDP_PORT}/json`)).json();
export const connect = async (matches) => {
  const target = (await targets()).find(matches);
  if (!target) throw new Error('找不到頁面');
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const waiting = new Map();
  let id = 0;
  const connection = { onFrame: null };
  socket.onmessage = (event) => { const message = JSON.parse(event.data); if (message.method === 'Page.screencastFrame') connection.onFrame?.(message.params); waiting.get(message.id)?.(message); waiting.delete(message.id); };
  const send = (method, params = {}) => new Promise((resolve) => { const n = ++id; waiting.set(n, resolve); socket.send(JSON.stringify({ id: n, method, params })); });
  const run = async (expression) => {
    const { result } = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (result?.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result?.result?.value;
  };
  return Object.assign(connection, { send, run, close: () => socket.close() });
};
export const office = () => connect((t) => t.type === 'page' && t.url.includes('127.0.0.1:3199'));

const CURSOR = `(() => {
  document.getElementById('demo-cursor')?.remove();
  const el = document.createElement('div'); el.id = 'demo-cursor';
  el.style.cssText = 'position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;width:30px;height:30px;transform:translate(800px,620px)';
  el.innerHTML = '<svg width="30" height="30" viewBox="0 0 24 24"><path d="M4 2l15 11.5-6.6.9 3.8 6.9-2.9 1.6-3.7-7L4.6 20z" fill="#fff" stroke="#111" stroke-width="1.4" stroke-linejoin="round"/></svg>';
  document.documentElement.append(el);
  window.__demoClick = (x, y) => { const ring = document.createElement('div'); ring.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:none;border:4px solid #ffd75e;border-radius:50%;left:' + (x - 24) + 'px;top:' + (y - 24) + 'px;width:48px;height:48px;box-sizing:border-box'; document.documentElement.append(ring); ring.animate([{ transform: 'scale(.3)', opacity: 1 }, { transform: 'scale(1.3)', opacity: 0 }], { duration: 480, easing: 'ease-out' }).onfinish = () => ring.remove(); };
})()`;

export const makeStage = async (name) => {
  // 視窗固定大小、放在最上層但全透明、滑鼠穿透：不干擾使用者，也不會因為被蓋住而停止繪製
  execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), '-Width', '1600', '-Height', '1000']);
  const page = await office();
  await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await page.run(CURSOR);
  // 「要接回上次開著的對話嗎」不入鏡：這次的關掉，也清掉紀錄讓下次不問
  await page.run(`(() => { localStorage.removeItem('pixel-agents-app:open-sessions'); [...document.querySelectorAll('[role=dialog] button')].find((b) => b.textContent.trim() === '都不用')?.click(); })()`);
  const at = { x: 800, y: 620 };
  const events = [];
  const clock = { zero: 0 };
  const note = (kind, data = {}) => events.push({ t: (performance.now() - clock.zero) / 1000, kind, ...data });

  const place = ({ x, y }) => page.run(`document.getElementById('demo-cursor').style.transform = 'translate(${x}px,${y}px)'`);
  // 滑過去：先慢後快再慢，真的送滑鼠事件，hover 的效果才會出現
  const moveTo = async ({ x, y, ms = 550 }) => {
    const from = { ...at };
    const steps = Math.max(6, Math.round(ms / 16));
    const started = performance.now();
    for (let i = 1; i <= steps; i++) {
      const p = i / steps;
      const e = p < 0.5 ? 4 * p ** 3 : 1 - (-2 * p + 2) ** 3 / 2;
      const point = { x: from.x + (x - from.x) * e, y: from.y + (y - from.y) * e };
      place(point);
      if (i % 3 === 0 || i === steps) page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
      const wait = started + (ms * i) / steps - performance.now();
      if (wait > 0) await sleep(wait);
    }
    Object.assign(at, { x, y });
  };
  const press = async ({ button = 'left' } = {}) => {
    page.run(`window.__demoClick(${at.x}, ${at.y})`);
    await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...at, button, clickCount: 1 });
    await sleep(60);
    await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at, button, clickCount: 1 });
  };
  // expression 回傳元素；取它的中心點
  const centerOf = async (expression) => {
    const box = await page.run(`(() => { const el = ${expression}; if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
    if (!box) throw new Error(`找不到元素：${expression}`);
    return box;
  };
  const click = async (expression, options = {}) => {
    const box = await centerOf(expression);
    await moveTo({ x: box.x, y: box.y, ms: options.ms });
    await sleep(options.hover ?? 160);
    await press(options);
  };
  const type = async (text, { gap = 45 } = {}) => {
    for (const char of text) { await page.send('Input.insertText', { text: char }); await sleep(gap); }
  };
  const key = async (name, code) => {
    for (const kind of ['rawKeyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type: kind, key: name, code: name, windowsVirtualKeyCode: code, ...(kind === 'rawKeyDown' && name === 'Enter' ? { type: 'keyDown', text: '\r' } : {}) });
  };
  const until = async (expression, ms = 60000) => {
    const end = Date.now() + ms;
    for (;;) {
      const value = await page.run(`(() => { try { return ${expression}; } catch { return null; } })()`);
      if (value) return value;
      if (Date.now() > end) throw new Error(`等不到：${expression}`);
      await sleep(150);
    }
  };

  // 畫面直接從頁面取（Page.startScreencast），每格帶時間；內建瀏覽器是另一個頁面，要錄時用 alsoRecord 加進來，後製再疊回原位
  const tracks = [];
  const windowTracks = [];
  const addWindowTrack = ({ label, fps, rect }) => windowTracks.push({ label, fps, rect, from: Date.now() / 1000 - clock.epoch });
  const record = async ({ label, connection, rect }) => {
    const folder = `C:/demo/raw/${name}/${label}`;
    mkdirSync(folder, { recursive: true });
    const frames = [];
    connection.onFrame = ({ data, sessionId, metadata }) => {
      const file = `${String(frames.length).padStart(5, '0')}.jpg`;
      writeFileSync(`${folder}/${file}`, Buffer.from(data, 'base64'));
      frames.push({ file, at: metadata.timestamp });
      connection.send('Page.screencastFrameAck', { sessionId });
    };
    await connection.send('Page.startScreencast', { format: 'jpeg', quality: 92, maxWidth: 1600, maxHeight: 1000, everyNthFrame: 2 });
    tracks.push({ label, connection, frames, rect });
  };
  const start = async () => {
    // 準備期間視窗可能被還原成最大化：開錄前再擺正，尺寸不對就不錄（會被壓扁）
    const sizeOf = () => page.run('innerWidth + "x" + innerHeight');
    for (let i = 0; i < 4 && (await sizeOf()) !== '1600x1000'; i++) {
      execFileSync('pwsh', ['-NoProfile', '-File', join(import.meta.dirname, 'window.ps1'), '-Width', '1600', '-Height', '1000']);
      await sleep(1500);
    }
    if ((await sizeOf()) !== '1600x1000') throw new Error(`視窗大小不對：${await sizeOf()}`);
    rmSync(`C:/demo/raw/${name}`, { recursive: true, force: true });
    await record({ label: 'main', connection: page, rect: null });
    await sleep(500);
    clock.zero = performance.now();
    clock.epoch = Date.now() / 1000;
  };
  const stop = async () => {
    note('end');
    await sleep(200);
    for (const { connection } of tracks) await connection.send('Page.stopScreencast');
    writeFileSync(`C:/demo/raw/${name}.json`, JSON.stringify({ events, tracks: tracks.map(({ label, frames, rect }) => ({ label, rect, frames: frames.map(({ file, at }) => ({ file, t: at - clock.epoch })) })), windowTracks }));
    await page.run(`document.getElementById('demo-cursor')?.remove()`);
    tracks.forEach(({ connection }) => connection.close());
    console.log(tracks.map(({ label, frames }) => `${label} ${frames.length} 格`).join('、'));
  };
  return {
    page, sleep, addWindowTrack, moveTo, press, click, centerOf, type, key, until, start, stop, at, alsoRecord: record,
    // 鏡頭：中心點與倍率（1＝全畫面）；字幕：中英文；快轉：之後都用這個倍速；cut：之後不要，直到下一個 speed
    cam: ({ x = 800, y = 500, zoom = 1, ms = 700 } = {}) => note('cam', { x, y, zoom, ms }),
    say: (zh, en, pos = 'bottom') => note('say', { zh, en, pos }),
    // 疊上去的頁面（內建瀏覽器）暫時讓開：工坊開對話框時會把它藏起來，錄到的畫面不會自己反映
    hideOverlays: () => note('overlays', { isShown: false }),
    showOverlays: () => note('overlays', { isShown: true }),
    mark: (zh, en) => note('mark', { zh, en }),
    speed: (rate) => note('speed', { rate }),
    cut: () => note('speed', { rate: 0 }),
  };
};
