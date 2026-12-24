#!/usr/bin/env node
// server 的回歸測試：同一組情境對 Rust server（crates/server）跑一遍，跟錄好的 golden 逐項比對。
//
//   node run.mjs                 # 比對（預設），有差異就 exit 1
//   node run.mjs --build         # 先編 server 與 hook 程式（沒有前端建置時也一起建）再比對
//   node run.mjs record          # 行為是刻意改的：重錄 golden，再看 git diff 確認只變了預期的地方
//
// 詳見 README.md。
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { diffJson, formatDiff } from './lib/diff.mjs';
import { createNormalizer } from './lib/normalize.mjs';
import { createHome, createRunRoot, parseCommand, startServer } from './lib/server.mjs';
import { scenarios } from './scenarios/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..', '..');
const EXE_SUFFIX = process.platform === 'win32' ? '.exe' : '';
const USAGE =
  '用法：node run.mjs [compare|record] [--build] [--server "<命令>"] [--dist <資料夾>] [--only 情境,...] [--golden-dir <資料夾>] [--keep]';

/** cargo 的輸出資料夾：有設 CARGO_TARGET_DIR 就跟著它 */
function targetDebugDir() {
  return path.join(process.env.CARGO_TARGET_DIR ? path.resolve(process.env.CARGO_TARGET_DIR) : path.join(REPO_ROOT, 'target'), 'debug');
}

function parseArgs(argv) {
  const hasMode = argv[0] !== undefined && !argv[0].startsWith('--');
  const mode = hasMode ? argv[0] : 'compare';
  const rest = hasMode ? argv.slice(1) : argv;
  const options = {
    mode,
    only: null,
    server: process.env.CONFORMANCE_SERVER_CMD ?? null,
    dist: path.resolve(process.env.CONFORMANCE_DIST_ROOT ?? path.join(REPO_ROOT, 'frontend', 'dist')),
    goldenDir: path.join(HERE, 'golden'),
    keep: false,
    build: false,
  };
  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i];
    if (flag === '--only') options.only = rest[++i].split(',').map((name) => name.trim());
    else if (flag === '--server') options.server = rest[++i];
    else if (flag === '--dist') options.dist = path.resolve(rest[++i]);
    else if (flag === '--golden-dir') options.goldenDir = path.resolve(rest[++i]);
    else if (flag === '--keep') options.keep = true;
    else if (flag === '--build') options.build = true;
    else throw new Error(`不認得的參數：${flag}\n${USAGE}`);
  }
  if (mode !== 'record' && mode !== 'compare') throw new Error(USAGE);
  return options;
}

/** 沒指定時測這個 repo 自己編出來的 server */
function defaultCommand() {
  return [path.join(targetDebugDir(), `pixel-agents-server${EXE_SUFFIX}`), '--port', '{port}'];
}

/**
 * 待測的命令：沒給 --dist-root 就補上。
 * 不補的話 server 會找執行檔旁邊的 dist/（cargo 的輸出資料夾裡沒有），靜態檔全部 404、素材與預設版面都是空的。
 */
function resolveCommand(options) {
  const base = options.server ? parseCommand(options.server) : defaultCommand();
  const withDist = base.includes('--dist-root') ? base : [...base, '--dist-root', '{dist}'];
  return withDist.map((part) => part.replaceAll('{dist}', options.dist));
}

/** command 是寫死的整行命令（沒有外來的字串）。經過 shell 跑：npm 在 Windows 上是 .cmd，不經 shell 找不到 */
function runOrThrow({ label, command, cwd }) {
  console.log(`▶ ${label}：${command}`);
  const done = spawnSync(command, { cwd, stdio: 'inherit', shell: true });
  if (done.status !== 0) throw new Error(`${label}失敗（exit ${done.status}）`);
}

/** --build：server 與 hook 程式每次都編（cargo 沒變就很快）；前端只在還沒建過時建，改了前端要自己重建 */
function build(options) {
  runOrThrow({ label: '編譯 server 與 hook 程式', command: 'cargo build -p pixel-agents-server --bins', cwd: REPO_ROOT });
  if (fs.existsSync(path.join(options.dist, 'webview', 'index.html'))) return;
  const frontend = path.join(REPO_ROOT, 'frontend');
  if (!fs.existsSync(path.join(frontend, 'node_modules'))) runOrThrow({ label: '安裝前端套件', command: 'npm ci', cwd: frontend });
  runOrThrow({ label: '建置前端', command: 'npm run build', cwd: frontend });
}

/** 開跑前先確認東西都在：少了任何一樣，跑出來只會是一大片看不出原因的差異 */
function missingPieces(command) {
  const [program] = command;
  const distRoot = command[command.indexOf('--dist-root') + 1];
  // 只是命令名稱（例如 cargo）就交給 PATH 去找，不檢查
  const isPath = /[\\/]/.test(program);
  const hookProgram = path.join(path.dirname(program), `pixel-agents-hook${EXE_SUFFIX}`);
  return [
    isPath && !fs.existsSync(program) && `找不到 server 執行檔：${program}`,
    // server 把旁邊的 hook 程式複製到 ~/.pixel-agents/hooks，沒有它 hooks-installer 會裝不起來
    isPath && fs.existsSync(program) && !fs.existsSync(hookProgram) && `找不到 hook 程式：${hookProgram}`,
    !fs.existsSync(path.join(distRoot, 'webview', 'index.html')) && `找不到建好的前端：${path.join(distRoot, 'webview', 'index.html')}`,
    !fs.existsSync(path.join(distRoot, 'assets')) && `找不到內建素材：${path.join(distRoot, 'assets')}`,
  ]
    .filter(Boolean)
    .map((line) => `  - ${line}`);
}

/** 給情境用的工具：建家目錄、開 server，順便登記要正規化的值、記下要收的程序 */
function createContext({ name, runRoot, command }) {
  const normalizer = createNormalizer({ runRoot });
  const servers = [];
  let homeCount = 0;
  return {
    normalizer,
    command,
    home(label = '') {
      homeCount++;
      const dirs = createHome({ root: runRoot, name: label ? `${name}-${label}` : name });
      normalizer.addHome(dirs.home, homeCount === 1 ? '<HOME>' : `<HOME${homeCount}>`);
      normalizer.addHome(path.dirname(dirs.home), homeCount === 1 ? '<HOME_PARENT>' : `<HOME${homeCount}_PARENT>`);
      return dirs;
    },
    async start(dirs) {
      const server = await startServer({ command, dirs });
      servers.push(server);
      normalizer.addSecret(server.token, '<TOKEN>');
      normalizer.addSecret(`:${server.port}`, ':<PORT>');
      normalizer.addSecret(`-${server.port}.json`, '-<PORT>.json');
      normalizer.addSecret(`${server.pid}-`, '<PID>-');
      return server;
    },
    async stopAll() {
      await Promise.all(servers.map((server) => server.stop()));
    },
  };
}

async function runScenario({ scenario, runRoot, command }) {
  const ctx = createContext({ name: scenario.name, runRoot, command });
  try {
    const result = await scenario.run(ctx);
    return { result: ctx.normalizer.apply(result) };
  } finally {
    await ctx.stopAll();
  }
}

function goldenPath(goldenDir, name) {
  return path.join(goldenDir, `${name}.json`);
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.build) build(options);
  const command = resolveCommand(options);
  const missing = missingPieces(command);
  if (missing.length > 0) {
    throw new Error(`${missing.join('\n')}\n加 --build 讓它自己編，或照 README 的「準備」手動建。`);
  }
  const selected = scenarios.filter((scenario) => !options.only || options.only.includes(scenario.name));
  if (selected.length === 0) throw new Error(`沒有符合的情境：${options.only}`);
  const runRoot = createRunRoot();
  console.log(`待測 server：${command.join(' ')}`);
  console.log(`暫存資料夾：${runRoot}`);
  fs.mkdirSync(options.goldenDir, { recursive: true });

  const summary = [];
  for (const scenario of selected) {
    const started = Date.now();
    process.stdout.write(`▶ ${scenario.name} … `);
    let outcome;
    try {
      const { result } = await runScenario({ scenario, runRoot, command });
      const file = goldenPath(options.goldenDir, scenario.name);
      const document = { scenario: scenario.name, description: scenario.description, result };
      if (options.mode === 'record') {
        fs.writeFileSync(file, `${JSON.stringify(document, null, 2)}\n`);
        outcome = { name: scenario.name, ok: true, note: '已錄製' };
      } else if (!fs.existsSync(file)) {
        outcome = { name: scenario.name, ok: false, note: `沒有 golden：${file}` };
      } else {
        const golden = JSON.parse(fs.readFileSync(file, 'utf8'));
        const differences = diffJson(golden.result, result);
        outcome = differences.length === 0
          ? { name: scenario.name, ok: true, note: '一致' }
          : { name: scenario.name, ok: false, note: `${differences.length} 處不同`, detail: formatDiff(differences) };
      }
    } catch (err) {
      outcome = { name: scenario.name, ok: false, note: '執行失敗', detail: `  ${err.stack ?? err}` };
    }
    const seconds = ((Date.now() - started) / 1000).toFixed(1);
    console.log(`${outcome.ok ? '通過' : '失敗'}（${outcome.note}，${seconds}s）`);
    if (outcome.detail) console.log(outcome.detail);
    summary.push(outcome);
  }

  const failed = summary.filter((item) => !item.ok);
  console.log(`\n共 ${summary.length} 個情境：${summary.length - failed.length} 通過、${failed.length} 失敗`);
  if (failed.length === 0 && !options.keep) fs.rmSync(runRoot, { recursive: true, force: true });
  else console.log(`暫存資料夾保留在：${runRoot}（各 server 的 log 在各情境資料夾裡）`);
  process.exitCode = failed.length === 0 ? 0 : 1;
}

main().catch((err) => {
  console.error(err.message ?? err);
  process.exitCode = 2;
});
