// 在真的 PTY（Windows 是 ConPTY，跟正式環境一樣）裡跑指令，錄下輸出位元組。
// 用 fork 的 node_modules 裡的 @lydell/node-pty（唯讀載入）。
// 只跑不互動、不登入的指令；不開 claude 的互動 session。
//
// 用法：node capture-real.mjs

import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { FORK, REPO as REPO_ROOT } from './xterm-lib.mjs';

const require = createRequire(path.join(FORK, 'package.json'));
const pty = require('@lydell/node-pty');
const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'streams');
const REPO = REPO_ROOT;

/**
 * 跑一個指令並錄下來。`resizeAt`：收到這麼多 bytes 之後改一次大小（測改大小時 ConPTY 的重畫）。
 * 位元組照 node-pty 給的字串存（node-pty 已處理多位元組切斷），跟伺服器餵鏡像的一樣。
 */
function capture({ name, file, args, cols, rows, resizeAt, resizeTo, timeoutMs = 20000 }) {
  return new Promise((resolve) => {
    const events = [];
    let bytes = 0;
    let resized = false;
    const p = pty.spawn(file, args, {
      name: 'xterm-256color',
      cols,
      rows,
      cwd: REPO,
      env: { ...process.env, TERM: 'xterm-256color', GIT_PAGER: 'cat', PAGER: 'cat' },
    });
    p.onData((d) => {
      events.push({ t: 'd', b64: Buffer.from(d, 'utf8').toString('base64') });
      bytes += Buffer.byteLength(d);
      if (resizeAt && !resized && bytes >= resizeAt) {
        resized = true;
        p.resize(resizeTo[0], resizeTo[1]);
        events.push({ t: 'r', cols: resizeTo[0], rows: resizeTo[1] });
      }
    });
    const done = (why) => {
      clearTimeout(timer);
      fs.writeFileSync(path.join(OUT, `${name}.json`), JSON.stringify({ name, cols, rows, events }));
      console.log(`${name}: ${events.length} events, ${bytes} bytes (${why})`);
      resolve();
    };
    const timer = setTimeout(() => {
      try {
        p.kill();
      } catch {}
      done('timeout');
    }, timeoutMs);
    // ConPTY 在程序結束後可能還有尾巴，稍等一下再存
    p.onExit((e) => setTimeout(() => done(`exit ${e.exitCode}`), 500));
  });
}

const runs = [
  { name: 'r01-cmd-dir', file: 'cmd.exe', args: ['/c', 'dir', REPO], cols: 100, rows: 30 },
  {
    name: 'r02-git-log-graph',
    file: 'C:\\Program Files\\Git\\cmd\\git.exe',
    args: ['--no-pager', 'log', '--graph', '--decorate', '--color=always', '-n', '300'],
    cols: 100,
    rows: 30,
  },
  {
    name: 'r03-git-log-graph-resize',
    file: 'C:\\Program Files\\Git\\cmd\\git.exe',
    args: ['--no-pager', 'log', '--graph', '--decorate', '--color=always', '--stat', '-n', '120'],
    cols: 100,
    rows: 30,
    resizeAt: 20000,
    resizeTo: [70, 25],
  },
  { name: 'r04-claude-version', file: 'cmd.exe', args: ['/c', 'claude', '--version'], cols: 80, rows: 24 },
  { name: 'r05-claude-help', file: 'cmd.exe', args: ['/c', 'claude', '--help'], cols: 80, rows: 24 },
  {
    name: 'r06-pwsh-table',
    file: 'pwsh.exe',
    args: [
      '-NoProfile',
      '-Command',
      `Get-ChildItem ${REPO}\\src | ` + "Select-Object -First 40 | Format-Table Name,Length,LastWriteTime; Write-Host '中文 ✅ 測試 寬字元' -ForegroundColor Cyan; $PSStyle.Progress.View='Classic'; 1..3 | % { Write-Progress -Activity '進度 Progress' -PercentComplete ($_*30); Start-Sleep -Milliseconds 200 }",
    ],
    cols: 90,
    rows: 28,
  },
  {
    name: 'r07-git-diff-color',
    file: 'C:\\Program Files\\Git\\cmd\\git.exe',
    args: ['--no-pager', 'log', '-p', '-n', '4', '--color=always', '--', 'docs'],
    cols: 120,
    rows: 40,
  },
];

for (const r of runs) {
  // 指令找不到或失敗也照樣記錄（錯誤訊息本身也是真實輸出）
  try {
    await capture(r);
  } catch (e) {
    console.log(`${r.name}: failed ${e.message}`);
  }
}
process.exit(0);
