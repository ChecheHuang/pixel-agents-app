// 用 HTML 回答：問 → 出現頁面 → 直接在那一塊留言 → 頁面跟著改
import { makeStage, sleep, connect } from './lib.mjs';
import { closeAll, launch } from './crew.mjs';
const prep = await makeStage('html');
await closeAll(prep.page); await sleep(2500);
await prep.page.send('Page.reload'); await sleep(6000); prep.page.close();
const s = await makeStage('html'); const { page } = s;
const id = await launch(page, 'shop'); await sleep(1500);
if (await page.run(`document.getElementById('pa-pure-toggle').dataset.active !== 'true'`)) await page.run(`document.getElementById('pa-pure-toggle').click()`);
await sleep(1200);
const send = () => page.run(`window.__pixelAgents.getTerminal(${id}).input(String.fromCharCode(13), true)`);
// 內框（頁面）每次更新都是新的，用的時候才連
const inPage = async (expression) => {
  try {
    const { result } = await page.send('Page.getFrameTree');
    const inner = (result.frameTree.childFrames ?? []).map(({ frame }) => frame).filter((frame) => frame.url === 'about:srcdoc').at(-1);
    // 同一個程序：在主頁的連線裡開一個隔離環境讀它；不同程序：它是獨立的頁面
    if (inner) {
      const world = await page.send('Page.createIsolatedWorld', { frameId: inner.id });
      if (world.result) return (await page.send('Runtime.evaluate', { expression, contextId: world.result.executionContextId, returnByValue: true })).result.result.value ?? null;
    }
    const frame = await connect((t) => t.type === 'iframe' && t.url === 'about:srcdoc');
    const value = await Promise.race([frame.run(expression), sleep(3000)]);
    frame.close();
    return value ?? null;
  } catch { return null; }
};
const waitPage = async (expression, tries = 300) => { for (let i = 0; i < tries; i++) { const value = await inPage(expression); if (value) return value; await sleep(300); } throw new Error('等不到頁面：' + expression); };

await s.start();
s.say('文字說不清楚？請 Claude 做成一頁', 'Too much text? Ask Claude for a page instead', 'top');
s.cam({ x: 470, y: 720, zoom: 1.6, ms: 700 });
for (const char of 'Compare cookies and localStorage for sign-in, as an HTML page') { await page.run(`window.__pixelAgents.getTerminal(${id}).input(${JSON.stringify(char)}, true)`); await sleep(24); }
await page.run(`window.__pixelAgents.getTerminal(${id}).paste(' (answer-me-with-html skill, in English, one short table with 6 rows and one recommendation, keep it brief)')`);
await sleep(400); await send(); await sleep(900);
s.cut();
await s.until(`document.querySelector('iframe')?.getBoundingClientRect().width > 100 && 1`, 120000);
await waitPage(`document.querySelectorAll('table tr').length > 3 && document.querySelector('.am-comment-btn') ? 1 : 0`);
await page.run(`[...document.querySelectorAll('.pa-git-btn')].find((b) => b.textContent.includes('終端機') && b.getBoundingClientRect().width).click()`);
await s.until(`document.querySelector('iframe').getBoundingClientRect().height > 600 && 1`);
await sleep(1500);
s.speed(1);
s.cam({ zoom: 1, ms: 10 });
s.say('重點整理成表格，直接開在旁邊', 'It opens right in the app');
await sleep(500);
s.cam({ x: 900, y: 470, zoom: 1.35, ms: 800 });
await sleep(1900);
s.say('哪裡要改，就在那一塊留言', 'Comment right where you want a change');
const base = await page.run(`(() => { const r = document.querySelector('iframe').getBoundingClientRect(); return { x: r.x, y: r.y }; })()`);
const button = await waitPage(`(() => { const panel = [...document.querySelectorAll('.am-comment-btn')].find((b) => b.getBoundingClientRect().width); const r = panel.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
await s.moveTo({ x: base.x + button.x, y: base.y + button.y, ms: 700 }); await sleep(150); await s.press(); await sleep(600);
await s.type('Add sessionStorage as a third column', { gap: 32 }); await sleep(700);
s.cam({ x: 900, y: 640, zoom: 1.35, ms: 500 });
s.say('按 Enter，連同留言送給 Claude', 'Press Enter to send it to Claude', 'top');
const bar = `[...document.querySelectorAll('textarea')].find((t) => t.placeholder.startsWith('對 Claude 說') && t.getBoundingClientRect().width)`;
await s.click(bar, { ms: 600 }); await sleep(250);
for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' ? { text: '\r' } : {}) });
await sleep(1300);
s.cut();
await waitPage(`[...document.querySelectorAll('th')].some((th) => /sessionStorage/i.test(th.textContent)) ? 1 : 0`);
await sleep(1500);
s.speed(1);
s.cam({ x: 1010, y: 470, zoom: 1.35, ms: 10 });
s.say('Claude 收到，頁面就改好了', 'Claude gets it, and the page is updated');
await sleep(3000);
await s.stop();
