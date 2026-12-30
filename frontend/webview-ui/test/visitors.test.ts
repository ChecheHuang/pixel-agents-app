import { describe, expect, it } from 'vitest';

import { CAT_LIE_SEC, PLANE_SEC } from '../src/constants.js';
import {
  catOverlay,
  comeIn,
  isOnCat,
  planeOverlay,
  shoo,
  stepCat,
} from '../src/office/engine/visitors.js';

const spot = { x: 100, y: 50 };
const door = { x: 0, y: 50 };

/** 推進到指定的狀態；null 是走掉了。 */
function until(cat: ReturnType<typeof comeIn> | null, phase: string | null) {
  let current = cat;
  for (let step = 0; step < 2000 && current && current.phase !== phase; step++) {
    current = stepCat(current, 0.05);
  }
  return current;
}

describe('貓咪訪客', () => {
  it('走到鍵盤趴下，時間到自己走掉', () => {
    const lying = until(comeIn({ spot, door }), 'lie')!;
    expect(lying).toMatchObject(spot);
    const leaving = stepCat(lying, CAT_LIE_SEC + 1)!;
    expect(leaving.phase).toBe('out');
    expect(until(leaving, null)).toBeNull();
  });

  it('點到牠才算數，趕走後就離場', () => {
    const lying = until(comeIn({ spot, door }), 'lie')!;
    expect(isOnCat(lying, { x: spot.x, y: spot.y - 5 })).toBe(true);
    expect(isOnCat(lying, { x: spot.x + 30, y: spot.y - 5 })).toBe(false);
    expect(shoo(lying).phase).toBe('out');
  });

  it('腳底貼在指定的位置上', () => {
    const lying = until(comeIn({ spot, door }), 'lie')!;
    const { sprite, x, y } = catOverlay(lying);
    expect([x + sprite[0].length / 2, y + sprite.length]).toEqual([spot.x, spot.y]);
  });
});

describe('紙飛機', () => {
  const from = { x: 10, y: 80 };
  const at = (elapsedSec: number, to: { x: number; y: number }) =>
    planeOverlay({ from, toId: 2, elapsedSec }, to);

  it('中途飛得比兩端高，最後到對方頭上', () => {
    const to = { x: 90, y: 80 };
    expect(at(PLANE_SEC / 2, to).y).toBeLessThan(at(0, to).y);
    expect(at(PLANE_SEC, to).x).toBeGreaterThan(at(0, to).x);
    expect(at(PLANE_SEC, to).y).toBe(at(0, to).y);
  });

  it('往左飛時機頭朝左', () => {
    const right = at(0, { x: 90, y: 80 }).sprite;
    const left = at(0, { x: -90, y: 80 }).sprite;
    expect(left).toEqual(right.map((row) => [...row].reverse()));
  });
});
