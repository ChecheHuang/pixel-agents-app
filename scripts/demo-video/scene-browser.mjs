// 瀏覽器：左邊叫 Claude 測網頁，右邊看它自己打字、按按鈕
import { makeStage, sleep, targets, connect } from './lib.mjs';
import { closeAll, launch } from './crew.mjs';
const DOCK = 640;
const prep = await makeStage('browser');
await closeAll(prep.page); await sleep(2500);
await prep.page.run(`localStorage.setItem('pixel-agents-app:browser-placement', 'dock'); localStorage.setItem('pixel-agents-app:browser-dock-width', '${DOCK}')`);
await prep.page.send('Page.reload'); await sleep(6000); prep.page.close();
const s = await makeStage('browser'); const { page } = s;
const id = await launch(page, 'shop');
await sleep(1500);
await s.start();
s.say('叫 Claude 測你的網頁', 'Ask Claude to test your web page', 'top');
s.cam({ x: 430, y: 700, zoom: 1.7, ms: 700 });
await page.run(`window.__pixelAgents.getTerminal(${id}).focus()`);
const text = 'Open 127.0.0.1:4173 in the workshop browser and test the sign-in form';
for (const char of text) { await page.run(`window.__pixelAgents.getTerminal(${id}).input(${JSON.stringify(char)}, true)`); await sleep(24); }
// 其餘要求不入鏡的重點：慢慢來，觀眾才看得到每一步
await page.run(`window.__pixelAgents.getTerminal(${id}).paste(': first submit it empty, then with demo@example.com and any password. Use one browser action per step. Finish with one short sentence. Do not edit files.')`);
await sleep(500);
await page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
await sleep(900);
s.cut();
const isSite = (t) => t.type === 'page' && t.url.startsWith('http://127.0.0.1:4173');
for (let i = 0; !(await targets()).some(isSite); i++) { if (i > 300) throw new Error('瀏覽器沒開'); await sleep(100); }
const groups = await page.run(`window.__TAURI_INTERNALS__.invoke('browser_groups')`);
await page.run(`window.__TAURI_INTERNALS__.invoke('browser_popout', { id: ${groups[0].id}, dock: true })`);
await sleep(250);
const bg = await page.run(`(() => { const r = document.getElementById('pa-browser-dock-bg').getBoundingClientRect(); return { x: r.x, w: r.width }; })()`);
const top = await connect((t) => t.url.includes('browser-window.html?part=top'));
const site = await connect(isSite);
const TOP_H = await top.run('innerHeight');
await s.alsoRecord({ label: 'top', connection: top, rect: [bg.x, 0, bg.w, TOP_H] });
await s.alsoRecord({ label: 'site', connection: site, rect: [bg.x, TOP_H, bg.w, 1000 - TOP_H] });
s.speed(1.9);
s.cam({ zoom: 1, ms: 10 });
s.say('它自己打字、按按鈕，你看著就好', 'It types and clicks by itself while you watch');
await sleep(700);
s.cam({ x: 1130, y: 330, zoom: 1.45, ms: 700 });
const messageOf = () => site.run(`document.getElementById('message')?.textContent ?? ''`);
for (let i = 0; !(await messageOf()).startsWith('Signed in'); i++) { if (i > 900) throw new Error('沒測完'); await sleep(100); }
s.speed(1);
s.say('測完直接告訴你結果', 'Then it reports back');
await sleep(1500);
s.cut();
await s.until(`Array.from({ length: 80 }, (_, i) => { const b = window.__pixelAgents.getTerminal(${id}).buffer.active; return b.getLine(i)?.translateToString(true) ?? ''; }).join(' ').match(/ for [0-9]+s/) && 1`, 60000);
s.speed(1);
s.cam({ x: 560, y: 330, zoom: 1.35, ms: 700 });
await sleep(3000);
await s.stop();
