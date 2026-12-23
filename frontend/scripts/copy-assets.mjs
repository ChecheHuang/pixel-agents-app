// 把素材（webview-ui/public/assets）複製到 dist/assets：工坊的 server 從這裡讀素材送給頁面，
// 打包腳本（scripts/build-server-bundle.py）也要 dist/webview 與 dist/assets 兩個資料夾。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const source = path.join(root, 'webview-ui', 'public', 'assets');
const target = path.join(root, 'dist', 'assets');

if (!fs.existsSync(source)) throw new Error(`找不到素材資料夾：${source}`);
fs.rmSync(target, { recursive: true, force: true });
fs.cpSync(source, target, { recursive: true });
console.log(`素材已複製到 ${target}`);
