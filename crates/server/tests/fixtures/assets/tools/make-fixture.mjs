// 產生 assets 區塊的測試用素材資料夾（小量真素材＋各種色彩型態／位元深度／壞檔）。
// 用法：node make-fixture.mjs <pixel-agents 根目錄> <輸出資料夾（tests/fixtures/assets）>
// 會重建輸出資料夾底下的 bundled/ 與 external/。
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { createRequire } from 'node:module';

const [paRoot, outRoot] = process.argv.slice(2);
const require = createRequire(path.join(paRoot, 'package.json'));
const { PNG } = require('pngjs');
const realAssets = path.join(paRoot, 'dist', 'assets');

// 只清掉產生的兩個資料夾（同一層的參考值與本工具要留著）
for (const dir of ['bundled', 'external']) fs.rmSync(path.join(outRoot, dir), { recursive: true, force: true });
const bundled = path.join(outRoot, 'bundled', 'assets');
const ext = path.join(outRoot, 'external', 'assets');

function put(rel, data) {
  const p = path.join(rel);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, data);
}
function copy(from, to) {
  put(to, fs.readFileSync(from));
}

// ── 最小 PNG 編碼器（任意色彩型態與位元深度） ──
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, 'latin1'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(zlib.crc32(td) >>> 0);
  return Buffer.concat([len, td, crc]);
}
const SAMPLES = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
function encodePng({ width, height, colorType, bitDepth, pixel, palette, trns }) {
  const spp = SAMPLES[colorType];
  const rows = [];
  for (let y = 0; y < height; y++) {
    const samples = [];
    for (let x = 0; x < width; x++) samples.push(...pixel(x, y));
    let bytes;
    if (bitDepth === 16) {
      bytes = Buffer.alloc(samples.length * 2);
      samples.forEach((s, i) => bytes.writeUInt16BE(s, i * 2));
    } else if (bitDepth === 8) {
      bytes = Buffer.from(samples);
    } else {
      const bits = samples.length * bitDepth;
      bytes = Buffer.alloc(Math.ceil(bits / 8));
      samples.forEach((s, i) => {
        const bit = i * bitDepth;
        bytes[bit >> 3] |= s << (8 - bitDepth - (bit & 7));
      });
    }
    rows.push(Buffer.concat([Buffer.from([0]), bytes]));
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = bitDepth;
  ihdr[9] = colorType;
  const parts = [Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr)];
  if (palette) parts.push(chunk('PLTE', Buffer.from(palette.flat())));
  if (trns) parts.push(chunk('tRNS', trns));
  parts.push(chunk('IDAT', zlib.deflateSync(Buffer.concat(rows))));
  parts.push(chunk('IEND', Buffer.alloc(0)));
  void spp;
  return Buffer.concat(parts);
}
const u16 = (...vals) => {
  const b = Buffer.alloc(vals.length * 2);
  vals.forEach((v, i) => b.writeUInt16BE(v, i * 2));
  return b;
};
const EDGE16 = [0, 1, 127, 128, 129, 255, 256, 383, 384, 385, 0x7f80, 0x80ff, 0x8100, 0xfeff, 0xff00, 0xffff];

// ── 內建資料夾 ──
copy(path.join(realAssets, 'floors', 'floor_0.png'), path.join(bundled, 'floors', 'floor_0.png')); // RGB8
copy(path.join(realAssets, 'floors', 'floor_1.png'), path.join(bundled, 'floors', 'floor_1.png')); // 調色盤 8
put(path.join(bundled, 'floors', 'floor_2.png'), encodePng({ width: 16, height: 16, colorType: 0, bitDepth: 1, pixel: (x, y) => [(x + y) & 1], trns: u16(0) }));
put(path.join(bundled, 'floors', 'floor_3.png'), encodePng({ width: 16, height: 16, colorType: 0, bitDepth: 4, pixel: (x, y) => [(x + y * 3) & 15] }));
put(path.join(bundled, 'floors', 'floor_4.png'), encodePng({ width: 16, height: 16, colorType: 4, bitDepth: 16, pixel: (x, y) => [EDGE16[x], EDGE16[y]] }));
put(path.join(bundled, 'floors', 'floor_5.png'), encodePng({ width: 16, height: 16, colorType: 6, bitDepth: 16, pixel: (x, y) => [EDGE16[x], EDGE16[y], EDGE16[(x + y) & 15], EDGE16[(x * 3 + y) & 15]] }));
put(path.join(bundled, 'floors', 'floor_6.png'), encodePng({ width: 16, height: 16, colorType: 3, bitDepth: 2, pixel: (x, y) => [(x + y) & 3], palette: [[10, 20, 30], [40, 50, 60], [70, 80, 90], [255, 0, 1]], trns: Buffer.from([0, 128]) }));
put(path.join(bundled, 'floors', 'floor_7.png'), encodePng({ width: 16, height: 16, colorType: 2, bitDepth: 16, pixel: (x, y) => [EDGE16[x], EDGE16[y], 0x1234], trns: u16(EDGE16[3], EDGE16[4], 0x1234) }));
put(path.join(bundled, 'floors', 'floor_8.png'), encodePng({ width: 16, height: 16, colorType: 2, bitDepth: 8, pixel: (x, y) => [x * 16, y * 16, 7], trns: u16(16, 32, 7) }));
put(path.join(bundled, 'floors', 'floor_9.png'), encodePng({ width: 16, height: 16, colorType: 3, bitDepth: 8, pixel: (x, y) => [(x + y * 16) & 255], palette: Array.from({ length: 256 }, (_, i) => [i, 255 - i, (i * 7) & 255]), trns: Buffer.from(Array.from({ length: 256 }, (_, i) => (i * 13) & 255)) }));
copy(path.join(realAssets, 'floors', 'floor_1.png'), path.join(bundled, 'floors', 'FLOOR_10.PNG'));
const realFloor = fs.readFileSync(path.join(realAssets, 'floors', 'floor_0.png'));
put(path.join(bundled, 'floors', 'floor_11.png'), realFloor.subarray(0, Math.floor(realFloor.length / 2)));
put(path.join(bundled, 'floors', 'floor_12.png'), encodePng({ width: 8, height: 8, colorType: 6, bitDepth: 8, pixel: (x, y) => [x * 30, y * 30, 9, 255] }));
put(path.join(bundled, 'floors', 'floor_13.png'), encodePng({ width: 20, height: 16, colorType: 6, bitDepth: 8, pixel: (x, y) => [x * 12, y * 15, 3, x === 0 ? 1 : 254] }));
put(path.join(bundled, 'floors', 'floor_14.png'), Buffer.concat([realFloor, Buffer.alloc(4)]));
put(path.join(bundled, 'floors', 'floor_15.png'), encodePng({ width: 12, height: 24, colorType: 6, bitDepth: 8, pixel: (x, y) => [x * 20, y * 10, 5, 2] }));
{
  // IDAT 內容被改一個位元組 → CRC 錯
  const b = Buffer.from(realFloor);
  const idat = b.indexOf('IDAT');
  b[idat + 8] ^= 0xff;
  put(path.join(bundled, 'floors', 'floor_16.png'), b);
}
{
  // zlib 的 adler32 錯，但 chunk 的 CRC 重算過 → 只有檢查 adler32 的解碼器會拒絕
  const good = encodePng({ width: 16, height: 16, colorType: 6, bitDepth: 8, pixel: (x, y) => [x, y, 1, 255] });
  const idat = good.indexOf('IDAT');
  const len = good.readUInt32BE(idat - 4);
  const data = Buffer.from(good.subarray(idat + 4, idat + 4 + len));
  data[data.length - 1] ^= 0x55;
  const rebuilt = Buffer.concat([good.subarray(0, idat - 4), chunk('IDAT', data), good.subarray(idat + 4 + len + 4)]);
  put(path.join(bundled, 'floors', 'floor_17.png'), rebuilt);
}
{
  // pngjs 的行為（實測）：IDAT 的 CRC 錯 → 失敗；附屬 chunk 的 CRC 錯、不認得的附屬 chunk → 照讀；
  // 不認得的關鍵 chunk、沒有 IEND → 失敗
  const idat = realFloor.indexOf('IDAT');
  const len = realFloor.readUInt32BE(idat - 4);
  const badCrc = Buffer.from(realFloor);
  badCrc[idat + 4 + len] ^= 1;
  put(path.join(bundled, 'floors', 'floor_18.png'), badCrc);
  const iend = realFloor.indexOf('IEND') - 4;
  const insert = (c) => Buffer.concat([realFloor.subarray(0, iend), c, realFloor.subarray(iend)]);
  const text = chunk('tEXt', Buffer.from('a\0b'));
  text[text.length - 1] ^= 1;
  put(path.join(bundled, 'floors', 'floor_19.png'), insert(text));
  put(path.join(bundled, 'floors', 'floor_20.png'), insert(chunk('zzZz', Buffer.from('x'))));
  put(path.join(bundled, 'floors', 'floor_21.png'), insert(chunk('ZZZZ', Buffer.from('x'))));
  put(path.join(bundled, 'floors', 'floor_22.png'), realFloor.subarray(0, iend));
}
put(path.join(bundled, 'floors', 'floor_x.png'), realFloor); // 不符合 floor_N.png，忽略

copy(path.join(realAssets, 'walls', 'wall_0.png'), path.join(bundled, 'walls', 'wall_0.png'));
copy(path.join(realAssets, 'carpets', 'carpet_0.png'), path.join(bundled, 'carpets', 'carpet_2.png'));
copy(path.join(realAssets, 'carpets', 'carpet_1.png'), path.join(bundled, 'carpets', 'carpet_01.png'));

for (const dir of ['PC', 'BIN', 'SOFA']) {
  for (const f of fs.readdirSync(path.join(realAssets, 'furniture', dir))) {
    copy(path.join(realAssets, 'furniture', dir, f), path.join(bundled, 'furniture', dir, f));
  }
}
put(path.join(bundled, 'furniture', 'BROKEN_JSON', 'manifest.json'), '{ nope');
put(path.join(bundled, 'furniture', 'NO_MANIFEST', 'readme.txt'), 'no manifest here\n');
put(path.join(bundled, 'furniture', 'notadir.txt'), 'ignored\n');
put(
  path.join(bundled, 'furniture', 'EDGE', 'manifest.json'),
  JSON.stringify(
    {
      id: 'EDGE',
      name: '邊界 "測試"',
      category: 'desks',
      type: 'group',
      groupType: 'rotation',
      rotationScheme: '2-way',
      canPlaceOnWalls: true,
      backgroundTiles: 2,
      members: [
        { type: 'asset', id: 'EDGE_OUTSIDE', file: '../BIN/BIN.png', width: 16, height: 16, footprintW: 1, footprintH: 1, orientation: 'front' },
        { type: 'asset', id: 'EDGE_MISSING', file: 'MISSING.png', width: 16, height: 16, footprintW: 1, footprintH: 1, frame: null },
        { type: 'asset', id: 'EDGE_TRUNC', file: 'TRUNC.png', width: 8, height: 4, footprintW: 1, footprintH: 1, mirrorSide: false },
        { type: 'asset', id: '42', file: 'TALL.png', width: 16, height: 16, footprintW: 1, footprintH: 1, orientation: 'back' },
        { type: 'asset', id: 'EDGE_INSIDE_DOTDOT', file: '../EDGE/TALL.png', width: 16, height: 32, footprintW: 1, footprintH: 2 },
        {
          type: 'group',
          groupType: 'state',
          orientation: 'side',
          state: 'off',
          members: [
            { type: 'group', groupType: 'animation', members: [{ type: 'asset', id: 'EDGE_ANIM', file: 'TALL.png', width: 16, height: 32, footprintW: 1, footprintH: 2, frame: 3 }] },
            { type: 'asset', id: 'EDGE_ON', file: 'TALL.png', width: 16, height: 32, footprintW: 1, footprintH: 2, state: 'on', orientation: '' },
          ],
        },
        { type: 'group', groupType: 'animation', orientation: 'left', members: [{ type: 'asset', id: 'EDGE_ANIM2', file: 'TALL.png', width: 16, height: 32, footprintW: 1, footprintH: 2 }] },
        { type: 'group', groupType: 'other', orientation: 'up', members: [{ type: 'asset', id: '7', file: 'TALL.png', width: 16, height: 32, footprintW: 1, footprintH: 2 }] },
      ],
    },
    null,
    2,
  ),
);
copy(path.join(realAssets, 'furniture', 'PC', 'PC_BACK.png'), path.join(bundled, 'furniture', 'EDGE', 'TALL.png'));
put(path.join(bundled, 'furniture', 'EDGE', 'TRUNC.png'), realFloor.subarray(0, 40));
put(
  path.join(bundled, 'furniture', 'SINGLE', 'manifest.json'),
  JSON.stringify({ id: 'SINGLE', name: 'Single', category: 'misc', type: 'asset', canPlaceOnWalls: false, width: 16, height: 16, footprintW: 1, footprintH: 1 }),
);
copy(path.join(realAssets, 'furniture', 'BIN', 'BIN.png'), path.join(bundled, 'furniture', 'SINGLE', 'SINGLE.png'));
put(
  path.join(bundled, 'furniture', 'BADMEMBERS', 'manifest.json'),
  JSON.stringify({ id: 'BADMEMBERS', name: 'x', category: 'misc', type: 'group', groupType: 'rotation', canPlaceOnWalls: false }),
);

copy(path.join(realAssets, 'pets', 'claudio', 'manifest.json'), path.join(bundled, 'pets', 'claudio', 'manifest.json'));
copy(path.join(realAssets, 'pets', 'claudio', 'pet.png'), path.join(bundled, 'pets', 'claudio', 'pet.png'));
put(path.join(bundled, 'pets', 'zz_badsize', 'manifest.json'), JSON.stringify({ id: 'bad', name: 'Bad Size' }));
put(path.join(bundled, 'pets', 'zz_badsize', 'pet.png'), realFloor);
put(path.join(bundled, 'pets', 'noname', 'manifest.json'), JSON.stringify({ id: 'noname' }));
put(path.join(bundled, 'pets', 'noname', 'pet.png'), realFloor);
put(path.join(bundled, 'pets', 'missingpng', 'manifest.json'), JSON.stringify({ id: 'm', name: 'M' }));
put(path.join(bundled, 'pets', 'Upper', 'manifest.json'), JSON.stringify({ id: 'u', name: 'Upper first' }));
copy(path.join(realAssets, 'pets', 'gitcat', 'pet.png'), path.join(bundled, 'pets', 'Upper', 'pet.png'));

copy(path.join(realAssets, 'default-layout-1.json'), path.join(bundled, 'default-layout-1.json'));
put(path.join(bundled, 'default-layout-2.json'), '{"version":1,"cols":2,"rows":1,"tiles":[1,1],"furniture":[],"b":1,"10":"x","2":"y","nested":{"z":1,"3":2}}');
put(path.join(bundled, 'default-layout-x.json'), '{}');

// ── 外部資料夾 ──
const flat = PNG.sync.read(fs.readFileSync(path.join(paRoot, 'webview-ui', 'src', 'characters', 'art', 'body', 'flat.png')));
put(path.join(ext, 'characters', 'char_0.png'), PNG.sync.write(flat));
const bust = PNG.sync.read(fs.readFileSync(path.join(paRoot, 'webview-ui', 'src', 'characters', 'art', 'body', 'bust.png')));
const legacy = new PNG({ width: 112, height: 96 });
for (let y = 0; y < 96; y++) {
  for (let x = 0; x < 112; x++) {
    const s = (y * bust.width + x) * 4;
    const d = (y * 112 + x) * 4;
    // 讓兩個打字格不同，才看得出坐姿格是從哪裡抄的
    legacy.data[d] = bust.data[s];
    legacy.data[d + 1] = (bust.data[s + 1] + x) & 255;
    legacy.data[d + 2] = (bust.data[s + 2] + y) & 255;
    legacy.data[d + 3] = bust.data[s + 3] === 0 ? (x * 7 + y) & 255 : bust.data[s + 3];
  }
}
put(path.join(ext, 'characters', 'char_2.png'), PNG.sync.write(legacy));
const flatBuf = fs.readFileSync(path.join(ext, 'characters', 'char_0.png'));
put(path.join(ext, 'characters', 'Char_1.PNG'), flatBuf.subarray(0, 100));
put(path.join(ext, 'characters', 'char_10.png'), encodePng({ width: 64, height: 64, colorType: 6, bitDepth: 8, pixel: () => [1, 2, 3, 255] }));
copy(path.join(realAssets, 'pets', 'gitcat', 'manifest.json'), path.join(ext, 'pets', 'extpet', 'manifest.json'));
copy(path.join(realAssets, 'pets', 'gitcat', 'pet.png'), path.join(ext, 'pets', 'extpet', 'pet.png'));
put(
  path.join(ext, 'furniture', 'BIN', 'manifest.json'),
  JSON.stringify({ id: 'BIN', name: 'External bin', category: 'misc', type: 'asset', canPlaceOnWalls: false, canPlaceOnSurfaces: true, backgroundTiles: 0, width: 16, height: 16, footprintW: 1, footprintH: 1 }),
);
copy(path.join(realAssets, 'furniture', 'POT', 'POT.png'), path.join(ext, 'furniture', 'BIN', 'BIN.png'));
put(
  path.join(ext, 'furniture', 'NEWITEM', 'manifest.json'),
  JSON.stringify({ id: 'NEWITEM', name: 'New', category: 'decor', type: 'asset', file: 'pot.png', canPlaceOnWalls: false, width: 16, height: 16, footprintW: 1, footprintH: 1 }),
);
copy(path.join(realAssets, 'furniture', 'POT', 'POT.png'), path.join(ext, 'furniture', 'NEWITEM', 'pot.png'));
copy(path.join(realAssets, 'floors', 'floor_0.png'), path.join(ext, 'floors', 'floor_0.png'));
console.log('fixture written to', outRoot);
