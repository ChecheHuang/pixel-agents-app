/**
 * 切到別的 agent 時，終端機的 GPU renderer 晚一點才放掉（terminal/gpuRenderer.ts）。
 *
 * Run with: npm test
 */

import assert from 'node:assert/strict';

import type { Terminal } from '@xterm/xterm';
import { afterEach, beforeEach, test, vi } from 'vitest';

const addons = vi.hoisted(() => ({ created: 0, disposed: 0 }));

vi.mock('../src/workshopHost.js', () => ({ isWorkshop: true }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    constructor() {
      addons.created += 1;
    }
    onContextLoss() {}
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
  Object.assign(addons, { created: 0, disposed: 0 });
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
  assert.deepEqual(addons, { created: 1, disposed: 0 });
});

test('終端機關掉時馬上放掉，之後不會再放一次', async () => {
  const gpu = await openRenderer();
  gpu.attach();
  gpu.detachOnceHidden();
  gpu.detach();
  vi.runAllTimers();
  assert.equal(addons.disposed, 1);
});
