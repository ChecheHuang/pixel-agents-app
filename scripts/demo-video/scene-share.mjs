// 公開網址：Claude 做的頁面按一下變成網址 → 對方打開就能留言 → 留言送回 Claude
// 會真的開一條公開網址（只有假的示範頁面），錄完就關掉
import { rmSync } from 'node:fs';
import { makeStage, sleep, targets, connect } from './lib.mjs';
import { button, closeAll, launch, screenOf, tell, waitTurn } from './crew.mjs';

const DOCK = 640;
const prep = await makeStage('share');
await closeAll(prep.page);
await sleep(2500);
rmSync('C:/demo/shop/.answers', { recursive: true, force: true });
for (const group of await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_groups')`)) await prep.page.run(`window.__TAURI_INTERNALS__.invoke('browser_close', { id: ${group.id} }).catch(() => {})`);
await prep.page.run(`localStorage.setItem('pixel-agents-app:browser-placement', 'dock'); localStorage.setItem('pixel-agents-app:browser-dock-width', '${DOCK}'); localStorage.setItem('pa-tunnel-provider', 'cloudflare')`);
// cloudflared 第一次要下載，先弄好不入鏡
console.log('cloudflared', await prep.page.run(`window.__TAURI_INTERNALS__.invoke('tunnel_status').then((s) => s.installed || window.__TAURI_INTERNALS__.invoke('tunnel_install').then(() => '下載好了'))`));
await prep.page.send('Page.reload');
await sleep(6000);
prep.page.close();

const s = await makeStage('share');
const { page } = s;
const id = await launch(page, 'shop');
await sleep(1500);
await tell(page, id, 'Use the answer-me-with-html skill: one small English page titled "Checkout page plan" with one short table of 4 steps (step, what the customer sees) and one recommendation. Keep it brief.');
await s.until(`document.querySelector('iframe')?.getBoundingClientRect().width > 100 && 1`, 120000);
await waitTurn(page, id);
const toggleTerminal = () => page.run(`[...document.querySelectorAll('.pa-git-btn')].find((b) => b.textContent.includes('終端機') && b.getBoundingClientRect().width).click()`);
await toggleTerminal();
await sleep(1500);

await s.start();
s.say('Claude 做的頁面，想給別人看？', 'Want to show Claude’s page to someone?');
s.cam({ x: 1000, y: 420, zoom: 1.3, ms: 800 });
await sleep(1500);
await s.click(button('分享'), { ms: 700 });
await s.until(`${button('用 Cloudflare 建立')} && 1`);
s.say('按一下，變成一個網址', 'One click turns it into a link');
s.cam({ x: 800, y: 500, zoom: 1.4, ms: 600 });
await sleep(900);
await s.click(button('用 Cloudflare 建立'), { ms: 500 });
await sleep(700);
s.cut();
const link = `(document.getElementById('pa-share-dialog')?.innerText.match(/https:[/][/][a-z0-9-]+[.]trycloudflare[.]com[^ \\n]*/) ?? [])[0]`;
const url = await s.until(link, 90000);
await sleep(500);
s.speed(1);
await sleep(1900);
s.cut();
await page.run(`${button('關閉', `document.getElementById('pa-share-dialog')`)}?.click()`);
// 剛建好的網址要等 DNS 生效
for (let i = 0; ; i++) {
  const isUp = await fetch(url).then((response) => response.ok, () => false);
  if (isUp) break;
  if (i > 60) throw new Error('公開網址連不上');
  await sleep(1500);
}
const tab = await page.run(`window.__TAURI_INTERNALS__.invoke('browser_tab_new_for', { owner: ${id}, url: ${JSON.stringify(url)} })`);
await page.run(`window.__TAURI_INTERNALS__.invoke('browser_popout', { id: ${tab.id}, dock: true })`);
await sleep(5000);
const origin = new URL(url).origin;
const visitor = await connect((t) => t.type === 'page' && t.url.startsWith(origin));
await visitor.send('Emulation.setFocusEmulationEnabled', { enabled: true });
const top = await connect((t) => t.url.includes('browser-window.html?part=top'));
const topHeight = await top.run('innerHeight');
await s.alsoRecord({ label: 'top', connection: top, rect: [1600 - DOCK, 0, DOCK, topHeight] });
await s.alsoRecord({ label: 'site', connection: visitor, rect: [1600 - DOCK, topHeight, DOCK, 1000 - topHeight] });
await sleep(800);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('對方打開就能看，還能直接留言', 'They open it and leave a comment');
await sleep(800);
s.cam({ x: 1200, y: 600, zoom: 1.5, ms: 700 });
await visitor.run(`document.getElementById('pa-share-fab').click()`);
await sleep(900);
await visitor.run(`(() => { const box = [...document.querySelectorAll('textarea')].filter((t) => t.getBoundingClientRect().width).at(-1); box.focus(); window.__box = box; })()`);
for (const char of 'Please add a gift message step') {
  await visitor.run(`(() => { window.__box.value += ${JSON.stringify(char)}; window.__box.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(35);
}
await sleep(500);
await visitor.run(`[...document.querySelectorAll('button')].filter((b) => b.textContent === '送出' && b.getBoundingClientRect().width).at(-1).click()`);
await sleep(600);
s.say('留言馬上送回來，按一下交給 Claude', 'The comment comes back. Pass it to Claude');
s.cam({ zoom: 1, ms: 600 });
await sleep(900);
s.hideOverlays();
await page.run(`window.__paShare.openFloating()`);
await s.until(`${button('送給 Claude')} && 1`, 20000);
const row = await s.centerOf(button('送給 Claude'));
s.cam({ x: row.x - 150, y: row.y, zoom: 1.5, ms: 600 });
await sleep(1300);
await s.click(button('送給 Claude'), { ms: 600 });
await sleep(900);
s.cut();
await page.run(`window.__paShare.closeFloating()`);
// 訪客的留言只當意見，Claude 可能先問要不要改：跳選單就選第一個，用講的就回答好
const hasStep = async () => /gift/i.test(await visitor.run(`fetch(location.href).then((r) => r.text())`));
let hasAgreed = false;
for (let i = 0; !(await hasStep()); i++) {
  if (i > 150) throw new Error('頁面沒更新');
  const screen = await screenOf(page, id);
  if (screen.includes('Enter to select')) await page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
  else if (!hasAgreed && (screen.match(/ for (\d+m )?\d+s · done/g) ?? []).length >= 2) {
    hasAgreed = true;
    await tell(page, id, 'Yes, apply that comment to the page.');
  }
  await sleep(1000);
}
await sleep(2500);
await visitor.send('Page.reload');
await sleep(4000);
// 畫面靜止時不會吐新的一格：動一下游標，才錄得到更新後的頁面
await s.moveTo({ x: 700, y: 720, ms: 400 });
await sleep(500);
s.showOverlays();
s.speed(1);
// 左邊工坊裡的頁面更新後錄不到新的一格（別的程序畫的），鏡頭只看對方那邊
s.cam({ x: 1280, y: 330, zoom: 2.45, ms: 10 });
s.say('改好了，同一個網址就是最新的', 'Done, and the same link shows the update');
await sleep(3000);
await s.stop();

const last = await makeStage('share');
await last.page.run(`window.__TAURI_INTERNALS__.invoke('tunnel_status').then((s) => Promise.all(s.tunnels.map((t) => window.__TAURI_INTERNALS__.invoke('tunnel_close', { id: t.id }))))`);
await sleep(1500);
console.log('還開著的公開網址：', await last.page.run(`window.__TAURI_INTERNALS__.invoke('tunnel_status').then((s) => s.tunnels.length)`));
last.page.close();
console.log('頁面數', (await targets()).length);
