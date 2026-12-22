// 對照組：Node 版鏡像（@xterm/headless）餵資料的速度與記憶體。
// 用法：node --expose-gc bench-node.mjs <串流名稱> [鏡像數量]

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { FORK, loadStream } from './xterm-lib.mjs';

const require = createRequire(path.join(FORK, 'package.json'));
const { Terminal } = require('@xterm/headless');
const { SerializeAddon } = require('@xterm/addon-serialize');

/** 跟伺服器一樣：收到就 write、不等每塊解析完（只有 resize 前先等，避免順序問題） */
async function feedMirror(stream) {
  const term = new Terminal({ cols: stream.cols, rows: stream.rows, scrollback: 5000, allowProposedApi: true });
  const serialize = new SerializeAddon();
  term.loadAddon(serialize);
  for (const e of stream.events) {
    if (e.t === 'd') term.write(e.bytes);
    else {
      await new Promise((r) => term.write('', r));
      term.resize(e.cols, e.rows);
    }
  }
  await new Promise((r) => term.write('', r));
  return { term, serialize };
}
const nodeReplay = (m) => ({ data: m.serialize.serialize() });

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const [name, kArg] = process.argv.slice(2);
const k = Number(kArg ?? 10);
const stream = loadStream(path.join(ROOT, 'streams', `${name}.json`));
const bytes = stream.events.reduce((n, e) => n + (e.bytes?.length ?? 0), 0);

// 先暖身一次（讓 V8 JIT 編好），再量
await feedMirror(stream);
const t0 = performance.now();
const reps = 5;
for (let i = 0; i < reps; i++) await feedMirror(stream);
const secs = (performance.now() - t0) / 1000;

globalThis.gc?.();
const before = process.memoryUsage();
const mirrors = [];
for (let i = 0; i < k; i++) mirrors.push(await feedMirror(stream));
globalThis.gc?.();
const after = process.memoryUsage();
const t1 = performance.now();
const snap = nodeReplay(mirrors[0]);
const snapMs = performance.now() - t1;
const mb = (x) => +(x / 1e6).toFixed(1);
console.log(
  JSON.stringify({
    stream: name,
    bytes,
    MBps: +((bytes * reps) / secs / 1e6).toFixed(2),
    mirrors: k,
    perMirrorMB: mb((after.rss - before.rss) / k),
    perMirrorHeapMB: mb((after.heapUsed + after.arrayBuffers - before.heapUsed - before.arrayBuffers) / k),
    snapshotMs: +snapMs.toFixed(1),
    snapshotBytes: snap.data.length,
  }),
);
