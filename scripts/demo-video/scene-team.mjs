// agent 之間的溝通：做完按「交給…」→ 成果和你的話一起送給下一個 → 它們也會自己互相問
import { makeStage, sleep } from './lib.mjs';
import { button, callout, closeAll, launch, listFolder, rename, screenOf, showOffice, tell, waitTurn } from './crew.mjs';

const prep = await makeStage('team');
await closeAll(prep.page);
await sleep(2500);
await listFolder(prep.page, { path: 'C:\\demo\\shop\\api', name: 'api' });
await listFolder(prep.page, { path: 'C:\\demo\\shop\\web', name: 'web' });
await sleep(1000);
prep.page.close();

const s = await makeStage('team');
const { page } = s;
const ids = {};
for (const name of ['web', 'api']) {
  ids[name] = await launch(page, name);
  await rename(page, { id: ids[name], name });
}
await showOffice(page, { selected: ids.web });

await s.start();
s.say('一個 Claude 做後端', 'One Claude builds the back end');
await tell(page, ids.api, 'Add GET /orders/count to server.js, returning { "count": number }. Then reply in English with one short line: the URL and what it returns. Do not ask me anything.');
await s.moveTo({ x: 520, y: 640, ms: 900 });
await sleep(1600);
s.cut();
await s.until(`${callout(ids.api, 'done')} && 1`, 120000);
s.speed(1);
s.say('做完了，直接交給下一個', 'Done? Hand it to the next one');
const done = await s.centerOf(callout(ids.api, 'done'));
s.cam({ x: done.x + 300, y: done.y + 150, zoom: 1.6 });
await sleep(1500);
await s.click(`${callout(ids.api, 'done')}.querySelector('.pa-callout-act')`, { ms: 600 });
s.cam({ x: 800, y: 500, zoom: 1.7, ms: 600 });
await sleep(900);
await s.click(`document.querySelector('.pa-cp-box textarea')`, { ms: 400 });
await s.type('Show the order count at the top of the page', { gap: 32 });
await sleep(400);
await s.click(button('送出', `document.querySelector('.pa-cp-box')`), { ms: 450 });
await s.until(`window.__pixelAgents.getState().shownAgentId === ${ids.web} && 1`);
s.say('成果和你的話，一起送到', 'It gets the result and your note');
s.cam({ x: 560, y: 330, zoom: 1.35, ms: 600 });
await sleep(3000);
s.cut();
await waitTurn(page, ids.web);
await tell(page, ids.web, '/clear');
await sleep(3500);
await tell(page, ids.web, 'Use the pixel-agents MCP tools to ask the agent named "api" which port its server listens on. Wait for its answer, then tell me the port in one short English sentence.');
await sleep(1200);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('它們也會自己互相問', 'They can also ask each other');
await sleep(700);
s.cam({ x: 640, y: 380, zoom: 1.35, ms: 700 });
s.speed(3);
// 送訊息給別的 agent 若跳出確認視窗，照實拍下按「允許」
const allow = `document.querySelector('.pa-dc-allow')`;
const turnsOf = async () => ((await screenOf(page, ids.web)).match(/ for (\d+m )?\d+s · done/g) ?? []).length;
let isAsked = false;
for (let i = 0; i < 600 && (await turnsOf()) < 1; i++) {
  if (!isAsked && (await page.run(`Boolean(${allow}?.getBoundingClientRect().width)`))) {
    isAsked = true;
    s.speed(1);
    await sleep(700);
    await s.click(allow);
    await sleep(500);
    s.speed(3);
  }
  await sleep(200);
}
s.speed(1);
await sleep(3000);
await s.stop();
console.log('有沒有跳確認視窗：', isAsked);
