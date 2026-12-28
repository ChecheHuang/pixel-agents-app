// 字形貼圖頁合併的回歸測試頁（由 run.mjs 打包後在無頭瀏覽器裡跑，說明見 README.md）。
// mode=fix：用工坊真正的 gpuRenderer.ts；mode=upstream：只掛 xterm 的 WebglAddon，看上游的問題還在不在。
import '@xterm/xterm/css/xterm.css';

import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal } from '@xterm/xterm';

import { gpuRenderer } from '../../src/terminal/gpuRenderer.ts';

const params = new URLSearchParams(location.search);
const mode = params.get('mode') ?? 'fix';
// 26px 等於工坊的 13px 字放在 2 倍螢幕上：每個字的像素是 4 倍，貼圖頁很快就滿
const FONT_SIZE_PX = 26;
const ROWS = 12;
const COLS = 100;
const CHARS_PER_ROW = COLS / 2;
const CJK_START = 0x4e00;
const CJK_COUNT = 20900;
const TOTAL_CHARS = Number(params.get('chars') ?? 20000);
const ONE_ROW_UPDATES = 60;
const SAMPLE = '週一到週五每天早上開會，確認本週進度與下週計畫。這個檔案的編碼沒有問題。';

const frame = () => new Promise((resolve) => requestAnimationFrame(() => resolve()));
const write = (term, text) => new Promise((resolve) => term.write(text, resolve));
const screenOf = (charAt) =>
  '\x1b[H' +
  Array.from({ length: ROWS }, (_, row) =>
    Array.from({ length: CHARS_PER_ROW }, (_, column) => charAt(row * CHARS_PER_ROW + column)).join(
      '',
    ),
  ).join('\r\n');

const stats = { mode, merges: 0, renderersCreated: 0, staleFrames: 0, errors: [] };
addEventListener('error', (event) =>
  stats.errors.push(String(event.error?.stack ?? event.message).slice(0, 400)),
);

const openPane = (hostId) => {
  const term = new Terminal({
    fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, "DejaVu Sans Mono", monospace',
    fontSize: FONT_SIZE_PX,
    cols: COLS,
    rows: ROWS,
    allowTransparency: true,
    theme: { background: '#00000000', foreground: 'rgba(255, 255, 255, 0.9)' },
  });
  term.open(document.getElementById(hostId));
  if (mode === 'fix') gpuRenderer(term).attach();
  else term.loadAddon(new WebglAddon());
  return { hostId, term, pendingCapture: null, fullUpdates: 0, partialUpdates: 0 };
};

const addonOf = (pane) =>
  pane.term._addonManager._addons
    .map((entry) => entry.instance)
    .find((instance) => instance._renderer?._glyphRenderer);

const capture = (pane) => {
  const source = document.querySelector(
    `#${pane.hostId} .xterm-screen canvas:not(.xterm-link-layer)`,
  );
  const flat = document.createElement('canvas');
  flat.width = source.width;
  flat.height = source.height;
  const context = flat.getContext('2d');
  // 終端機的畫布是透明底：疊到黑底上再比
  context.fillStyle = '#000';
  context.fillRect(0, 0, flat.width, flat.height);
  context.drawImage(source, 0, 0);
  return context.getImageData(0, 0, flat.width, flat.height).data;
};

// 換了新的 renderer 就要重新掛：合併後工坊會整個重建
const watched = new WeakSet();
let isCountingMerge = false;
const watch = (pane) => {
  const addon = addonOf(pane);
  if (!addon || watched.has(addon)) return;
  watched.add(addon);
  stats.renderersCreated++;
  addon.onRemoveTextureAtlasCanvas(() => {
    // 一次合併會通知四次，共用快取的每個終端機各收到一輪
    if (isCountingMerge) return;
    isCountingMerge = true;
    stats.merges++;
    queueMicrotask(() => (isCountingMerge = false));
  });
  const renderer = addon._renderer;
  const glyphRenderer = renderer._glyphRenderer.value;
  const uploaded = [];
  const bind = glyphRenderer._bindAtlasPageTexture.bind(glyphRenderer);
  glyphRenderer._bindAtlasPageTexture = (gl, atlas, index) => {
    bind(gl, atlas, index);
    uploaded[index] = atlas.pages[index];
  };
  const render = glyphRenderer.render.bind(glyphRenderer);
  glyphRenderer.render = (model) => {
    render(model);
    // 畫完這一格：第 i 張 GPU 貼圖裝的還是不是現在第 i 頁的內容
    const atlas = glyphRenderer._atlas;
    if (atlas?.pages.some((page, index) => page.glyphs.length > 0 && uploaded[index] !== page))
      stats.staleFrames++;
    // 畫布的內容這一格結束就清掉，要在畫完的當下截
    if (!pane.pendingCapture) return;
    const resolve = pane.pendingCapture;
    pane.pendingCapture = null;
    resolve(capture(pane));
  };
  const updateModel = renderer._updateModel.bind(renderer);
  renderer._updateModel = (start, end) => {
    if (end - start + 1 === ROWS) pane.fullUpdates++;
    else pane.partialUpdates++;
    updateModel(start, end);
  };
};

const captureNextFrame = (pane) => {
  watch(pane);
  return new Promise((resolve) => {
    pane.pendingCapture = resolve;
    pane.term.refresh(0, ROWS - 1);
  });
};

const countDifferentPixels = (before, after) =>
  before.reduce(
    (count, value, k) =>
      k % 4 === 0 &&
      (value !== after[k] || before[k + 1] !== after[k + 1] || before[k + 2] !== after[k + 2])
        ? count + 1
        : count,
    0,
  );

// 每個終端機現在畫出來的，跟清掉字形快取後重畫的差幾個像素（0 才是對的）。
// 快取是共用的：要先把每個終端機現在的樣子都截好，再一起清，不然先清的那個會讓後面的畫錯
const differencesFromFreshRender = async (panes) => {
  const now = [];
  for (const pane of panes) now.push(await captureNextFrame(pane));
  panes.forEach((pane) => addonOf(pane).clearTextureAtlas());
  await frame();
  await frame();
  const different = [];
  for (const [index, pane] of panes.entries())
    different.push(countDifferentPixels(now[index], await captureNextFrame(pane)));
  return different;
};

// 只改一列（游標閃爍、轉圈圈那種更新）時，有沒有變成整面重算
const countFullUpdatesForOneRow = async (pane) => {
  await frame();
  watch(pane);
  pane.fullUpdates = 0;
  pane.partialUpdates = 0;
  for (let k = 0; k < ONE_ROW_UPDATES; k++) {
    await write(pane.term, `\x1b[3;1H${k % 10}`);
    await frame();
  }
  return { full: pane.fullUpdates, partial: pane.partialUpdates };
};

const main = async () => {
  const [busy, quiet] = [openPane('busy'), openPane('quiet')];
  await frame();
  // 第二個終端機放一面固定的字，之後都不動它：兩個終端機共用同一份字形快取
  await write(
    quiet.term,
    screenOf((k) => (SAMPLE + SAMPLE)[k % (SAMPLE.length * 2)]),
  );
  await frame();

  for (let offset = 0; offset < TOTAL_CHARS; offset += CHARS_PER_ROW * ROWS) {
    watch(busy);
    watch(quiet);
    await write(
      busy.term,
      screenOf((k) => String.fromCodePoint(CJK_START + ((offset + k) % CJK_COUNT))),
    );
    await frame();
    await frame();
  }
  await write(busy.term, '\x1b[2J' + screenOf((k) => (SAMPLE + SAMPLE)[k % (SAMPLE.length * 2)]));
  await frame();
  await frame();

  const atlas = addonOf(busy)._renderer._charAtlas;
  const megabytes =
    atlas.pages.reduce((sum, page) => sum + page.canvas.width * page.canvas.height * 4, 0) /
    1048576;
  const atlasPageSizes = atlas.pages.map((page) => page.canvas.width);
  const oneRowUpdates = await countFullUpdatesForOneRow(busy);
  const [busyDifferentPixels, quietDifferentPixels] = await differencesFromFreshRender([
    busy,
    quiet,
  ]);
  return {
    ...stats,
    atlasMegabytes: Math.round(megabytes),
    atlasPageSizes,
    oneRowUpdates,
    busyDifferentPixels,
    quietDifferentPixels,
  };
};

main()
  .catch((error) => ({ ...stats, errors: [...stats.errors, String(error?.stack ?? error)] }))
  .then((result) =>
    fetch(`/result?mode=${mode}`, { method: 'POST', body: JSON.stringify(result) }),
  );
