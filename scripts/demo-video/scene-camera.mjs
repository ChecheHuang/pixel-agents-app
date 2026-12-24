// 手機取景：手機對著紙上的草圖 → 電腦同步看到 → Claude 看一眼就做成網頁
// 鏡頭拍到的東西是畫出來的（示意，影片上有註明），連線與 Claude 拿畫面都走真的流程
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { makeStage, sleep, connect } from './lib.mjs';
import { closeAll, launch, titled } from './crew.mjs';

const DOCK = 640;
const RESULT = 'C:/demo/shop/web/sketch.html';

// 在手機頁裡假裝成相機：一張手繪登入頁草圖，帶一點手持晃動
const FAKE_CAMERA = `(() => {
  const canvas = Object.assign(document.createElement('canvas'), { width: 1080, height: 1440 });
  const g = canvas.getContext('2d');
  const wobble = (n) => Math.sin(n * 12.9898) * 3;
  const line = (points) => { g.beginPath(); points.forEach(([x, y], i) => (i ? g.lineTo(x + wobble(x + y), y + wobble(x - y)) : g.moveTo(x, y))); g.stroke(); };
  const box = (x, y, w, h) => { const many = (a, b) => Array.from({ length: 12 }, (_, i) => a + ((b - a) * i) / 11); line([...many(x, x + w).map((v) => [v, y]), ...many(y, y + h).map((v) => [x + w, v]), ...many(x + w, x).map((v) => [v, y + h]), ...many(y + h, y).map((v) => [x, v])]); };
  const text = (t, x, y, size) => { g.font = size + 'px "Segoe Print", "Comic Sans MS", cursive'; g.fillText(t, x, y); };
  const draw = (now) => {
    const t = now / 1000;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.fillStyle = '#6b4a2f'; g.fillRect(0, 0, 1080, 1440);
    for (let i = 0; i < 18; i++) { g.fillStyle = i % 2 ? '#00000012' : '#ffffff0a'; g.fillRect(0, i * 80, 1080, 40); }
    g.translate(540 + Math.sin(t * 1.3) * 7, 720 + Math.cos(t * 1.1) * 8); g.rotate(-0.035 + Math.sin(t * 0.9) * 0.006); g.translate(-540, -720);
    g.shadowColor = '#0008'; g.shadowBlur = 40; g.shadowOffsetY = 14; g.fillStyle = '#fbf8ef'; g.fillRect(110, 110, 860, 1220); g.shadowColor = 'transparent';
    g.strokeStyle = '#27304d'; g.fillStyle = '#27304d'; g.lineWidth = 7; g.lineJoin = 'round';
    text('Coffee Club', 330, 270, 74);
    line([[470, 330], [480, 420], [600, 420], [610, 330], [470, 330]]); line([[610, 350], [655, 360], [650, 400], [603, 400]]);
    line([[505, 312], [515, 290], [505, 270]]); line([[560, 312], [570, 290], [560, 270]]);
    text('Email', 230, 540, 48); box(230, 565, 620, 100);
    text('Password', 230, 750, 48); box(230, 775, 620, 100);
    g.fillStyle = '#e9b949'; g.fillRect(230, 950, 620, 120); g.fillStyle = '#27304d'; box(230, 950, 620, 120); text('Join', 485, 1030, 58);
    text('10% off first order!', 300, 1180, 46);
    line([[290, 1200], [420, 1208], [560, 1200], [780, 1206]]);
    requestAnimationFrame(draw);
  };
  requestAnimationFrame(draw);
  const open = async () => canvas.captureStream(24);
  if (!navigator.mediaDevices) Object.defineProperty(navigator, 'mediaDevices', { value: {} });
  navigator.mediaDevices.getUserMedia = open;
})()`;

const prep = await makeStage('camera');
await closeAll(prep.page);
await sleep(2500);
for (const group of await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_groups')`)) await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_close', { id: ${group.id} }).catch(() => {})`);
execFileSync('node', [join(import.meta.dirname, 'setup.mjs')], { stdio: 'inherit' });
rmSync(RESULT, { force: true });
// 看成品用的測試網頁。用 --directory 而不是切過去，才不會佔住資料夾
const server = spawn('python', ['-m', 'http.server', '4173', '--bind', '127.0.0.1', '--directory', 'C:/demo/shop/web'], { stdio: 'ignore' });
process.on('exit', () => server.kill());
await prep.page.run(`localStorage.setItem('pixel-agents-app:browser-placement', 'dock'); localStorage.setItem('pixel-agents-app:browser-dock-width', '${DOCK}')`);
await prep.page.send('Page.reload');
await sleep(6000);
prep.page.close();

const s = await makeStage('camera');
const { page } = s;
const invoke = (command, args = {}) => page.run(`window.__TAURI_INTERNALS__.invoke('${command}', ${JSON.stringify(args)})`);
await invoke('lan_stop').catch(() => {});
const lan = await invoke('lan_start');
const id = await launch(page, 'web');
await page.run(`${titled('隱藏對話')}?.click()`);
const tab = await invoke('browser_tab_new_for', { owner: id, url: 'http://127.0.0.1:4173/README.md' });
await invoke('browser_popout', { id: tab.id, dock: true });
await sleep(2500);
const phone = await connect((t) => t.type === 'page' && t.url.endsWith('/README.md'));
await phone.send('Page.enable');
await phone.send('Security.enable');
await phone.send('Security.setIgnoreCertificateErrors', { ignore: true });
await phone.send('Emulation.setFocusEmulationEnabled', { enabled: true });
await phone.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 800, deviceScaleFactor: 2, mobile: true });
await phone.send('Page.addScriptToEvaluateOnNewDocument', { source: FAKE_CAMERA });
await phone.send('Page.navigate', { url: lan.url });
await sleep(4000);
await page.run(`document.getElementById('demo-cursor').style.display = 'none'`);

await s.start();
await s.alsoRecord({ label: 'phone', connection: phone, rect: [1600 - DOCK / 2 - 215, 50, 430, 882] });
s.mark('鏡頭畫面為示意', 'Simulated camera image');
s.say('手機打開取景，對著紙上的草圖', 'Point your phone at a paper sketch');
await sleep(1500);
await phone.run(`document.getElementById('camera-toggle').click()`);
s.cut();
await s.until(`document.querySelector('#pa-phonecam video')?.videoWidth > 100 && 1`, 40000);
// 小窗預設在視窗右下角，會被右欄蓋住：移到左邊看得到的地方
await page.run(`Object.assign(document.getElementById('pa-phonecam').style, { left: '640px', top: '330px', right: 'auto', bottom: 'auto' })`);
await phone.run(`document.getElementById('camera').scrollIntoView({ block: 'start' })`);
await sleep(1500);
s.speed(1);
s.cam({ x: 1100, y: 480, zoom: 1.25, ms: 800 });
await sleep(1900);
s.say('電腦同步看得到，Claude 也看得到', 'Your computer sees it live, and so can Claude');
const pip = await s.centerOf(`document.getElementById('pa-phonecam')`);
s.cam({ x: pip.x + 220, y: pip.y, zoom: 1.45, ms: 800 });
await sleep(2300);
s.say('「照這張草圖做成網頁」', '“Turn this sketch into a web page”', 'top');
s.cam({ x: 470, y: 720, zoom: 1.6, ms: 700 });
const input = (text) => page.run(`window.__pixelAgents.getTerminal(${id}).input(${JSON.stringify(text)}, true)`);
for (const char of 'Look at my phone camera and turn the sketch into a web page') {
  await input(char);
  await sleep(24);
}
await page.run(`window.__pixelAgents.getTerminal(${id}).paste(' (phone_camera_snapshot; save it as sketch.html, one self-contained file, no scripts, warm coffee colors, centered card, follow the sketch closely; do not ask me anything)')`);
await sleep(500);
await page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
await sleep(1200);
s.cut();
for (let i = 0; !existsSync(RESULT); i++) {
  if (i > 240) throw new Error('網頁沒做出來');
  await sleep(1000);
}
await sleep(6000);
// 左邊是草圖（取景小窗放大），右邊是成品
const result = await invoke('browser_tab_new_for', { owner: id, url: 'http://127.0.0.1:4173/sketch.html' });
await sleep(3000);
const made = await connect((t) => t.type === 'page' && t.url.includes('sketch.html'));
await made.send('Emulation.setFocusEmulationEnabled', { enabled: true });
await invoke('browser_popout', { id: result.id, dock: true });
await page.run(`(() => { const panel = document.getElementById('pa-phonecam'); Object.assign(panel.style, { left: '330px', top: '90px', right: 'auto', bottom: 'auto', width: '560px' }); panel.querySelector('video').style.maxHeight = '760px'; })()`);
await sleep(1500);
await s.alsoRecord({ label: 'made', connection: made, rect: [1600 - DOCK, 0, DOCK, 1000] });
// 靜止的頁面不會吐畫面：重新整理一次逼它畫
await made.send('Page.reload');
await sleep(1500);
await sleep(800);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('左邊草圖，右邊成品', 'Sketch on the left, result on the right');
await sleep(3500);
await s.stop();

const last = await makeStage('camera');
await last.page.run(`window.__TAURI_INTERNALS__.invoke('lan_stop')`);
last.page.close();
server.kill();
