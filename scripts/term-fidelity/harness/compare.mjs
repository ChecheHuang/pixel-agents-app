// 終端機鏡像的逼真度回歸測試：同一個串流
//   (truth) 餵給 @xterm/headless 的鏡像本身（= Node server 知道的畫面）
//   (node)  照 Node server 做 serialize → 新的 headless 終端機重播
//   (rust)  Rust server 的鏡像（crates/server/src/terminal/mirror.rs，經 examples/term_snapshot）的快照 → 新的 headless 終端機重播
// 再逐格比對（字、寬度、顏色、屬性、自動換行標記、游標、模式）。
//
// 先建置：cargo build --release -p pixel-agents-server --example term_snapshot
// 用法：node compare.mjs [串流名稱篩選]
// 環境變數：PIXEL_AGENTS_DIR（有裝 @xterm/headless 的 pixel-agents 資料夾）、TERM_SNAPSHOT_BIN（執行檔位置）
// 結果：../results/results.json、../results/summary.md；rust↔truth 比 expected.json 允許的差就 exit 1。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { diffStates, extractState, feedMirror, loadStream, nodeReplay, restore, rustSnapshot } from './xterm-lib.mjs';

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const filter = process.argv[2] ?? '';
const files = fs
  .readdirSync(path.join(ROOT, 'streams'))
  .filter((f) => f.endsWith('.json') && f.includes(filter))
  .sort();
/** 已知、可接受的差異（rust↔truth 的格數上限）；沒列的串流必須完全一致 */
const expected = JSON.parse(fs.readFileSync(path.join(ROOT, 'expected.json'), 'utf8'));

const isClean = (d) => d.substantive === 0 && d.wrap === 0 && d.state.length === 0;
const cell = (d) => (isClean(d) ? '✓' : `${d.substantive}格/${d.wrap}換行/${d.state.length}狀態`);

const results = [];
const regressions = [];
for (const f of files) {
  const file = path.join(ROOT, 'streams', f);
  const stream = loadStream(file);
  const mirror = await feedMirror(stream);
  const truth = extractState(mirror.term);
  const nodeSnap = nodeReplay(mirror);
  const nodeState = extractState(await restore(nodeSnap));
  const rust = rustSnapshot(file);
  const rustState = extractState(await restore(rust));
  const row = {
    stream: stream.name,
    bytes: stream.events.reduce((n, e) => n + (e.bytes?.length ?? 0), 0),
    resizes: stream.events.filter((e) => e.t === 'r').length,
    nodeSnapshotBytes: Buffer.byteLength(nodeSnap.data),
    rustSnapshotBytes: Buffer.byteLength(rust.data),
    rustFeedMs: +rust.feedMs.toFixed(2),
    rustSnapshotMs: +rust.snapshotMs.toFixed(2),
    identicalToNode: rust.data === nodeSnap.data,
    nodeVsTruth: diffStates(truth, nodeState),
    rustVsNode: diffStates(nodeState, rustState),
    rustVsTruth: diffStates(truth, rustState),
  };
  const allowed = expected[stream.name];
  const vs = row.rustVsTruth;
  const ok = allowed
    ? vs.substantive <= allowed.cells && vs.wrap === 0 && vs.state.length === 0
    : isClean(vs);
  if (!ok) regressions.push(stream.name);
  results.push(row);
  console.log(
    `${stream.name.padEnd(28)} node↔truth ${cell(row.nodeVsTruth).padEnd(14)} rust↔node ${(row.identicalToNode ? '=' : cell(row.rustVsNode)).padEnd(14)} rust↔truth ${cell(vs).padEnd(14)}${ok ? '' : ' ✗ 回歸'}`,
  );
}

fs.mkdirSync(path.join(ROOT, 'results'), { recursive: true });
fs.writeFileSync(path.join(ROOT, 'results', 'results.json'), JSON.stringify(results, null, 2));

let md = '# 終端機鏡像逼真度\n\n格式：不同的格數／isWrapped 不同的行數／狀態差異項數（✓ = 完全一致；「=」= 快照位元組跟 Node 一模一樣）\n\n';
md += '| 串流 | node↔truth | rust↔node | rust↔truth | rust 餵資料 ms | rust 快照 ms |\n|---|---|---|---|---|---|\n';
for (const r of results) {
  md += `| ${r.stream} | ${cell(r.nodeVsTruth)} | ${r.identicalToNode ? '=' : cell(r.rustVsNode)} | ${cell(r.rustVsTruth)} | ${r.rustFeedMs} | ${r.rustSnapshotMs} |\n`;
}
md += '\n## 細節\n';
for (const r of results) {
  md += `\n### ${r.stream}（${r.bytes} bytes，改大小 ${r.resizes} 次，快照 node ${r.nodeSnapshotBytes}／rust ${r.rustSnapshotBytes} bytes）\n\n`;
  for (const [label, d] of [
    ['node vs truth', r.nodeVsTruth],
    ['rust vs node', r.rustVsNode],
    ['rust vs truth', r.rustVsTruth],
  ]) {
    md += `- **${label}**：${cell(d)}${d.lostLinks ? `，超連結遺失 ${d.lostLinks} 格` : ''}${d.lostUlStyle ? `，底線樣式遺失 ${d.lostUlStyle} 格` : ''}\n`;
    for (const s of d.state) md += `  - 狀態 ${s}\n`;
    for (const x of d.examples.slice(0, 5)) md += `  - ${x}\n`;
  }
}
fs.writeFileSync(path.join(ROOT, 'results', 'summary.md'), md);
console.log('寫入 results/results.json、results/summary.md');
if (regressions.length > 0) {
  console.error(`回歸：${regressions.join(', ')}`);
  process.exit(1);
}
