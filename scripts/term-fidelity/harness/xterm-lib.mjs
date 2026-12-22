// 比對工具的共用部分：用跟 Node 伺服器「完全一樣」的 @xterm/headless + addon-serialize，
// 餵錄好的串流、做出還原快照、在全新終端機上重播，再把終端機狀態逐格取出來比對。
//
// 套件直接從 fork 的 node_modules 載入（唯讀，不安裝任何東西）：預設是 repo 的 pixel-agents/ 子模組，
// 子模組沒裝套件（例如 git worktree）時用環境變數 PIXEL_AGENTS_DIR 指到裝好的那份。

import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** repo 根目錄（scripts/term-fidelity/harness 往上三層） */
export const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
export const FORK = process.env.PIXEL_AGENTS_DIR ?? path.join(REPO, 'pixel-agents');
const require = createRequire(path.join(FORK, 'package.json'));

/**
 * Rust server 的鏡像（crates/server/src/terminal/mirror.rs）產生的快照：跑 examples/term_snapshot。
 * 先建置：cargo build --release -p pixel-agents-server --example term_snapshot
 * 也可以用 TERM_SNAPSHOT_BIN 指定執行檔。
 */
export const RUST_BIN =
  process.env.TERM_SNAPSHOT_BIN ??
  path.join(REPO, 'target', 'release', 'examples', process.platform === 'win32' ? 'term_snapshot.exe' : 'term_snapshot');

export function rustSnapshot(file) {
  return JSON.parse(execFileSync(RUST_BIN, [file], { maxBuffer: 1 << 30, encoding: 'utf8' }));
}
const { Terminal } = require('@xterm/headless');
const { SerializeAddon } = require('@xterm/addon-serialize');

/** 跟 server/src/constants.ts 一致 */
export const MIRROR_SCROLLBACK = 5000;
const MOUSE_ENCODING_MODES = { SGR: '\x1b[?1006h', SGR_PIXELS: '\x1b[?1016h' };

/** 讀串流檔。server 的錄製開關（PIXEL_AGENTS_TERMINAL_RECORD_DIR）錄到一半的檔案少了結尾 `]}`，自己補上。 */
export function loadStream(file) {
  const text = fs.readFileSync(file, 'utf8');
  let s;
  try {
    s = JSON.parse(text);
  } catch {
    s = JSON.parse(`${text}]}`);
  }
  return {
    ...s,
    events: s.events.map((e) =>
      e.t === 'd' ? { t: 'd', bytes: Buffer.from(e.b64, 'base64') } : e,
    ),
  };
}

function newTerminal(cols, rows) {
  return new Terminal({ cols, rows, scrollback: MIRROR_SCROLLBACK, allowProposedApi: true });
}

const writeAsync = (term, data) => new Promise((resolve) => term.write(data, resolve));

/**
 * 伺服器端鏡像：照順序餵資料與改大小。
 * 注意：真正的 ptySessionManager 收到 resize 時是「立刻」改鏡像大小，前面還沒解析完的位元組
 * 會用新大小解析；這裡每次 resize 前先等寫入完成，代表「理想的」鏡像（=真相）。
 */
export async function feedMirror(stream) {
  const term = newTerminal(stream.cols, stream.rows);
  const titles = [];
  term.onTitleChange((t) => titles.push(t));
  const serialize = new SerializeAddon();
  term.loadAddon(serialize);
  for (const e of stream.events) {
    if (e.t === 'd') await writeAsync(term, e.bytes);
    else term.resize(e.cols, e.rows);
  }
  await writeAsync(term, '');
  return { term, serialize, title: titles.at(-1) ?? null };
}

/** 跟 PtySession.replay() 完全一樣的輸出。 */
export function nodeReplay(mirror) {
  const enc = mirror.term._core?.coreMouseService?.activeEncoding;
  const data = mirror.serialize.serialize() + ((enc && MOUSE_ENCODING_MODES[enc]) ?? '');
  return { data, cols: mirror.term.cols, rows: mirror.term.rows };
}

/** 跟 TerminalPane.onReplay 一樣：新終端機先 resize 到快照大小，再寫 RIS + 快照。 */
export async function restore(replay) {
  const term = newTerminal(80, 24);
  term.resize(replay.cols, replay.rows);
  await writeAsync(term, `\x1bc${replay.data}`);
  await writeAsync(term, '');
  return term;
}

// ───────────── 取出終端機狀態 ─────────────

function colorOf(cell, fg) {
  if (fg ? cell.isFgDefault() : cell.isBgDefault()) return 'd';
  const c = fg ? cell.getFgColor() : cell.getBgColor();
  // P16 與 P256 畫起來一樣（38;5;1 與 31 是同一色），合併成 p
  if (fg ? cell.isFgPalette() : cell.isBgPalette()) return `p${c}`;
  return `#${c.toString(16).padStart(6, '0')}`;
}

function flagsOf(cell) {
  return (
    (cell.isBold() ? 'B' : '') +
    (cell.isDim() ? 'D' : '') +
    (cell.isItalic() ? 'I' : '') +
    (cell.isUnderline() ? 'U' : '') +
    (cell.isBlink() ? 'K' : '') +
    (cell.isInverse() ? 'R' : '') +
    (cell.isInvisible() ? 'H' : '') +
    (cell.isStrikethrough() ? 'S' : '') +
    (cell.isOverline() ? 'O' : '')
  );
}

function bufferState(buf, cols) {
  const lines = [];
  const cell = buf.getNullCell();
  for (let y = 0; y < buf.length; y++) {
    const line = buf.getLine(y);
    const cells = [];
    for (let x = 0; x < cols; x++) {
      line.getCell(x, cell);
      const ext = cell.extended;
      cells.push({
        ch: cell.getChars(),
        w: cell.getWidth(),
        fg: colorOf(cell, true),
        bg: colorOf(cell, false),
        fl: flagsOf(cell),
        // 擴充屬性：超連結、底線樣式／顏色（serialize 外掛不會還原，只拿來統計）
        link: ext?.urlId ? 1 : 0,
        ul: cell.isUnderline() ? (ext?.underlineStyle ?? 1) : 0,
      });
    }
    lines.push({ wrapped: line.isWrapped, cells });
  }
  return { length: buf.length, baseY: buf.baseY, cursorX: buf.cursorX, cursorY: buf.cursorY, lines };
}

export function extractState(term) {
  const core = term._core;
  const cur = core._inputHandler._curAttrData;
  const active = term.buffer.active.type;
  return {
    cols: term.cols,
    rows: term.rows,
    active,
    modes: { ...term.modes },
    cursorHidden: core.coreService.isCursorHidden,
    mouseEncoding: core.coreMouseService.activeEncoding,
    scrollRegion: [core.buffer.scrollTop, core.buffer.scrollBottom],
    savedCursor: [core.buffer.savedX, core.buffer.savedY],
    curAttr: `${colorOf(cur, true)}/${colorOf(cur, false)}/${flagsOf(cur)}`,
    normal: bufferState(term.buffer.normal, term.cols),
    alt: active === 'alternate' ? bufferState(term.buffer.alternate, term.cols) : null,
  };
}

// ───────────── 比對 ─────────────

const blank = (ch) => ch === '' || ch === ' ';

/**
 * 逐格比對兩個狀態（b 跟 a 比）。行對齊方式：從 buffer 底部往上對（畫面永遠在底部）。
 * 分類：
 *  - substantive：字、寬度、前景、背景、屬性不同（看得出來的差異）
 *  - cosmetic：只差在「null cell」vs「空白字元」（畫面一樣，複製文字時行尾空白可能不同）
 *  - wrap：isWrapped 不同（影響複製、連結偵測、之後改寬度的重排）
 *  - lost：超連結、底線樣式（兩邊 serialize 都不還原）
 */
export function diffStates(a, b) {
  const out = {
    cells: 0,
    substantive: 0,
    cosmetic: 0,
    wrap: 0,
    lostLinks: 0,
    lostUlStyle: 0,
    byKind: {},
    lengthA: a.normal.length,
    lengthB: b.normal.length,
    state: [],
    examples: [],
  };
  const st = (k, va, vb) => {
    if (JSON.stringify(va) !== JSON.stringify(vb)) out.state.push(`${k}: ${JSON.stringify(va)} → ${JSON.stringify(vb)}`);
  };
  st('size', [a.cols, a.rows], [b.cols, b.rows]);
  st('activeBuffer', a.active, b.active);
  for (const k of Object.keys(a.modes)) st(`modes.${k}`, a.modes[k], b.modes[k]);
  st('cursorHidden', a.cursorHidden, b.cursorHidden);
  st('mouseEncoding', a.mouseEncoding, b.mouseEncoding);
  st('scrollRegion', a.scrollRegion, b.scrollRegion);
  st('curAttr', a.curAttr, b.curAttr);
  st('normal.length(scrollback+rows)', a.normal.length, b.normal.length);
  st('normal.cursor', [a.normal.cursorX, a.normal.cursorY], [b.normal.cursorX, b.normal.cursorY]);
  if (a.alt || b.alt) {
    st('alt.cursor', a.alt && [a.alt.cursorX, a.alt.cursorY], b.alt && [b.alt.cursorX, b.alt.cursorY]);
  }
  // savedCursor 只記錄不算分：Node 版也不還原 DECSC
  out.savedCursor = [a.savedCursor, b.savedCursor];

  const cmpBuf = (name, A, B) => {
    if (!A || !B) return;
    const n = Math.min(A.lines.length, B.lines.length);
    for (let i = 1; i <= n; i++) {
      const la = A.lines[A.lines.length - i];
      const lb = B.lines[B.lines.length - i];
      const row = A.lines.length - i - A.baseY; // 以畫面頂端為 0，負的是捲動區
      if (la.wrapped !== lb.wrapped) {
        out.wrap++;
        if (out.examples.length < 12) out.examples.push(`${name} row ${row}: wrapped ${la.wrapped}→${lb.wrapped}`);
      }
      for (let x = 0; x < la.cells.length; x++) {
        const ca = la.cells[x];
        const cb = lb.cells[x];
        out.cells++;
        if (ca.link && !cb.link) out.lostLinks++;
        if (ca.ul > 1 && cb.ul !== ca.ul) out.lostUlStyle++;
        const kinds = [];
        if (ca.ch !== cb.ch && !(blank(ca.ch) && blank(cb.ch))) kinds.push('char');
        if (ca.w !== cb.w) kinds.push('width');
        // 空白格的前景色看不到，只比背景
        if (ca.fg !== cb.fg && !(blank(ca.ch) && blank(cb.ch))) kinds.push('fg');
        if (ca.bg !== cb.bg) kinds.push('bg');
        if (ca.fl !== cb.fl && !(blank(ca.ch) && blank(cb.ch) && ca.fl.replace(/[BDIKH]/g, '') === cb.fl.replace(/[BDIKH]/g, ''))) kinds.push('flags');
        if (kinds.length) {
          out.substantive++;
          for (const k of kinds) out.byKind[k] = (out.byKind[k] ?? 0) + 1;
          if (out.examples.length < 12) {
            out.examples.push(
              `${name} row ${row} col ${x}: ${kinds.join('+')} ` +
                `${JSON.stringify(ca.ch)}w${ca.w} ${ca.fg}/${ca.bg}/${ca.fl} → ${JSON.stringify(cb.ch)}w${cb.w} ${cb.fg}/${cb.bg}/${cb.fl}`,
            );
          }
        } else if (ca.ch !== cb.ch) {
          out.cosmetic++;
        }
      }
    }
  };
  cmpBuf('normal', a.normal, b.normal);
  cmpBuf('alt', a.alt, b.alt);
  return out;
}

/** 一行文字（給報告看差在哪） */
export function lineText(state, buf, row) {
  const B = state[buf];
  const l = B.lines[B.baseY + row];
  return l ? l.cells.map((c) => (c.w === 0 ? '' : c.ch || ' ')).join('') : null;
}
