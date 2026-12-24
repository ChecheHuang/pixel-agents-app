/**
 * 看不到的終端機不重畫選取範圍（terminal/hiddenRender.ts）。
 *
 * Run with: npm test
 */

import assert from 'node:assert/strict';

import type { Terminal } from '@xterm/xterm';
import { test } from 'vitest';

import { skipSelectionRedrawWhileHidden } from '../src/terminal/hiddenRender.js';

type Point = [number, number] | undefined;

/** 長得像 xterm RenderService 的假物件，記下 renderer 被要求重畫選取幾次。 */
function fakeTerminal(isPaused: boolean) {
  const redraws: Array<[Point, Point, boolean]> = [];
  const service = {
    _isPaused: isPaused,
    _needsFullRefresh: false,
    _needsSelectionRefresh: false,
    _selectionState: {
      start: undefined as Point,
      end: undefined as Point,
      columnSelectMode: false,
    },
    handleSelectionChanged(start: Point, end: Point, columnSelectMode: boolean) {
      redraws.push([start, end, columnSelectMode]);
    },
  };
  const term = { _core: { _renderService: service } } as unknown as Terminal;
  return { term, service, redraws };
}

test('看得到的終端機照常重畫選取', () => {
  const { term, service, redraws } = fakeTerminal(false);
  skipSelectionRedrawWhileHidden(term);
  service.handleSelectionChanged([1, 2], [3, 2], false);
  assert.deepEqual(redraws, [[[1, 2], [3, 2], false]]);
  assert.equal(service._needsFullRefresh, false);
});

test('看不到時不重畫，只記下範圍，等回到畫面上再畫', () => {
  const { term, service, redraws } = fakeTerminal(true);
  skipSelectionRedrawWhileHidden(term);
  service.handleSelectionChanged([1, 2], [3, 2], true);
  assert.deepEqual(redraws, []);
  assert.deepEqual(service._selectionState, { start: [1, 2], end: [3, 2], columnSelectMode: true });
  assert.equal(service._needsSelectionRefresh, true);
  assert.equal(service._needsFullRefresh, true);

  // 回到畫面上之後又照常
  service._isPaused = false;
  service.handleSelectionChanged(undefined, undefined, false);
  assert.deepEqual(redraws, [[undefined, undefined, false]]);
});

test('xterm 內部長得不一樣就不動它', () => {
  const service = { handleSelectionChanged: () => {} };
  const original = service.handleSelectionChanged;
  skipSelectionRedrawWhileHidden({ _core: { _renderService: service } } as unknown as Terminal);
  assert.equal(service.handleSelectionChanged, original);
  skipSelectionRedrawWhileHidden({} as unknown as Terminal);
});
