/**
 * 關燈（office/lights.ts、engine/night.ts、sprites/sleepingPose.ts）：閒著的角色回位子睡，
 * 在跑的亮桌燈，開燈後醒來。
 *
 * Run with: npm test
 */

import { afterEach, beforeAll, expect, test } from 'vitest';

import { shadeRuns } from '../src/office/engine/night.js';
import { OfficeState } from '../src/office/engine/officeState.js';
import type { LoadedAssetData } from '../src/office/layout/furnitureCatalog.js';
import { buildDynamicCatalog } from '../src/office/layout/furnitureCatalog.js';
import {
  areLightsOff,
  hasDeskLamp,
  isAsleep,
  subscribeLights,
  turnLightsOff,
  turnLightsOn,
} from '../src/office/lights.js';
import { slumped } from '../src/office/sprites/sleepingPose.js';
import type { OfficeLayout } from '../src/office/types.js';
import { TileType } from '../src/office/types.js';

beforeAll(() => {
  const chair: LoadedAssetData['catalog'][number] = {
    id: 'TEST_CHAIR',
    label: 'chair',
    category: 'chairs',
    width: 16,
    height: 16,
    footprintW: 1,
    footprintH: 1,
    isDesk: false,
  };
  buildDynamicCatalog({ catalog: [chair], sprites: { TEST_CHAIR: [['c']] } });
});
afterEach(turnLightsOn);

const layout: OfficeLayout = {
  version: 1,
  cols: 8,
  rows: 6,
  tiles: new Array<TileType>(48).fill(TileType.FLOOR_1),
  furniture: [{ uid: 'a', type: 'TEST_CHAIR', col: 1, row: 1 }],
};

function run(os: OfficeState, seconds: number): void {
  for (let t = 0; t < seconds; t += 1 / 30) os.update(1 / 30);
}

function officeWithAgent() {
  const os = new OfficeState(layout);
  os.addAgent(1);
  run(os, 3);
  return { os, ch: os.characters.get(1)! };
}

test('預設開燈；只有真的變了才通知', () => {
  expect(areLightsOff()).toBe(false);
  let calls = 0;
  const stop = subscribeLights(() => calls++);
  turnLightsOff();
  turnLightsOff();
  turnLightsOn();
  stop();
  turnLightsOff();
  expect(calls).toBe(2);
});

test('閒晃中的角色關燈後走回位子睡，一直睡到開燈', () => {
  const { os, ch } = officeWithAgent();
  os.setAgentActive(1, false);
  run(os, 1);
  expect(os.walkToTile(1, 6, 4)).toBe(true);
  run(os, 10);
  turnLightsOff();
  run(os, 15);
  const seat = os.seats.get(ch.seatId!)!;
  expect([ch.tileCol, ch.tileRow]).toEqual([seat.seatCol, seat.seatRow]);
  expect(isAsleep(ch)).toBe(true);
  run(os, 600);
  expect(isAsleep(ch)).toBe(true);
  turnLightsOn();
  expect(isAsleep(ch)).toBe(false);
  // 醒來先在位子上坐一會，之後才又起來閒晃
  run(os, 300);
  expect(isAsleep(ch)).toBe(false);
});

test('在跑的亮桌燈不睡；做完就睡、桌燈熄掉', () => {
  const { os, ch } = officeWithAgent();
  expect(hasDeskLamp(ch)).toBe(false);
  turnLightsOff();
  expect([hasDeskLamp(ch), isAsleep(ch)]).toEqual([true, false]);
  os.setAgentActive(1, false);
  run(os, 1);
  expect([hasDeskLamp(ch), isAsleep(ch)]).toEqual([false, true]);
});

test('明暗每一格剛好蓋一次；沒有燈就整列一段', () => {
  const size = { width: 128, height: 96 };
  const area = (runs: ReturnType<typeof shadeRuns>) =>
    runs.reduce((sum, { width, height }) => sum + width * height, 0);
  const dark = shadeRuns({ ...size, lamps: [] });
  expect(dark).toHaveLength(24);
  const lit = shadeRuns({
    ...size,
    lamps: [
      { x: 40, y: 40 },
      { x: 60, y: 40 },
    ],
  });
  expect([area(dark), area(lit)]).toEqual([128 * 96, 128 * 96]);
  expect(new Set(lit.map(({ level }) => level))).toEqual(new Set([0, 1, 2, 3]));
});

test('睡姿：頭往下壓、往前靠，蓋住身體，中心線不變', () => {
  const sprite = [['h'], ['b'], ['b']];
  expect(slumped({ sprite, headRows: 1, drop: 1, lean: 1 })).toEqual([
    ['', '', ''],
    ['', 'b', 'h'],
    ['', 'b', ''],
  ]);
});
