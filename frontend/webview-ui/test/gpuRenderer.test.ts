/**
 * 切到別的 agent 時，終端機的 GPU renderer 晚一點才放掉（terminal/gpuRenderer.ts）。
 *
 * Run with: npm test
 */

import assert from 'node:assert/strict';

import type { Terminal } from '@xterm/xterm';
import { afterEach, beforeEach, test, vi } from 'vitest';

const addons = vi.hoisted(() => ({
  created: 0,
  disposed: 0,
  mergePage: () => {},
  loseContext: () => {},
}));

vi.mock('../src/workshopHost.js', () => ({ isWorkshop: true }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    constructor() {
      addons.created += 1;
    }
    onContextLoss(listener: () => void) {
      addons.loseContext = listener;
    }
    onRemoveTextureAtlasCanvas(listener: () => void) {
      addons.mergePage = listener;
    }
    dispose() {
      addons.disposed += 1;
    }
  },
}));

async function openRenderer() {
  vi.stubGlobal('localStorage', { getItem: () => null });
  const { gpuRenderer } = await import('../src/terminal/gpuRenderer.js');
  const term = { element: {}, options: { cursorBlink: true }, loadAddon: () => {} };
  return gpuRenderer(term as unknown as Terminal);
}

beforeEach(() => {
  vi.useFakeTimers();
  // 「現在掛著 GPU 繪製的終端機」記在模組裡：每個測試拿一份新的，不受前一個測試留下的影響
  vi.resetModules();
  Object.assign(addons, { created: 0, disposed: 0, mergePage: () => {}, loseContext: () => {} });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test('藏起來後過一會兒才放掉，不是當下', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  gpu.detachOnceHidden();
  assert.equal(addons.disposed, 0);
  vi.runAllTimers();
  assert.equal(addons.disposed, 1);
});

test('放掉之前又切回來：沿用同一個，不重建', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  gpu.detachOnceHidden();
  gpu.attach();
  vi.runAllTimers();
  assert.equal(addons.created, 1);
  assert.equal(addons.disposed, 0);
});

test('終端機關掉時馬上放掉，之後不會再放一次', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  gpu.detachOnceHidden();
  gpu.detach();
  vi.runAllTimers();
  assert.equal(addons.disposed, 1);
});

test('字形貼圖頁合併後換一份新的字形快取：全部的終端機先放掉再重掛，一次合併通知好幾次也只做一次', async () => {
  const [first, second] = [await openRenderer(), await openRenderer()];
  first.attach();
  second.attach();
  Array.from({ length: 4 }).forEach(() => addons.mergePage());
  assert.equal(addons.disposed, 0);
  await Promise.resolve();
  assert.equal(addons.disposed, 2);
  assert.equal(addons.created, 4);
  first.detach();
  second.detach();
});

test('已經放掉的終端機不會因為別人的合併又被掛回來', async () => {
  const [shown, closed] = [await openRenderer(), await openRenderer()];
  shown.attach();
  closed.attach();
  closed.detach();
  addons.mergePage();
  await Promise.resolve();
  assert.equal(addons.created, 3);
  assert.equal(addons.disposed, 2);
  shown.detach();
});

test('剛藏起來、還沒放掉時遇到合併：時間到照樣放掉', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  gpu.detachOnceHidden();
  addons.mergePage();
  await Promise.resolve();
  assert.equal(addons.created, 2);
  vi.runAllTimers();
  assert.equal(addons.disposed, 2);
});

test('GPU 的繪圖 context 沒了：先放掉，過一會兒自己再掛一個新的', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  addons.loseContext();
  assert.equal(addons.disposed, 1);
  assert.equal(addons.created, 1);
  vi.runAllTimers();
  assert.equal(addons.created, 2);
  gpu.detach();
});

test('context 連續掉：重掛三次就不再試，等下次顯示', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  Array.from({ length: 5 }).forEach(() => {
    addons.loseContext();
    vi.runAllTimers();
  });
  assert.equal(addons.created, 4);
  gpu.attach();
  assert.equal(addons.created, 5);
  gpu.detach();
});

test('撐過一分鐘的 renderer 算正常：之後再掉，重新從第一次算起', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  Array.from({ length: 3 }).forEach(() => {
    addons.loseContext();
    vi.runAllTimers();
  });
  vi.advanceTimersByTime(61_000);
  addons.loseContext();
  vi.runAllTimers();
  assert.equal(addons.created, 5);
  gpu.detach();
});

test('context 掉了之後、重掛之前終端機關掉：不再掛', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  addons.loseContext();
  gpu.detach();
  vi.runAllTimers();
  assert.equal(addons.created, 1);
});
