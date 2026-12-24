// Git：一個資料夾兩個 repo，各自一段；看 diff → 提交 → 打開 Graph
import { makeStage } from './lib.mjs';
import { closeAll } from './crew.mjs';

const s = await makeStage('git');
const { page } = s;
await closeAll(page);
await s.sleep(2500);
const PANEL = `document.getElementById('pa-git-panel')`;
const section = (name) => `[...${PANEL}.querySelectorAll('.pa-git-section')].find((x) => x.querySelector('.pa-git-section-name').textContent === '${name}')`;

// 準備：開 shop 的 agent，切到 Git
await page.run(`(async () => {
  const api = window.__pixelAgents;
  const shop = api.getState().directories.find((d) => d.name === 'shop');
  if (api.getState().agentIds.length === 0) await window.__pixelAgentsApp.launchClaude({ directory: shop, name: 'shop' });
})()`);
await s.until(`window.__pixelAgents.getTerminal(window.__pixelAgents.getState().agentIds[0])?.buffer.active.length > 5`);
await s.sleep(3500);
if (!(await page.run(`${PANEL}?.style.display !== 'none' && !!${PANEL}`))) await page.run(`document.getElementById('pa-git-toggle').click()`);
await s.until(`${section('web')}?.innerText.includes('app.js') && ${section('api')}?.innerText.includes('server.js')`);
// 上次錄影留下的檢視分頁先關掉
for (let i = 0; i < 6; i++) await page.run(`${PANEL}.querySelector('.pa-git-edtab-close')?.click()`);
await s.sleep(1200);

await s.start();
s.cam({ zoom: 1.02 });
s.say('一個資料夾有好幾個 repo？各自一段', 'Several repos in one folder? Each gets its own section');
await s.sleep(700);
s.cam({ x: 330, y: 330, zoom: 1.75 });
await s.moveTo({ x: 250, y: 190, ms: 700 });
await s.sleep(1100);
s.say('左舊右新，改了什麼一眼看懂', 'Side-by-side diffs');
await s.click(`${section('web')}.querySelector('.pa-git-file')`);
s.cam({ x: 1040, y: 380, zoom: 1.4 });
await s.until(`${PANEL}.querySelector('.pa-git-changes-diff').innerText.includes('Please fill in')`);
await s.sleep(1500);
s.say('直接暫存、寫訊息、提交', 'Stage, write a message, commit');
s.cam({ x: 330, y: 330, zoom: 1.75 });
await s.click(`${section('web')}.querySelector('.pa-git-group button')`);
await s.until(`${section('web')}.querySelector('.pa-git-group').innerText.includes('暫存')`);
await s.sleep(250);
await s.click(`${section('web')}.querySelector('.pa-git-message')`, { ms: 400 });
await s.type('Check empty fields', { gap: 38 });
await s.sleep(200);
await s.click(`${section('web')}.querySelector('.pa-git-commit')`, { ms: 400 });
await s.until(`${section('web')}.innerText.includes('沒有未提交的變更')`);
await s.sleep(700);
s.say('每個 repo 的 Git Graph 可以同時開', 'Open a Git Graph for each repo');
await s.click(`${section('web')}.querySelector('.pa-git-section-graph')`, { ms: 500 });
await s.until(`${PANEL}.querySelector('.pa-git-commits').innerText.includes('Check empty fields')`);
s.cam({ x: 860, y: 300, zoom: 1.4 });
await s.sleep(1300);
await s.click(`${section('api')}.querySelector('.pa-git-section-graph')`, { ms: 600 });
await s.until(`${PANEL}.querySelector('.pa-git-commits').innerText.includes('Orders endpoint')`);
await s.sleep(1500);
await s.stop();
