// 待測 server 的隔離環境與啟動／關閉。
// 每個情境都用全新的暫存家目錄（USERPROFILE／HOME／APPDATA／LOCALAPPDATA 都指進去），
// 所以絕不會讀寫真正的 ~/.claude、~/.pixel-agents。
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import { rawRequest } from './http.mjs';

/** 使用者自己的工坊／開發版／除錯埠：選到就換一個 */
const FORBIDDEN_PORTS = new Set([3100, 13100, 3199, 13199, 9333]);
const STARTUP_TIMEOUT_MS = 60_000;
const HEALTH_POLL_MS = 150;
/** 父程序的環境變數裡，這些開頭的一律不傳給 server：避免繼承到外層 Claude session、真正的設定位置 */
const STRIPPED_ENV_PREFIXES = ['CLAUDE', 'ANTHROPIC', 'PIXEL_AGENTS', 'VSCODE', 'TERM_PROGRAM', 'WEBVIEW2'];
/** 語系變數也拿掉：server 在沒有語系時會給終端機預設的 UTF-8 語系，紀錄才不會跟著這台機器的設定變 */
const STRIPPED_ENV_KEYS = new Set(['LANG', 'LC_ALL', 'LC_CTYPE']);

/** 這一輪測試的根目錄：底下每個情境一個家目錄，外加 server 的 log */
export function createRunRoot({ parent = os.tmpdir() } = {}) {
  // 展開成長檔名：os.tmpdir() 在 Windows 可能是 8.3 短檔名（CARL~1.HUA），
  // server 算 Claude 的資料夾名時會用 realpath，兩邊不一致就對不上
  fs.mkdirSync(parent, { recursive: true });
  return fs.realpathSync.native(fs.mkdtempSync(path.join(parent, 'pa-conformance-')));
}

/**
 * 建一個全新的家目錄 <root>/<name>/home。
 * 最後一層固定叫 home：server 會用 cwd 的資料夾名當「資料夾名稱」顯示，固定下來才比得了。
 * fakebin 裡放一支假的 claude（Windows 上是 cmd.exe 的複本），launchAgent 只會開出普通的 shell。
 */
export function createHome({ root, name }) {
  const base = path.join(root, name);
  const home = path.join(base, 'home');
  const dirs = {
    home,
    roaming: path.join(home, 'AppData', 'Roaming'),
    local: path.join(home, 'AppData', 'Local'),
    temp: path.join(home, 'AppData', 'Local', 'Temp'),
    fakebin: path.join(base, 'fakebin'),
    work: path.join(home, 'work', 'proj'),
    logs: base,
  };
  for (const dir of Object.values(dirs)) fs.mkdirSync(dir, { recursive: true });
  installFakeClaude(dirs.fakebin);
  return dirs;
}

/** 假的 claude：只要是能互動、會回顯、能用 exit <n> 指定結束碼的 shell 就好 */
function installFakeClaude(fakebin) {
  if (process.platform === 'win32') {
    const comspec = process.env.ComSpec ?? path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'cmd.exe');
    fs.copyFileSync(comspec, path.join(fakebin, 'claude.exe'));
    return;
  }
  const script = path.join(fakebin, 'claude');
  fs.writeFileSync(script, '#!/bin/sh\nexec /bin/sh -i\n');
  fs.chmodSync(script, 0o755);
}

/** 找一個沒人用、也不在禁用清單裡的埠 */
export async function pickFreePort() {
  for (;;) {
    const port = await new Promise((resolve, reject) => {
      const server = net.createServer();
      server.unref();
      server.on('error', reject);
      server.listen(0, '127.0.0.1', () => {
        const { port: picked } = server.address();
        server.close(() => resolve(picked));
      });
    });
    if (!FORBIDDEN_PORTS.has(port)) return port;
  }
}

/** server 程序看到的環境：家目錄全部換成隔離的，PATH 前面加 fakebin */
function isolatedEnv(dirs) {
  const inherited = Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) =>
        !STRIPPED_ENV_KEYS.has(key.toUpperCase()) &&
        !STRIPPED_ENV_PREFIXES.some((prefix) => key.toUpperCase().startsWith(prefix)),
    ),
  );
  const pathKey = Object.keys(inherited).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
  const { root: drive } = path.parse(dirs.home);
  return {
    ...inherited,
    USERPROFILE: dirs.home,
    HOME: dirs.home,
    HOMEDRIVE: drive.replace(/[\\/]$/, ''),
    HOMEPATH: dirs.home.slice(drive.length - 1),
    APPDATA: dirs.roaming,
    LOCALAPPDATA: dirs.local,
    TEMP: dirs.temp,
    TMP: dirs.temp,
    TMPDIR: dirs.temp,
    [pathKey]: `${dirs.fakebin}${path.delimiter}${inherited[pathKey] ?? ''}`,
    // 跟工坊（src/main.rs 的 spawn_server）開 server 時給的一樣
    TERM: 'xterm-256color',
    COLORTERM: 'truecolor',
    CLAUDE_CODE_AUTO_CONNECT_IDE: 'true',
  };
}

/**
 * 把命令樣板展開：{port} 換成埠號。
 * 樣板可以是 JSON 陣列字串，或用空白分隔、雙引號包住含空白參數的字串。
 */
export function parseCommand(template) {
  const trimmed = template.trim();
  if (trimmed.startsWith('[')) return JSON.parse(trimmed);
  const parts = [];
  const pattern = /"([^"]*)"|(\S+)/g;
  for (const match of trimmed.matchAll(pattern)) parts.push(match[1] ?? match[2]);
  return parts;
}

let serverCount = 0;

/**
 * 在隔離的家目錄下啟動 server（cwd 也是家目錄，跟工坊一樣），等到 /api/health 回 200、
 * ~/.pixel-agents/standalone-token 出現、而且 server 印出啟動完成的那一行為止。
 */
export async function startServer({ command, dirs }) {
  const port = await pickFreePort();
  const [program, ...args] = command.map((part) => part.replaceAll('{port}', String(port)));
  const logFile = path.join(dirs.logs, `server-${++serverCount}.log`);
  const log = fs.openSync(logFile, 'a');
  const child = spawn(program === 'node' ? process.execPath : program, args, {
    cwd: dirs.home,
    env: isolatedEnv(dirs),
    stdio: ['ignore', log, log],
    windowsHide: true,
  });
  fs.closeSync(log);
  const exited = new Promise((resolve) => child.once('exit', (code) => resolve(code)));
  let exitCode;
  exited.then((code) => {
    exitCode = code;
  });

  const tokenFile = path.join(dirs.home, '.pixel-agents', 'standalone-token');
  const deadline = Date.now() + STARTUP_TIMEOUT_MS;
  for (;;) {
    if (exitCode !== undefined) throw new Error(`server 啟動就結束了（exit ${exitCode}），log：${logFile}`);
    if (Date.now() > deadline) {
      stopProcessTree(child.pid);
      throw new Error(`server ${STARTUP_TIMEOUT_MS / 1000} 秒內沒起來，log：${logFile}`);
    }
    const health = await rawRequest({ port, path: '/api/health' }).catch(() => null);
    if (health?.status === 200 && fs.existsSync(tokenFile) && hasFinishedStartup(logFile)) break;
    await sleep(HEALTH_POLL_MS);
  }
  const token = fs.readFileSync(tokenFile, 'utf8').trim();
  return {
    port,
    token,
    pid: child.pid,
    logFile,
    stop: async () => {
      if (exitCode !== undefined) return;
      stopProcessTree(child.pid);
      await exited;
    },
  };
}

/**
 * server 一開始聽埠就會回 /api/health，但登記檔（server.json、servers/）、hook 的同步、對話紀錄的掃描是之後才做的
 * （crates/server/src/http/mod.rs 的啟動順序 6～8）。太早開始測，重開 server 的步驟會看到還沒寫完的檔案。
 * 全部做完後執行檔才印這一行。
 */
const STARTUP_DONE_MARKER = 'server running at';

function hasFinishedStartup(logFile) {
  return fs.readFileSync(logFile, 'utf8').includes(STARTUP_DONE_MARKER);
}

/** 只關自己開的程序（連同它開出的子程序，例如終端機裡的假 claude） */
function stopProcessTree(pid) {
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true });
    return;
  }
  try {
    process.kill(pid, 'SIGKILL');
  } catch {
    // 已經結束
  }
}

export function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
