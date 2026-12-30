// 關燈後的辦公室：整間變暗、工作中的座位有一圈桌燈、睡著的角色頭上有 z。
// 全部用 renderer 的繪圖指令（fillRect／drawImage）畫，沒有變化的那幾格 FrameRecorder 照樣不碰畫布。

import { DESK_LAMP_COLORS, NIGHT_DARK_COLOR, SNORE_COLOR } from '../../constants.js';
import { hasDeskLamp, isAsleep } from '../lights.js';
import { getCachedSprite } from '../sprites/spriteCache.js';
import type { Character, SpriteData } from '../types.js';
import { TILE_SIZE } from '../types.js';
import type { DrawTarget } from './frameRecorder.js';

/** 明暗以這麼大的方格為單位（世界像素），光圈才是像素風的階梯，不是平滑漸層。 */
const CELL_PX = 4;

/** 桌燈由內到外的每一圈：到燈的距離（世界像素）以內蓋什麼顏色。 */
const LAMP_RINGS = [
  { radius: 16, color: DESK_LAMP_COLORS[0] },
  { radius: 26, color: DESK_LAMP_COLORS[1] },
  { radius: 36, color: DESK_LAMP_COLORS[2] },
] as const;
const DARK_LEVEL = LAMP_RINGS.length;
const LAMP_REACH_PX = LAMP_RINGS[LAMP_RINGS.length - 1].radius;
/** 燈在角色腳底往上這麼多：大約是胸口、桌面的高度。 */
const LAMP_LIFT_PX = 6;

interface Point {
  x: number;
  y: number;
}

/** 一段明暗相同的方格（世界像素）；level 是 LAMP_RINGS 的第幾圈，DARK_LEVEL 是全暗。 */
export interface ShadeRun {
  x: number;
  y: number;
  width: number;
  height: number;
  level: number;
}

function levelAt({ x, y, lamps }: Point & { lamps: readonly Point[] }): number {
  const nearest = Math.min(...lamps.map((lamp) => Math.hypot(lamp.x - x, lamp.y - y)));
  const ring = LAMP_RINGS.findIndex(({ radius }) => nearest <= radius);
  return ring < 0 ? DARK_LEVEL : ring;
}

/** 一整張地圖的明暗，每一列把相同的相鄰方格併成一段；段與段不重疊，半透明才不會疊深。 */
export function shadeRuns({
  width,
  height,
  lamps,
}: {
  width: number;
  height: number;
  lamps: readonly Point[];
}): ShadeRun[] {
  const cols = Math.ceil(width / CELL_PX);
  const rows = Math.ceil(height / CELL_PX);
  return Array.from({ length: rows }, (_, row) => {
    const y = row * CELL_PX;
    const centerY = y + CELL_PX / 2;
    const rowLamps = lamps.filter((lamp) => Math.abs(lamp.y - centerY) <= LAMP_REACH_PX);
    const levels = rowLamps.length
      ? Array.from({ length: cols }, (_, col) =>
          levelAt({ x: (col + 0.5) * CELL_PX, y: centerY, lamps: rowLamps }),
        )
      : new Array<number>(cols).fill(DARK_LEVEL);
    const starts = levels.flatMap((level, col) => (level === levels[col - 1] ? [] : [col]));
    return starts.map((start, i) => ({
      x: start * CELL_PX,
      y,
      width: ((starts[i + 1] ?? cols) - start) * CELL_PX,
      height: CELL_PX,
      level: levels[start],
    }));
  }).flat();
}

// 坐著的角色不會動，燈的位置幾乎不變：跟上一次一樣就不重算
let lastShade: { key: string; runs: ShadeRun[] } | null = null;
function cachedShadeRuns(input: Parameters<typeof shadeRuns>[0]): ShadeRun[] {
  const key = JSON.stringify(input);
  if (lastShade?.key !== key) lastShade = { key, runs: shadeRuns(input) };
  return lastShade.runs;
}

const pixels = (rows: readonly string[]): SpriteData =>
  rows.map((row) => [...row].map((cell) => (cell === '#' ? SNORE_COLOR : '')));
/** 小 z 往右上飄成大 Z，兩格輪流。 */
const SNORE_FRAMES: readonly SpriteData[] = [
  pixels([
    '.........',
    '.........',
    '.........',
    '.........',
    '.........',
    '###......',
    '..#......',
    '.#.......',
    '#........',
    '###......',
  ]),
  pixels([
    '....#####',
    '.......#.',
    '......#..',
    '.....#...',
    '....#####',
    '.........',
    '###......',
    '.#.......',
    '###......',
    '.........',
  ]),
];
/** z 的左下角離角色的中心與腳底多遠（世界像素）：在趴下的頭的右上方。 */
const SNORE_RIGHT_PX = 5;
const SNORE_UP_PX = 17;
const SNORE_FRAME_MS = 1200;

/** 蓋在畫好的辦公室上面。 */
export function renderNight({
  ctx,
  canvas,
  map,
  offset,
  zoom,
  characters,
  now,
  isStill,
}: {
  ctx: DrawTarget;
  canvas: { width: number; height: number };
  map: { cols: number; rows: number };
  offset: Point;
  zoom: number;
  characters: readonly Character[];
  /** 毫秒，只用來決定 z 是哪一格。 */
  now: number;
  /** 省電模式：z 不動。 */
  isStill: boolean;
}): void {
  const width = map.cols * TILE_SIZE;
  const height = map.rows * TILE_SIZE;
  const lamps = characters.filter(hasDeskLamp).map(({ x, y }) => ({ x, y: y - LAMP_LIFT_PX }));
  // 縮放不是整數時邊界要落在整數像素，相鄰兩段用同一個邊界，中間才沒有縫、也不會疊深
  const toX = (x: number) => Math.round(offset.x + x * zoom);
  const toY = (y: number) => Math.round(offset.y + y * zoom);
  const fill = ({
    left,
    top,
    right,
    bottom,
  }: Record<'left' | 'top' | 'right' | 'bottom', number>) => {
    if (right > left && bottom > top) ctx.fillRect(left, top, right - left, bottom - top);
  };

  ctx.save();
  // 地圖外圍
  ctx.fillStyle = NIGHT_DARK_COLOR;
  const inner = { left: toX(0), top: toY(0), right: toX(width), bottom: toY(height) };
  fill({ left: 0, top: 0, right: canvas.width, bottom: inner.top });
  fill({ left: 0, top: inner.bottom, right: canvas.width, bottom: canvas.height });
  fill({ left: 0, top: inner.top, right: inner.left, bottom: inner.bottom });
  fill({ left: inner.right, top: inner.top, right: canvas.width, bottom: inner.bottom });
  for (const run of cachedShadeRuns({ width, height, lamps })) {
    ctx.fillStyle = run.level === DARK_LEVEL ? NIGHT_DARK_COLOR : LAMP_RINGS[run.level].color;
    fill({
      left: toX(run.x),
      top: toY(run.y),
      right: toX(run.x + run.width),
      bottom: toY(run.y + run.height),
    });
  }
  ctx.restore();

  const frame = isStill
    ? SNORE_FRAMES.length - 1
    : Math.floor(now / SNORE_FRAME_MS) % SNORE_FRAMES.length;
  const snore = SNORE_FRAMES[frame];
  for (const ch of characters.filter(isAsleep)) {
    ctx.drawImage(
      getCachedSprite(snore, zoom),
      toX(ch.x + SNORE_RIGHT_PX),
      toY(ch.y - SNORE_UP_PX - snore.length),
    );
  }
}
