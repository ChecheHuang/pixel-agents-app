// 關燈後閒著的角色趴著睡：不另外畫圖，拿坐著的那一格（閉眼版）把頭往下壓、往桌子那邊靠，
// 使用者自己捏的角色、衣服與像素修改都自動有睡姿。

import type { Character, SpriteData } from '../types.js';
import { Direction } from '../types.js';
import { getCharacterSprites } from './spriteData.js';

interface Slump {
  /** 這一列以上是頭（各方向的坐姿，頭的高度不同）。 */
  headRows: number;
  /** 頭往下壓幾個像素。 */
  drop: number;
  /** 頭往右靠幾個像素（負的是往左）。 */
  lean: number;
}

const SLUMP: Record<Direction, Slump> = {
  [Direction.DOWN]: { headRows: 22, drop: 5, lean: 0 },
  [Direction.UP]: { headRows: 16, drop: 4, lean: 0 },
  [Direction.RIGHT]: { headRows: 19, drop: 5, lean: 3 },
  [Direction.LEFT]: { headRows: 19, drop: 5, lean: -3 },
};

/** 頭壓下去、靠過去之後的圖。左右各多留 `lean` 的寬度，中心線不變（renderer 用寬度的一半對位）。 */
export function slumped({
  sprite,
  headRows,
  drop,
  lean,
}: Slump & { sprite: SpriteData }): SpriteData {
  const margin = Math.abs(lean);
  const width = sprite[0].length + margin * 2;
  return sprite.map((bodyRow, y) => {
    const headRow = y >= drop && y - drop < headRows ? sprite[y - drop] : null;
    return Array.from({ length: width }, (_, x) => {
      const head = headRow?.[x - margin - lean];
      if (head) return head;
      return y >= headRows ? (bodyRow[x - margin] ?? '') : '';
    });
  });
}

// 同一張坐姿圖每次都要拿到同一個物件：縮放後的圖以它為 key 快取（spriteCache.ts）
const cache = new WeakMap<SpriteData, SpriteData>();

/** 這個角色趴著睡的圖。 */
export function sleepingSprite({
  palette,
  repeat,
  dir,
}: Pick<Character, 'palette' | 'repeat' | 'dir'>): SpriteData {
  const seated = getCharacterSprites(palette, repeat, true).seated[dir];
  const cached = cache.get(seated);
  if (cached) return cached;
  const sprite = slumped({ sprite: seated, ...SLUMP[dir] });
  cache.set(seated, sprite);
  return sprite;
}
