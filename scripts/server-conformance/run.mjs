#!/usr/bin/env node
// server 一致性測試：同一組情境先對 Node 版 server 錄成 golden，之後對 Rust 版跑同樣的情境比對。
//
//   node run.mjs record                     # 錄 golden（預設跑 Node 版）
//   node run.mjs compare --server "<命令>"  # 對另一個 server 比對，有差異就 exit 1
//
// 命令樣板裡的 {port} 會換成 harness 挑的埠；詳見 README.md。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { diffJson, formatDiff } from './lib/diff.mjs';
import { createNormalizer } from './lib/normalize.mjs';
import { createHome, createRunRoot, parseCommand, startServer } from './lib/server.mjs';
import { scenarios } from './scenarios/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
/** 預設的待測 server：開發機上穩定的 Node 版建置（不是別人正在重建的子模組工作目錄） */
const DEFAULT_NODE_CLI = path.join(
  process.env.LOCALAPPDATA ?? '',
  'Temp',
  'claude',
  's',
  '547591422858',
  'scratchpad',
  'devhome',
  'AppData',
  'Local',
  'pixel-agents-app',
  'server',
  'node_modules',
  'pixel-agents',
  'dist',
  'cli.js',
);

function parseArgs(argv) {
  const [mode, ...rest] = argv;
  const options = { mode, only: null, server: process.env.CONFORMANCE_SERVER_CMD ?? null, goldenDir: path.join(HERE, 'golden'), keep: false };
  for (let i = 0; i < rest.length; i++) {
    const flag = rest[i];
    if (flag === '--only') options.only = rest[++i].split(',').map((name) => name.trim());
    else if (flag === '--server') options.server = rest[++i];
    else if (flag === '--golden-dir') options.goldenDir = path.resolve(rest[++i]);
    else if (flag === '--keep') options.keep = true;
    else throw new Error(`不認得的參數：${flag}`);
  }
  if (mode !== 'record' && mode !== 'compare') {
    throw new Error('用法：node run.mjs record|compare [--server "<命令>"] [--only 情境,...] [--golden-dir <資料夾>] [--keep]');
  }
  return options;
}

function defaultCommand() {
  const cli = process.env.CONFORMANCE_NODE_CLI ?? DEFAULT_NODE_CLI;
  if (!fs.existsSync(cli)) {
    throw new Error(`找不到 Node 版 server：${cli}\n請用 --server 指定命令，或設定 CONFORMANCE_NODE_CLI。`);
  }
  return ['node', cli, '--port', '{port}'];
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
  const command = options.server ? parseCommand(options.server) : defaultCommand();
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
