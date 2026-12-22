// 用 Node 版的 assetReload/assetLoader 載入素材，印出每則素材訊息的 sha256 與長度（JSON.stringify 的結果）。
// 用法（在 pixel-agents 根目錄）：HOME=<暫存> npx tsx <本檔> <pixel-agents 根目錄> <distRoot> [外部資料夾...] [--dump <資料夾>]
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
const dumpAt = args.indexOf('--dump');
const dumpDir = dumpAt >= 0 ? args[dumpAt + 1] : null;
const positional = dumpAt >= 0 ? args.slice(0, dumpAt) : args;
const [paRoot, distRoot, ...externalDirs] = positional;

const { buildAssetCache } = await import(pathToFileURL(path.join(paRoot, 'server', 'src', 'assetReload.ts')).href);

const t0 = performance.now();
const cache = await buildAssetCache(distRoot, externalDirs);
const loadMs = performance.now() - t0;

// 跟 clientMessageHandler.ts 的 handleWebviewReady 一樣組訊息
const t1 = performance.now();
const messages: Record<string, unknown>[] = [];
messages.push({ type: 'characterSpritesLoaded', characters: cache.characters.characters });
if (cache.pets) messages.push({ type: 'petSpritesLoaded', pets: cache.pets.pets, petNames: cache.pets.manifests.map((m: { name: unknown }) => m.name) });
if (cache.floorTiles) messages.push({ type: 'floorTilesLoaded', sprites: cache.floorTiles });
if (cache.wallTiles) messages.push({ type: 'wallTilesLoaded', sets: cache.wallTiles });
if (cache.carpetTiles) messages.push({ type: 'carpetTilesLoaded', sets: cache.carpetTiles });
if (cache.furniture) messages.push({ type: 'furnitureAssetsLoaded', catalog: cache.furniture.catalog, sprites: Object.fromEntries(cache.furniture.sprites) });
const json = messages.map((m) => JSON.stringify(m));
const serializeMs = performance.now() - t1;

const sha = (s: string) => crypto.createHash('sha256').update(s).digest('hex');
const out = {
  messages: messages.map((m, i) => ({ type: m.type, sha256: sha(json[i]), chars: json[i].length })),
  defaultLayout: cache.defaultLayout === null ? null : { sha256: sha(JSON.stringify(cache.defaultLayout)), chars: JSON.stringify(cache.defaultLayout).length },
  loadMs: Math.round(loadMs),
  serializeMs: Math.round(serializeMs),
  totalChars: json.reduce((n, s) => n + s.length, 0),
};
if (dumpDir) {
  fs.mkdirSync(dumpDir, { recursive: true });
  messages.forEach((m, i) => fs.writeFileSync(path.join(dumpDir, `${m.type}.json`), json[i]));
  fs.writeFileSync(path.join(dumpDir, 'defaultLayout.json'), JSON.stringify(cache.defaultLayout));
}
process.stderr.write(`loadMs=${out.loadMs} serializeMs=${out.serializeMs} totalChars=${out.totalChars}\n`);
console.log(JSON.stringify(out, null, 2));
