// 獨立分支：兩個 Claude 同時改同一個檔案，各走各的分支，做完按一下合併
import { execSync } from 'node:child_process';
import { makeStage, sleep } from './lib.mjs';
import { button, card, closeAll, launch, listFolder, rename, tell, titled, waitTurn } from './crew.mjs';

const PANEL = `document.getElementById('pa-git-panel')`;
const TASKS = [
  { name: 'dark-mode', prompt: 'In index.html add <meta name="color-scheme" content="light dark"> inside <head>, on its own line. Change nothing else. Commit with the message "Support dark mode". Reply with one short English line.' },
  { name: 'forgot-link', prompt: 'In index.html add <a href="#">Forgot password?</a> on its own line right after the Sign in button. Change nothing else. Commit with the message "Add forgot password link". Reply with one short English line.' },
];
const WEB = 'C:\\demo\\shop\\web';

const prep = await makeStage('worktree');
await closeAll(prep.page);
await sleep(2500);
execSync(`node "${import.meta.dirname}/setup.mjs"`, { stdio: 'inherit' });
execSync('git -C C:/demo/shop/web commit -qam "Check empty fields"');
prep.page.close();

const s = await makeStage('worktree');
const { page } = s;
// 上次錄影留下的獨立分支資料夾先從清單拿掉（setup.mjs 已經把資料夾重建）
await page.run(`window.__pixelAgents.getState().directories.filter((d) => d.path.includes('worktrees')).forEach((d) => window.__pixelAgents.send({ type: 'removeDirectory', path: d.path }))`);
await listFolder(page, { path: WEB, name: 'web' });
await s.until(`window.__pixelAgents.getState().directories.some((d) => d.name === 'web') && 1`, 10000);
const main = await launch(page, 'web');
await rename(page, { id: main, name: 'web' });
const showSidebar = async () => {
  await page.run(`${titled('隱藏終端機')}?.click()`);
  await sleep(700);
  await page.run(`${titled('顯示對話')}?.click()`);
  await sleep(1200);
};
await showSidebar();
// 側欄裡代表 web 這個資料夾的那一列
const folder = `[...document.querySelectorAll('.pa-col-sidebar section > button span')].find((el) => el.textContent.trim() === 'web' && el.getBoundingClientRect().width && !el.closest('button').parentElement.closest('button') && el.parentElement.closest('button').textContent.trim().startsWith('web'))`;
const openBranch = async ({ name }) => {
  await s.click(folder, { ms: 600, button: 'right' });
  await sleep(500);
  await s.click(button('在獨立分支開 Claude'), { ms: 450 });
  await sleep(500);
  await s.type(name, { gap: 40 });
  await sleep(300);
  await s.click(button('開始'), { ms: 400 });
};
const agentOn = async (name) => {
  for (let i = 0; i < 100; i++) {
    const id = await page.run(`window.__pixelAgents.getState().agentIds.find((id) => (window.__pixelAgentsApp.launchedDirectoryOf?.(id) ?? window.__pixelAgentsApp.directoryOf(id) ?? '').endsWith('${name}')) ?? null`);
    if (id != null) return id;
    await sleep(300);
  }
  throw new Error('獨立分支的 agent 沒開起來');
};
const ids = {};

await s.start();
s.say('兩個 Claude 改同一個專案？各開一條分支', 'Two Claudes, one project? Give each a branch');
s.cam({ x: 500, y: 380, zoom: 1.6, ms: 700 });
await openBranch(TASKS[0]);
await sleep(900);
s.cut();
ids[TASKS[0].name] = await agentOn(TASKS[0].name);
await sleep(4000);
await showSidebar();
await openBranch(TASKS[1]);
ids[TASKS[1].name] = await agentOn(TASKS[1].name);
await sleep(4500);
for (const { name, prompt } of TASKS) await tell(page, ids[name], prompt);
await page.run(`window.__pixelAgents.getActions().selectAgent(${ids[TASKS[0].name]})`);
await sleep(900);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('兩個同時改同一個檔案，不會互相蓋掉', 'Both edit the same file without clashing');
s.cam({ x: 620, y: 400, zoom: 1.3, ms: 600 });
await sleep(2200);
s.cut();
for (const { name } of TASKS) await waitTurn(page, ids[name]);
await page.run(`window.__pixelAgents.getActions().selectAgent(${main})`);
await sleep(1200);
await page.run(`document.getElementById('pa-git-toggle').click()`);
await sleep(2500);
await page.run(`(${PANEL}.querySelector('.pa-git-section-graph') ?? [...${PANEL}.querySelectorAll('button')].find((b) => b.textContent.includes('Graph'))).click()`);
const commits = `${PANEL}.querySelector('.pa-git-commits').innerText`;
await s.until(`${commits}.includes('Add forgot password link') && ${commits}.includes('Support dark mode')`, 30000);
await sleep(900);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('Git Graph 看得到兩條分支', 'See both branches in Git Graph');
s.cam({ x: 860, y: 300, zoom: 1.45, ms: 700 });
await sleep(2400);
const dialog = `document.querySelector('[role=dialog]')`;
const merge = async ({ name }) => {
  await s.click(card(ids[name]), { ms: 700, button: 'right' });
  await sleep(700);
  await s.click(button('合併回原分支'), { ms: 450 });
  await s.until(`${button('合併', dialog)} && 1`);
  await sleep(900);
  await s.click(button('合併', dialog), { ms: 450 });
  await s.until(`${button('先留著')} && 1`, 20000);
  await sleep(1300);
  await s.click(button('先留著'), { ms: 400 });
};
s.say('做完，按一下合併回來', 'Done? One click to merge');
s.cam({ x: 520, y: 330, zoom: 1.5, ms: 600 });
await merge(TASKS[0]);
s.cut();
await sleep(500);
await merge(TASKS[1]);
const merged = Date.now();
await s.until(`${commits}.includes('Merge branch') && ${commits}.split('Merge branch').length > 1 && ${commits}.includes("agent/forgot-link'")`, 90000);
console.log('合併後 Graph 更新花了', Date.now() - merged, 'ms');
await sleep(800);
s.speed(1);
s.cam({ x: 860, y: 300, zoom: 1.45, ms: 10 });
s.say('兩份成果，都在主分支上', 'Both changes are now on main');
await sleep(3000);
await s.stop();
execSync('git -C C:/demo/shop/web log --oneline --graph -7', { stdio: 'inherit' });
execSync('git -C C:/demo/shop/web grep -n -e color-scheme -e Forgot main -- index.html', { stdio: 'inherit' });
