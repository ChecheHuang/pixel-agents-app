// 除錯用：印出某個串流在「真相」與某個引擎重播後，內容不同的行（並排）。
// 用法：node debug-diff.mjs <串流名稱> <rust|node> [最多幾行]

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { extractState, feedMirror, loadStream, nodeReplay, restore, rustSnapshot } from './xterm-lib.mjs';

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const [name, engine, maxArg] = process.argv.slice(2);
const max = Number(maxArg ?? 10);
const file = path.join(ROOT, 'streams', `${name}.json`);
const mirror = await feedMirror(loadStream(file));
const truth = extractState(mirror.term);
const snap = engine === 'node' ? nodeReplay(mirror) : rustSnapshot(file);
const st = extractState(await restore(snap));
const text = (l) => (l ? (l.wrapped ? '↪' : ' ') + l.cells.map((c) => (c.w === 0 ? '' : c.ch || ' ')).join('') : '(none)');
for (const buf of ['normal', 'alt']) {
  const A = truth[buf];
  const B = st[buf];
  if (!A && !B) continue;
  console.log(`== ${buf}: truth length ${A?.length} cursor ${A?.cursorX},${A?.cursorY} | ${engine} length ${B?.length} cursor ${B?.cursorX},${B?.cursorY}`);
  if (!A || !B) continue;
  let shown = 0;
  const n = Math.max(A.lines.length, B.lines.length);
  for (let i = 1; i <= n && shown < max; i++) {
    const ta = text(A.lines[A.lines.length - i]);
    const tb = text(B.lines[B.lines.length - i]);
    if (ta !== tb) {
      shown++;
      console.log(`row ${A.lines.length - i - A.baseY}\n  T:${ta}\n  E:${tb}`);
    }
  }
}
