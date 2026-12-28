// 字形貼圖頁合併的回歸測試：node test/glyph-atlas/run.mjs（在 frontend/webview-ui 底下；說明見 README.md）。
// 把 page.js 連同工坊的 gpuRenderer.ts 打包，起一個本機伺服器，開無頭瀏覽器跑兩種模式，印出結果。
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { build } from 'vite';

const here = path.dirname(fileURLToPath(import.meta.url));
const RUN_TIMEOUT_MS = 180_000;
// 換新快取之後貼圖只剩幾頁小的（實測 7～16 MB）；合併出來的大頁留著就會超過這個數
const MAX_ATLAS_MEGABYTES = 32;
// page.js 開的終端機數
const PANES = 2;
const BROWSERS = [
  process.env.CHROME_PATH,
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
].filter(Boolean);

const HTML = `<!doctype html>
<meta charset="utf-8" />
<link rel="stylesheet" href="/page.css" />
<body style="margin: 0; background: #111">
  <div id="busy" style="width: 1700px; height: 450px"></div>
  <div id="quiet" style="width: 1700px; height: 450px"></div>
  <script>
    // gpuRenderer.ts 只在工坊裡才用 GPU 繪製（workshopHost.ts 看這個判斷）
    window.__TAURI_INTERNALS__ = { invoke: () => Promise.resolve(null) };
  </script>
  <script src="/page.js"></script>
</body>`;

async function bundlePage() {
  const result = await build({
    configFile: false,
    root: here,
    logLevel: 'error',
    build: {
      write: false,
      minify: false,
      lib: { entry: path.join(here, 'page.js'), formats: ['iife'], name: 'GlyphAtlasPage' },
    },
  });
  const outputs = [result].flat().flatMap((each) => each.output);
  const script = outputs.find((each) => each.type === 'chunk');
  const style = outputs.find(
    (each) => each.type === 'asset' && String(each.fileName).endsWith('.css'),
  );
  if (!script) throw new Error('打包沒有產出測試頁的腳本');
  return { script: script.code, style: style ? String(style.source) : '' };
}

function runInBrowser({ browser, bundle, mode }) {
  return new Promise((resolve, reject) => {
    const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'glyph-atlas-'));
    const state = { child: null, timer: null };
    const finish = (settle) => {
      clearTimeout(state.timer);
      state.child?.kill();
      server.close();
      settle();
    };
    const pages = {
      '/': [HTML, 'text/html; charset=utf-8'],
      '/page.js': [bundle.script, 'text/javascript; charset=utf-8'],
      '/page.css': [bundle.style, 'text/css; charset=utf-8'],
    };
    const server = http.createServer((request, response) => {
      const { pathname } = new URL(request.url, 'http://localhost');
      if (request.method === 'POST' && pathname === '/result') {
        const chunks = [];
        request.on('data', (chunk) => chunks.push(chunk));
        request.on('end', () => {
          response.end('ok');
          finish(() => resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))));
        });
        return;
      }
      const page = pages[pathname];
      if (!page) return void response.writeHead(404).end();
      response.writeHead(200, { 'content-type': page[1] });
      response.end(page[0]);
    });
    server.listen(0, '127.0.0.1', () => {
      state.child = spawn(browser, [
        '--headless=new',
        `--user-data-dir=${profile}`,
        '--no-first-run',
        '--window-size=1800,1000',
        '--ignore-gpu-blocklist',
        '--enable-unsafe-swiftshader',
        `http://127.0.0.1:${server.address().port}/?mode=${mode}`,
      ]);
      state.child.on('error', (error) => finish(() => reject(error)));
      state.timer = setTimeout(
        () => finish(() => reject(new Error(`${mode}：等了 ${RUN_TIMEOUT_MS / 1000} 秒沒有結果`))),
        RUN_TIMEOUT_MS,
      );
    });
  });
}

/** 工坊的修正該守住的事；回傳沒守住的項目 */
function failuresOf(result) {
  return [
    result.errors.length > 0 && `頁面出錯：${result.errors[0]}`,
    result.merges === 0 && '沒有發生貼圖頁合併，等於沒測到（字不夠多？）',
    result.busyDifferentPixels > 0 && `灌字的終端機畫錯 ${result.busyDifferentPixels} 個像素`,
    result.quietDifferentPixels > 0 && `沒動過的終端機畫錯 ${result.quietDifferentPixels} 個像素`,
    result.oneRowUpdates.full > 0 && `只改一列卻整面重算 ${result.oneRowUpdates.full} 次`,
    result.atlasMegabytes > MAX_ATLAS_MEGABYTES &&
      `字形貼圖佔 ${result.atlasMegabytes} MB（上限 ${MAX_ATLAS_MEGABYTES}）`,
    // 合併當下那一格還來不及換新，所以每次合併、每個終端機各容許一格
    result.staleFrames > result.merges * PANES &&
      `讀到舊貼圖 ${result.staleFrames} 格，超過合併 ${result.merges} 次該有的上限`,
  ].filter(Boolean);
}

/** 上游（不經過工坊的修正）還有哪些毛病；都沒有就代表 gpuRenderer.ts 的繞路可以拿掉了 */
function upstreamProblemsOf(result) {
  return [
    // 畫錯的字剛好在不在畫面上要看運氣，所以也看「有沒有讀到沒重傳的舊貼圖」
    (result.busyDifferentPixels + result.quietDifferentPixels > 0 ||
      result.staleFrames > result.merges * PANES) &&
      '合併後會讀到舊貼圖（字可能畫錯）',
    result.oneRowUpdates.full > 0 && '合併後每一格都整面重算',
    result.atlasPageSizes.some((size) => size > 512) && '合併出來的大貼圖頁留著不放',
  ].filter(Boolean);
}

const browser = BROWSERS.find((candidate) => fs.existsSync(candidate));
if (!browser) throw new Error('找不到 Chrome 或 Edge：用環境變數 CHROME_PATH 指定執行檔');
const bundle = await bundlePage();
const fixed = await runInBrowser({ browser, bundle, mode: 'fix' });
const upstream = await runInBrowser({ browser, bundle, mode: 'upstream' });
const failures = failuresOf(fixed);
const upstreamProblems = upstreamProblemsOf(upstream);

console.log('工坊的 gpuRenderer：', JSON.stringify(fixed));
console.log('只用 xterm：', JSON.stringify(upstream));
console.log(
  upstream.merges === 0
    ? '上游：沒有發生合併，這次看不出來'
    : upstreamProblems.length > 0
      ? `上游還有這些問題（繞路還需要）：${upstreamProblems.join('、')}`
      : '上游這三個問題都沒出現：可以考慮拿掉 gpuRenderer.ts 的換新快取',
);
if (failures.length > 0) console.error(`沒通過：\n- ${failures.join('\n- ')}`);
else console.log('通過');
// 瀏覽器的暫存資料夾還被佔著時 Node 不會自己結束
process.exit(failures.length > 0 ? 1 : 0);
