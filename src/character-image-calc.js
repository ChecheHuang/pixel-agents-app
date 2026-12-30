// 「從圖片轉角色」的純計算：去背 → 裁邊 → 縮到單格 → 限色 → 深色外框 → 排成角色圖（112×96）。
// 圖一律是 { width, height, data }（RGBA，跟 ImageData 一樣）。測試：node --test src/character-image-calc.test.js
(() => {
  const FRAME_W = 16;
  const FRAME_H = 32;
  const COLS = 7;
  const ROWS = 3;
  // 內容最大 14×23，加上外框後還放得進 16×32
  const BODY_W = 14;
  const BODY_H = 23;
  const OUTLINE = [34, 24, 40, 255];
  const OPAQUE = 128;

  const blank = ({ width, height }) => ({ width, height, data: new Uint8ClampedArray(width * height * 4) });
  const offsetOf = ({ width }, x, y) => (y * width + x) * 4;
  const pixelAt = (image, x, y) => {
    const at = offsetOf(image, x, y);
    return [image.data[at], image.data[at + 1], image.data[at + 2], image.data[at + 3]];
  };
  const put = (image, x, y, color) => {
    if (x >= 0 && y >= 0 && x < image.width && y < image.height) image.data.set(color, offsetOf(image, x, y));
  };
  const isSolid = (image, x, y) => x >= 0 && y >= 0 && x < image.width && y < image.height && image.data[offsetOf(image, x, y) + 3] >= OPAQUE;
  const gap = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

  // 本來就有透明背景的圖不動；否則從四邊往內，把跟左上角顏色相近、連在一起的區域挖掉（角色裡面的白色不會被挖）
  const removeBackground = ({ image, tolerance }) => {
    const { width, height } = image;
    const out = { width, height, data: new Uint8ClampedArray(image.data) };
    const corners = [[0, 0], [width - 1, 0], [0, height - 1], [width - 1, height - 1]];
    if (corners.some(([x, y]) => !isSolid(image, x, y))) return out;
    const key = pixelAt(image, 0, 0);
    const seen = new Uint8Array(width * height);
    const queue = [];
    const visit = (x, y) => {
      if (x < 0 || y < 0 || x >= width || y >= height || seen[y * width + x]) return;
      seen[y * width + x] = 1;
      if (gap(pixelAt(image, x, y), key) <= tolerance) queue.push([x, y]);
    };
    for (let x = 0; x < width; x += 1) [0, height - 1].forEach((y) => visit(x, y));
    for (let y = 0; y < height; y += 1) [0, width - 1].forEach((x) => visit(x, y));
    while (queue.length) {
      const [x, y] = queue.pop();
      out.data[offsetOf(out, x, y) + 3] = 0;
      visit(x - 1, y);
      visit(x + 1, y);
      visit(x, y - 1);
      visit(x, y + 1);
    }
    return out;
  };

  // 剩下內容的外接矩形；整張都空回 null
  const boundsOf = (image) => {
    const box = { left: image.width, top: image.height, right: -1, bottom: -1 };
    for (let y = 0; y < image.height; y += 1) {
      for (let x = 0; x < image.width; x += 1) {
        if (!isSolid(image, x, y)) continue;
        Object.assign(box, { left: Math.min(box.left, x), top: Math.min(box.top, y), right: Math.max(box.right, x), bottom: Math.max(box.bottom, y) });
      }
    }
    return box.right < 0 ? null : box;
  };

  // 中位切割：把顏色分成最多 count 群，每群取平均
  const paletteOf = ({ colors, count }) => {
    const spread = (group) => [0, 1, 2].map((channel) => {
      const values = group.map((color) => color[channel]);
      return { channel, range: values.reduce((a, b) => Math.max(a, b), 0) - values.reduce((a, b) => Math.min(a, b), 255) };
    }).sort((a, b) => b.range - a.range)[0];
    const groups = [colors];
    while (groups.length < count) {
      const widest = groups.map((group, index) => ({ index, ...spread(group) })).sort((a, b) => b.range - a.range)[0];
      if (!widest || widest.range === 0) break;
      const sorted = [...groups[widest.index]].sort((a, b) => a[widest.channel] - b[widest.channel]);
      // 切在中位數附近、數值有變化的地方，同一個顏色不會被拆成兩群
      const middle = sorted[sorted.length >> 1][widest.channel];
      const cut = sorted.findIndex((color) => color[widest.channel] >= (middle === sorted[0][widest.channel] ? middle + 1 : middle));
      groups.splice(widest.index, 1, sorted.slice(0, cut), sorted.slice(cut));
    }
    return groups.map((group) => [0, 1, 2].map((channel) => Math.round(group.reduce((sum, color) => sum + color[channel], 0) / group.length)));
  };
  const nearest = (palette, color) => palette.reduce((best, entry) => (gap(entry, color) < gap(best, color) ? entry : best));

  // 縮小時每格取最多的那個顏色（不取平均），邊緣才不會糊掉
  const shrink = ({ image, box, palette }) => {
    const sourceW = box.right - box.left + 1;
    const sourceH = box.bottom - box.top + 1;
    const scale = Math.min(BODY_W / sourceW, BODY_H / sourceH);
    const out = blank({ width: Math.max(1, Math.round(sourceW * scale)), height: Math.max(1, Math.round(sourceH * scale)) });
    const span = (index, size, total) => {
      const from = Math.floor((index * total) / size);
      return [from, Math.max(from + 1, Math.floor(((index + 1) * total) / size))];
    };
    for (let y = 0; y < out.height; y += 1) {
      for (let x = 0; x < out.width; x += 1) {
        const [x0, x1] = span(x, out.width, sourceW);
        const [y0, y1] = span(y, out.height, sourceH);
        const votes = new Map();
        let solid = 0;
        for (let sy = y0; sy < y1; sy += 1) {
          for (let sx = x0; sx < x1; sx += 1) {
            if (!isSolid(image, box.left + sx, box.top + sy)) continue;
            solid += 1;
            const color = nearest(palette, pixelAt(image, box.left + sx, box.top + sy));
            votes.set(color, (votes.get(color) ?? 0) + 1);
          }
        }
        if (solid * 2 < (x1 - x0) * (y1 - y0)) continue;
        const [color] = [...votes].sort((a, b) => b[1] - a[1])[0];
        put(out, x, y, [...color, 255]);
      }
    }
    return out;
  };

  // 四周加一圈深色外框：寬高各多 2
  const outlined = (image) => {
    const out = blank({ width: image.width + 2, height: image.height + 2 });
    for (let y = 0; y < out.height; y += 1) {
      for (let x = 0; x < out.width; x += 1) {
        const [sx, sy] = [x - 1, y - 1];
        if (isSolid(image, sx, sy)) put(out, x, y, pixelAt(image, sx, sy));
        else if ([[1, 0], [-1, 0], [0, 1], [0, -1]].some(([dx, dy]) => isSolid(image, sx + dx, sy + dy))) put(out, x, y, OUTLINE);
      }
    }
    return out;
  };

  // 七欄的動作：只有一張圖，用抬腳與上下點做出走路、打字、看書
  const POSES = [
    { lift: 'left' },
    {},
    { lift: 'right' },
    {},
    { dip: true },
    {},
    { dip: true },
  ];
  const LEG_ROWS = 3;
  const DIP_ROWS = 0.6;

  const paintPose = ({ sheet, body, originX, originY, lift, dip }) => {
    const left = originX + Math.floor((FRAME_W - body.width) / 2);
    const top = originY + FRAME_H - body.height;
    for (let y = 0; y < body.height; y += 1) {
      for (let x = 0; x < body.width; x += 1) {
        if (!isSolid(body, x, y)) continue;
        const isLeg = y >= body.height - LEG_ROWS && lift === (x < body.width / 2 ? 'left' : 'right');
        const isUpper = dip && y < body.height * DIP_ROWS;
        put(sheet, left + x, top + y + (isUpper ? 1 : 0) - (isLeg ? 1 : 0), pixelAt(body, x, y));
      }
    }
  };

  // 回傳角色圖；圖裡沒有內容（整張被當背景挖掉）回 null
  const sheetFrom = ({ image, tolerance, colorCount, hasOutline }) => {
    const cut = removeBackground({ image, tolerance });
    const box = boundsOf(cut);
    if (!box) return null;
    const colors = [];
    for (let y = box.top; y <= box.bottom; y += 1) {
      for (let x = box.left; x <= box.right; x += 1) if (isSolid(cut, x, y)) colors.push(pixelAt(cut, x, y));
    }
    const small = shrink({ image: cut, box, palette: paletteOf({ colors, count: colorCount }) });
    const body = hasOutline ? outlined(small) : small;
    const sheet = blank({ width: COLS * FRAME_W, height: ROWS * FRAME_H });
    for (let row = 0; row < ROWS; row += 1) {
      POSES.forEach((pose, col) => paintPose({ sheet, body, originX: col * FRAME_W, originY: row * FRAME_H, ...pose }));
    }
    return sheet;
  };

  const api = Object.freeze({ removeBackground, boundsOf, paletteOf, shrink, outlined, sheetFrom });
  if (typeof module !== 'undefined') module.exports = api;
  else window.__paCharacterImage = api;
})();
