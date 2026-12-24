// 手機：離開座位時 agent 要你同意 → 手機上按一下 → 電腦上的 agent 繼續做
import { execFileSync, execSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { makeStage, sleep, targets, connect } from './lib.mjs';
import { closeAll, launch, tell, screenOf, pan } from './crew.mjs';
const DOCK = 640;
const prep = await makeStage('phone');
await closeAll(prep.page); await sleep(2500);
const groups = await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_groups')`);
for (const group of groups) await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_close', { id: ${group.id} }).catch(() => {})`);
execFileSync('node', [join(import.meta.dirname, 'setup.mjs')], { stdio: 'inherit' });
mkdirSync('C:/demo/shop/.claude', { recursive: true });
writeFileSync('C:/demo/shop/.claude/settings.local.json', JSON.stringify({ permissions: { defaultMode: 'default', ask: ['Bash(git commit:*)'] } }));
await prep.page.run(`localStorage.setItem('pixel-agents-app:browser-placement', 'dock'); localStorage.setItem('pixel-agents-app:browser-dock-width', '${DOCK}')`);
await prep.page.send('Page.reload'); await sleep(6000); prep.page.close();

const s = await makeStage('phone'); const { page } = s;
const invoke = (command, args = {}) => page.run(`window.__TAURI_INTERNALS__.invoke('${command}', ${JSON.stringify(args)})`);
await invoke('lan_stop').catch(() => {});
const lan = await invoke('lan_start');
const ids = {};
for (const name of ['blog', 'notes', 'shop']) { ids[name] = await launch(page, name); await page.run(`window.__paDesktop.nameAgent({ agentId: ${ids[name]}, name: '${name}' })`); }
await tell(page, ids.blog, 'Write a 1500-word English post about tea into tea.md, then proofread it twice. Do not ask me anything.');
const byTitle = (title) => `[...document.querySelectorAll('button')].find((b) => (b.ariaLabel || b.title) === '${title}' && b.getBoundingClientRect().width)`;
await page.run(`window.__pixelAgents.getActions().selectAgent(${ids.shop})`); await sleep(800);
await page.run(`document.getElementById('pa-pure-toggle')?.click()`); await sleep(600);
await page.run(`${byTitle('隱藏終端機')}?.click()`); await sleep(500);
await page.run(`${byTitle('隱藏對話')}?.click()`); await sleep(500);
const tab = await invoke('browser_tab_new_for', { owner: ids.shop, url: lan.url });
await invoke('browser_popout', { id: tab.id, dock: true }); await sleep(3500);
const phone = await connect((t) => t.type === 'page' && t.url.startsWith(new URL(lan.url).origin));
await phone.send('Emulation.setFocusEmulationEnabled', { enabled: true });
await phone.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 800, deviceScaleFactor: 2, mobile: true });
await sleep(1500);
// 即時取景跟這支影片無關，收起來讓 agent 清單在第一眼就看得到
await phone.run(`document.getElementById('camera').style.display = 'none'`);
await page.run(`document.getElementById('demo-cursor').style.display = 'none'`);
await page.run(`${byTitle('放大（Ctrl+滾輪）')}?.click()`); await sleep(1500);
const view = await page.run(`(() => { const o = window.__pixelAgents.getOffice(); return { zoom: o.zoom, x: o.pan.x, y: o.pan.y }; })()`);
await pan(page, { dx: 0 - view.x, dy: -40 - view.y }); await sleep(400);

await s.start();
await s.alsoRecord({ label: 'phone', connection: phone, rect: [1600 - DOCK / 2 - 215, 50, 430, 882] });
s.say('離開座位了？用手機也能接手', 'Away from your desk? Use your phone');
await sleep(500);
await tell(page, ids.shop, 'Run exactly this command: git -C web commit -am "Check empty fields". Then, without using any more tools, reply with a 400-word English overview of what the web folder is for.');

await sleep(2000);
s.cut();
const findButton = `[...document.querySelectorAll('.card .keys button')].find((b) => /^1|Yes/.test(b.textContent))`;
for (let i = 0; !(await phone.run(`Boolean(${findButton})`)); i++) { if (i > 300) throw new Error('手機沒看到詢問'); await sleep(150); }
// 錄到的畫面比頁面晚一點，等它跟上
await sleep(1800);
s.speed(1);
s.say('Claude 要你同意，手機就會跳出來', 'Claude needs your OK? It shows up here', 'top');
await sleep(500);
s.cam({ x: 1280, y: 430, zoom: 1.6, ms: 800 });
await sleep(2600);
s.say('按一下', 'One tap', 'top');
const at = await phone.run(`(() => { const r = ${findButton}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
await phone.run(`(() => { const ring = document.createElement('div'); ring.style.cssText = 'position:fixed;z-index:99999;pointer-events:none;border-radius:50%;width:56px;height:56px;background:#ffd75e99;border:3px solid #ffd75e;left:${at.x - 28}px;top:${at.y - 28}px'; document.body.append(ring); ring.animate([{ transform: 'scale(1.5)', opacity: 0 }, { transform: 'scale(1)', opacity: 1 }, { transform: 'scale(.8)', opacity: 1 }, { transform: 'scale(1.4)', opacity: 0 }], { duration: 1100 }).onfinish = () => ring.remove(); })()`);
await sleep(650);
const now = await phone.run(`(() => { const r = ${findButton}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
for (const type of ['mousePressed', 'mouseReleased']) await phone.send('Input.dispatchMouseEvent', { type, ...now, button: 'left', clickCount: 1 });
await sleep(1300);
for (let i = 0; (await screenOf(page, ids.shop)).includes('Do you want to proceed'); i++) { if (i > 40) throw new Error('同意沒送到'); await sleep(200); }
s.cut();
await s.until(`!window.__pixelAgents.getOffice().officeState.characters.get(${ids.shop})?.bubbleType && 1`, 30000);
for (let i = 0; await phone.run(`Boolean(document.querySelector('.card[data-waiting=true]'))`); i++) { if (i > 200) throw new Error('手機沒更新'); await sleep(150); }
await sleep(300);
s.speed(1);
s.say('電腦上的 Claude 就繼續做', 'And Claude carries on at your desk');
s.cam({ zoom: 1, ms: 900 });
await sleep(3000);
await s.stop();
execSync('git -C C:/demo/shop/web log --oneline -1', { stdio: 'inherit' });
const last = await makeStage('phone'); await last.page.run(`window.__TAURI_INTERNALS__.invoke('lan_stop')`); last.page.close();
