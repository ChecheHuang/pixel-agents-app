// 電腦操作：老式的訂單程式（order-app.ps1）沒有網頁也沒有 API → 叫 Claude 去填 → 每一步先倒數，隨時可以按「拒絕」
// 只錄那個示範視窗（不拍桌面），也交代 Claude 不截整個螢幕
import { spawn } from 'node:child_process';
import { mkdirSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { makeStage, sleep } from './lib.mjs';
import { button, closeAll, launch, titled, waitTurn } from './crew.mjs';

const WINDOW_FPS = 15;
const s = await makeStage('desktop');
const { page } = s;
await closeAll(page);
await sleep(2500);
// 上一支影片留下的瀏覽器右欄收起來
if (await page.run(`document.documentElement.dataset.paBrowserDocked === 'true'`)) await page.run(`document.getElementById('pa-browser-button').click()`);
const id = await launch(page, 'blog');
await page.run(`${titled('隱藏對話')}?.click()`);
await sleep(1200);

const orderApp = spawn('pwsh', ['-NoProfile', '-STA', '-File', join(import.meta.dirname, 'order-app.ps1')], { stdio: ['ignore', 'pipe', 'inherit'] });
const handle = await new Promise((resolve, reject) => {
  orderApp.stdout.on('data', (chunk) => String(chunk).match(/HWND (\d+)/) && resolve(String(chunk).match(/HWND (\d+)/)[1]));
  setTimeout(() => reject(new Error('訂單程式沒開起來')), 20000).unref();
});
// 中途失敗也要把它們關掉，不要留在使用者的畫面上
const children = [orderApp];
process.on('exit', () => children.forEach((child) => child.kill()));
await sleep(1000);

await s.start();
// 它是別的程式，頁面錄不到：用視窗錄影另外錄，後製當成一條軌疊在右邊
const folder = 'C:/demo/raw/desktop/order';
mkdirSync(folder, { recursive: true });
const recorder = spawn('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-y', '-filter_complex', `gfxcapture=hwnd=${handle}:capture_cursor=1:max_framerate=${WINDOW_FPS},hwdownload,format=bgra,scale=trunc(iw/2)*2:trunc(ih/2)*2,fps=${WINDOW_FPS}`, '-q:v', '3', `${folder}/%05d.jpg`], { stdio: ['pipe', 'inherit', 'inherit'] });
children.push(recorder);
for (let i = 0; readdirSync(folder).length === 0; i++) {
  if (i > 200) throw new Error('錄不到訂單程式');
  await sleep(50);
}
s.addWindowTrack({ label: 'order', fps: WINDOW_FPS, rect: [1040, 330, 520, 620] });
s.cut();
await sleep(300);
s.speed(1);
s.say('舊程式沒有網頁、沒有 API？也能請 Claude 操作', 'An old app with no API? Claude can still use it', 'top');
await sleep(700);
s.hideOverlays();
await s.click(`document.getElementById('pa-desktop-button')`, { ms: 700 });
await sleep(400);
s.cam({ x: 1300, y: 220, zoom: 1.6, ms: 600 });
await s.click(`document.querySelector('#pa-desktop-panel textarea')`, { ms: 400 });
await s.type('In Order Entry, add 3 bags of coffee for Amy', { gap: 32 });
await sleep(500);
await page.run(`document.querySelector('#pa-desktop-panel textarea').value += '. Customer: Amy, Item: Coffee, Quantity: 3, then press Save order. The window is already open; use only that window. Never take a full-screen screenshot or touch any other window. Do one step at a time. Then tell me it is done in one short English sentence.'`);
await s.click(button('交給 agent'), { ms: 450 });
await sleep(300);
for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
await sleep(300);
s.showOverlays();
s.cut();
const toast = `document.getElementById('pa-desktop-toast')`;
await s.until(`${toast}?.getBoundingClientRect().width && 1`, 90000);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('每一步都先倒數，隨時可以按「拒絕」', 'Every step counts down first, and you can refuse');
const place = await s.centerOf(toast);
await sleep(300);
s.cam({ x: place.x - 60, y: place.y + 180, zoom: 1.5, ms: 600 });
await sleep(2600);
s.say('它自己填好、按下儲存', 'It fills in the form and saves');
s.cam({ x: 1150, y: 560, zoom: 1.35, ms: 700 });
s.speed(5);
await waitTurn(page, id, { ms: 240000 });
s.speed(1);
s.say('做完告訴你一聲', 'And lets you know when it is done');
s.cam({ zoom: 1, ms: 700 });
await sleep(3200);
await s.stop();
recorder.stdin.write('q');
await new Promise((resolve) => recorder.on('close', resolve));
orderApp.kill();
