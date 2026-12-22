// 隔離家目錄裡的檔案快照：server 寫了哪些檔、寫了什麼。
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

/** 內容會隨建置版本改變的檔案（hook 腳本本體）：只記「存在」，不記內容 */
const PRESENCE_ONLY = [/\.js$/i, /\.cjs$/i, /\.exe$/i];
/** 寫入中途的暫存檔：出現與否看時機，不記 */
const SKIPPED = [/\.tmp$/i];

function readEntry(file) {
  const name = path.basename(file);
  if (PRESENCE_ONLY.some((pattern) => pattern.test(name))) return { $present: true };
  const buffer = fs.readFileSync(file);
  const text = buffer.toString('utf8');
  if (name.endsWith('.json')) {
    try {
      return JSON.parse(text);
    } catch {
      return { $invalidJson: text };
    }
  }
  if (buffer.length <= 4096 && !text.includes('\u0000')) return { $text: text };
  return { $sha256: crypto.createHash('sha256').update(buffer).digest('hex').slice(0, 16), $bytes: buffer.length };
}

/**
 * dir 底下所有檔案（遞迴），key 是以 dir 為準、用 / 分隔的相對路徑，依字母排序。
 * 資料夾不存在就回 null（「沒有這個資料夾」本身也是要比的行為）。
 */
export function snapshotTree(dir) {
  if (!fs.existsSync(dir)) return null;
  const out = {};
  const walk = (current) => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (!SKIPPED.some((pattern) => pattern.test(entry.name))) {
        out[path.relative(dir, full).split(path.sep).join('/')] = readEntry(full);
      }
    }
  };
  walk(dir);
  return out;
}

/** 單一檔案：不存在回 null */
export function snapshotFile(file) {
  return fs.existsSync(file) ? readEntry(file) : null;
}

/** 把檔名裡的 <pid>-<port>.json 這種名字換掉（server registry 的檔名） */
export function renameKeys(tree, rename) {
  if (!tree) return tree;
  return Object.fromEntries(Object.entries(tree).map(([key, value]) => [rename(key), value]));
}
