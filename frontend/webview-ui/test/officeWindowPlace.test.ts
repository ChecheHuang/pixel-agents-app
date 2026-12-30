/**
 * 辦公室小窗的大小與位置（src/components/officeWindowPlace.ts）。
 *
 * Run with: npm test
 */

import { expect, test } from 'vitest';

import {
  DEFAULT_PLACEMENT,
  parsePlacement,
  resizedPlacement,
} from '../src/components/officeWindowPlace.js';

const start = { right: 100, bottom: 100, width: 300, opacity: 1 };

test('拖左邊、上邊：往外拉變大，離右下的距離不變', () => {
  const left = resizedPlacement({ start, edges: { x: -1, y: 0 }, dx: -50, dy: 0, aspect: 0.5 });
  expect(left).toEqual({ ...start, width: 350 });
  const top = resizedPlacement({ start, edges: { x: 0, y: -1 }, dx: 0, dy: -20, aspect: 0.5 });
  expect(top).toEqual({ ...start, width: 340 });
});

test('拖右邊、下邊：左上角不動', () => {
  const right = resizedPlacement({ start, edges: { x: 1, y: 0 }, dx: 40, dy: 0, aspect: 0.5 });
  expect(right).toEqual({ ...start, width: 340, right: 60 });
  const bottom = resizedPlacement({ start, edges: { x: 0, y: 1 }, dx: 0, dy: 20, aspect: 0.5 });
  expect(bottom).toEqual({ ...start, width: 340, bottom: 80 });
});

test('大小有上下限；壞掉或舊版的存檔用得了', () => {
  const tiny = resizedPlacement({ start, edges: { x: -1, y: 0 }, dx: 999, dy: 0, aspect: 0.5 });
  expect(tiny.width).toBe(180);
  expect(parsePlacement('不是 JSON')).toEqual(DEFAULT_PLACEMENT);
  expect(parsePlacement('{"right":5,"bottom":6,"isBig":true}').width).toBe(DEFAULT_PLACEMENT.width);
  expect(parsePlacement('{"opacity":0}').opacity).toBe(1);
  expect(parsePlacement('{"opacity":0.1}').opacity).toBe(0.3);
});
