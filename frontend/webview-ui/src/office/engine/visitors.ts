/**
 * 辦公室裡短暫出現、不屬於任何角色的東西：交接時丟的紙飛機、偶爾來趴在鍵盤上的貓。
 * 全部是純計算，時間由 officeState.update 餵進來；畫面上沒有它們時不花任何成本。
 */

import {
  CAT_HOP_PX,
  CAT_HOP_SEC,
  CAT_LIE_SEC,
  CAT_SPEED_PX_PER_SEC,
  PLANE_ARC_PX,
  PLANE_HEAD_LIFT_PX,
  PLANE_SEC,
  SNORE_HEIGHT_PX,
  SNORE_RISE_PX,
  SNORE_SEC,
  VISITOR_COLORS,
} from '../../constants.js';
import type { SpriteData } from '../types.js';

/** 畫在場景上面的一張圖；x、y 是左上角（世界像素）。 */
export interface Overlay {
  sprite: SpriteData;
  x: number;
  y: number;
}

type Point = { x: number; y: number };

const spriteFrom = (rows: readonly string[], palette: Record<string, string>): SpriteData =>
  rows.map((row) => [...row].map((cell) => palette[cell] ?? ''));

const mirrored = (sprite: SpriteData): SpriteData => sprite.map((row) => [...row].reverse());

// 機頭朝右
const PLANE_RIGHT = spriteFrom(
  [
    'k...........',
    'kkk.........',
    '.kwwkk......',
    '.kwwwwkkk...',
    '..kwwwwwwkk.',
    '..kggggkkk..',
    '...kggk.....',
    '...kkk......',
  ],
  VISITOR_COLORS.plane,
);
const PLANE_LEFT = mirrored(PLANE_RIGHT);

// 橘貓；左右對稱，只寫左半邊
const CAT = spriteFrom(
  [
    '..k....',
    '.kpk...',
    '.kookkk',
    'kooooss',
    'koooooo',
    'koeeooo',
    'koeWooo',
    'kppoowk',
    'koooowW',
    '.ssooow',
    'koooooo',
    'kowwkoo',
    '.kkkkkk',
  ].map((half) => half + [...half].reverse().join('')),
  VISITOR_COLORS.cat,
);
const CAT_W = CAT[0].length;
const CAT_H = CAT.length;

// ── 紙飛機 ──────────────────────────────────────────────────────

export interface Plane {
  from: Point;
  toId: number;
  elapsedSec: number;
}

/** 飛到一半的畫法；`to` 是接手那位現在站的地方。 */
export function planeOverlay(plane: Plane, to: Point): Overlay {
  const progress = Math.min(1, plane.elapsedSec / PLANE_SEC);
  const x = plane.from.x + (to.x - plane.from.x) * progress;
  const y = plane.from.y + (to.y - plane.from.y) * progress;
  const lift = PLANE_HEAD_LIFT_PX + Math.sin(Math.PI * progress) * PLANE_ARC_PX;
  const sprite = to.x < plane.from.x ? PLANE_LEFT : PLANE_RIGHT;
  return { sprite, x: Math.round(x - sprite[0].length / 2), y: Math.round(y - lift) };
}

export const hasLanded = (plane: Plane): boolean => plane.elapsedSec >= PLANE_SEC;

// ── 貓 ──────────────────────────────────────────────────────────

/** x、y 是腳底中央。in：走進來；lie：趴著；out：走掉。 */
export interface Cat {
  phase: 'in' | 'lie' | 'out';
  x: number;
  y: number;
  spot: Point;
  /** 進場與離場的地方（地圖外側）。 */
  door: Point;
  elapsedSec: number;
}

export const comeIn = ({ spot, door }: { spot: Point; door: Point }): Cat => ({
  phase: 'in',
  ...door,
  spot,
  door,
  elapsedSec: 0,
});

export const shoo = (cat: Cat): Cat =>
  cat.phase === 'out' ? cat : { ...cat, phase: 'out', elapsedSec: 0 };

/** 推進一格；走出地圖就是 null。 */
export function stepCat(cat: Cat, dt: number): Cat | null {
  const elapsedSec = cat.elapsedSec + dt;
  if (cat.phase === 'lie') {
    return elapsedSec < CAT_LIE_SEC ? { ...cat, elapsedSec } : shoo(cat);
  }
  const target = cat.phase === 'in' ? cat.spot : cat.door;
  const distance = Math.hypot(target.x - cat.x, target.y - cat.y);
  const step = CAT_SPEED_PX_PER_SEC * dt;
  if (distance <= step) {
    return cat.phase === 'in' ? { ...cat, ...target, phase: 'lie', elapsedSec: 0 } : null;
  }
  const x = cat.x + ((target.x - cat.x) / distance) * step;
  const y = cat.y + ((target.y - cat.y) / distance) * step;
  return { ...cat, x, y, elapsedSec };
}

/** 走路是一跳一跳的；趴著每秒呼吸一下。 */
export function catOverlay(cat: Cat): Overlay {
  const bob =
    cat.phase === 'lie'
      ? -(Math.floor(cat.elapsedSec) % 2)
      : Math.abs(Math.sin((Math.PI * cat.elapsedSec) / CAT_HOP_SEC)) * CAT_HOP_PX;
  return { sprite: CAT, x: Math.round(cat.x - CAT_W / 2), y: Math.round(cat.y - CAT_H - bob) };
}

export const isOnCat = (cat: Cat, { x, y }: Point): boolean =>
  Math.abs(x - cat.x) <= CAT_W / 2 && y <= cat.y && y >= cat.y - CAT_H;

// ── 寵物打瞌睡的 z ──────────────────────────────────────────────

const ZZZ = spriteFrom(['zzzz', '..z.', '.z..', 'zzzz'], VISITOR_COLORS.snore);

/** 一個 z 從頭邊慢慢往上飄。 */
export function snoreOverlay(pet: Point, clockSec: number): Overlay {
  const rise = (clockSec % SNORE_SEC) / SNORE_SEC;
  return {
    sprite: ZZZ,
    x: Math.round(pet.x + 3),
    y: Math.round(pet.y - SNORE_HEIGHT_PX - rise * SNORE_RISE_PX),
  };
}
