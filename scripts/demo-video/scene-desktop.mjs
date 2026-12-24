// 電腦操作：叫 Claude 用小算盤算 → 每一步先倒數，隨時可以按「拒絕」→ 它自己按完、告訴你答案
// 只錄小算盤那個視窗（不拍桌面），也交代 Claude 不截整個螢幕
import { execFileSync, spawn } from 'node:child_process';
import { mkdirSync, readdirSync } from 'node:fs';
import { makeStage, sleep } from './lib.mjs';
import { button, closeAll, launch, screenOf, titled } from './crew.mjs';

const pwsh = (script) => execFileSync('pwsh', ['-NoProfile', '-Command', `[Console]::OutputEncoding=[Text.Encoding]::UTF8; ${script}`], { encoding: 'utf8' }).trim();
const findCalculator = () => pwsh(`Add-Type -Namespace C -Name W -MemberDefinition '[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t); [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr a, int x, int y, int cx, int cy, uint f);'; $h = [IntPtr]::Zero; foreach ($t in '小算盤','Calculator') { if ($h -eq [IntPtr]::Zero) { $h = [C.W]::FindWindowW('ApplicationFrameWindow', $t) } }; if ($h -ne [IntPtr]::Zero) { [void][C.W]::SetWindowPos($h, [IntPtr]::Zero, 1200, 160, 420, 660, 0x14) }; [int64]$h`);

if (findCalculator() !== '0') throw new Error('小算盤已經開著（可能是使用者的），先不錄');
const s = await makeStage('desktop');
const { page } = s;
await closeAll(page);
await sleep(2500);
const id = await launch(page, 'blog');
await page.run(`${titled('隱藏對話')}?.click()`);
await sleep(1200);
pwsh('Start-Process calc.exe');
let handle = '0';
for (let i = 0; handle === '0' && i < 20; i++) {
  await sleep(700);
  handle = findCalculator();
}
if (handle === '0') throw new Error('小算盤沒開起來');

await s.start();
// 小算盤是別的程式，頁面錄不到：用視窗錄影另外錄，後製當成一條軌疊在右邊
mkdirSync('C:/demo/raw/desktop/calc', { recursive: true });
const recorder = spawn('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-y', '-filter_complex', `gfxcapture=hwnd=${handle}:capture_cursor=1:max_framerate=15,hwdownload,format=bgra,fps=15`, '-q:v', '3', 'C:/demo/raw/desktop/calc/%05d.jpg'], { stdio: ['pipe', 'inherit', 'inherit'] });
for (let i = 0; readdirSync('C:/demo/raw/desktop/calc').length === 0; i++) {
  if (i > 100) throw new Error('錄不到小算盤');
  await sleep(50);
}
s.addWindowTrack({ label: 'calc', fps: 15, rect: [1130, 130, 420, 660] });
s.say('請 Claude 操作別的程式', 'Ask Claude to use another app');
await s.click(`document.getElementById('pa-desktop-button')`, { ms: 700 });
await sleep(500);
s.cam({ x: 1300, y: 250, zoom: 1.6, ms: 600 });
await s.click(`document.querySelector('#pa-desktop-panel textarea')`, { ms: 400 });
await s.type('Use Calculator to work out 128 x 46', { gap: 32 });
await sleep(400);
await page.run(`(() => { const box = document.querySelector('#pa-desktop-panel textarea'); box.dataset.shown = box.value; box.value += '. Calculator is already open; use only its window and its buttons. Never take a full-screen screenshot or touch any other window. Click one button at a time. Then tell me the result in one short English sentence.'; })()`);
await s.click(button('交給 agent'), { ms: 450 });
await sleep(400);
await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
s.cam({ zoom: 1, ms: 600 });
await sleep(700);
s.cut();
const toast = `document.getElementById('pa-desktop-toast') ?? document.querySelector('.pa-dt-title')?.parentElement`;
await s.until(`(${toast})?.getBoundingClientRect().width && 1`, 90000);
s.speed(1);
s.say('每一步都先倒數，隨時可以按「拒絕」', 'Every step counts down first, and you can refuse');
const place = await s.centerOf(`(${toast})`);
s.cam({ x: place.x - 80, y: place.y + 120, zoom: 1.6, ms: 600 });
await sleep(2600);
s.say('它自己一顆一顆按', 'Then it presses the buttons itself');
s.cam({ x: 1150, y: 450, zoom: 1.25, ms: 700 });
s.speed(4);
for (let i = 0; !/5,?888/.test((await screenOf(page, id)).split('128 x 46').at(-1)); i++) {
  if (i > 600) throw new Error('沒算出來');
  await sleep(250);
}
s.speed(1);
s.say('做完告訴你結果', 'And tells you the answer');
s.cam({ zoom: 1, ms: 700 });
await sleep(3200);
await s.stop();
recorder.stdin.write('q');
await new Promise((resolve) => recorder.on('close', resolve));
pwsh(`Get-Process CalculatorApp -ErrorAction SilentlyContinue | Stop-Process`);
