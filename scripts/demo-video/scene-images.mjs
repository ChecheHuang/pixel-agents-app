// 圖片面板：請 Claude 改網頁外觀 → 它自己截改前、改後兩張 → 直接在工坊中間叫出來對照，不用去翻檔案
import { execFileSync, spawn } from 'node:child_process';
import { join } from 'node:path';
import { makeStage, sleep } from './lib.mjs';
import { closeAll, launch, titled } from './crew.mjs';

const prep = await makeStage('images');
await closeAll(prep.page);
await sleep(2500);
execFileSync('node', [join(import.meta.dirname, 'setup.mjs')], { stdio: 'inherit' });
await prep.page.send('Page.reload');
await sleep(6000);
prep.page.close();
const server = spawn('python', ['-m', 'http.server', '4173', '--bind', '127.0.0.1', '--directory', 'C:/demo/shop/web'], { stdio: 'ignore' });
process.on('exit', () => server.kill());

const s = await makeStage('images');
const { page } = s;
if (await page.run(`document.documentElement.dataset.paBrowserDocked === 'true'`)) await page.run(`document.getElementById('pa-browser-button').click()`);
const id = await launch(page, 'web');
await page.run(`${titled('隱藏對話')}?.click()`);
await sleep(1200);
const input = (text) => page.run(`window.__pixelAgents.getTerminal(${id}).input(${JSON.stringify(text)}, true)`);

await s.start();
s.say('請 Claude 改外觀，並給你看前後對照', 'Ask for a redesign, with before and after', 'top');
s.cam({ x: 500, y: 720, zoom: 1.6, ms: 700 });
for (const char of 'Give the sign-in page a dark look and show me before and after') {
  await input(char);
  await sleep(24);
}
await page.run(`window.__pixelAgents.getTerminal(${id}).paste(' (http://127.0.0.1:4173 in the workshop browser: browser_screenshot first, then edit style.css only: dark background, light text, warm accent, clearly different; reload, browser_screenshot again, then show_images with both and the labels Before and After; do not ask me anything)')`);
await sleep(500);
await page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
await sleep(1200);
s.cut();
await s.until(`document.querySelector('#pa-gallery img')?.naturalWidth > 100 && 1`, 240000);
await sleep(1200);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('截圖直接跳出來，不用去找檔案', 'The screenshots pop up, no digging for files');
await sleep(700);
s.cam({ x: 800, y: 500, zoom: 1.3, ms: 700 });
await sleep(1900);
s.say('按一下，前後對照', 'Click to compare');
const chip = (text) => `[...document.querySelectorAll('#pa-gallery .pa-gl-chip')].find((b) => b.textContent.includes('${text}'))`;
await s.click(chip('After'), { ms: 700 });
await sleep(1700);
await s.click(chip('Before'), { ms: 400 });
await sleep(1100);
await s.click(chip('After'), { ms: 400 });
await sleep(700);
s.say('滾輪放大，看清楚細節', 'Scroll to zoom in on details');
const stage = await s.centerOf(`document.querySelector('#pa-gallery .pa-gl-stage')`);
await s.moveTo({ x: stage.x, y: stage.y - 60, ms: 500 });
for (let i = 0; i < 4; i++) {
  await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...s.at, deltaX: 0, deltaY: -120 });
  await sleep(220);
}
await sleep(2200);
await s.stop();
server.kill();
