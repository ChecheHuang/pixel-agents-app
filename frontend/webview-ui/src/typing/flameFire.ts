/** 打字火焰的計算：打字速度換成火勢，火勢換成一格一格的熱度。都是純函式，亂數由外面給。 */

/** 每敲一下加多少火勢；配上衰減，每秒 10 鍵左右燒到最旺，每秒 2 鍵只有小火。 */
const HEAT_PER_KEY = 0.22;
/** 火勢每秒衰減的速率（指數）：從最旺到熄大約 1.5 秒。 */
const COOLING_PER_SEC = 2.2;
/** 火勢低於這個值就當作熄了，不再添柴。 */
const EMBER_LEVEL = 0.03;
const MS_PER_SEC = 1000;

export const FLAME_ROWS = 10;
/** 最旺時火源的熱度；每往上一列平均少 1，所以熱度約等於火焰有幾格高。 */
const MAX_HEAT = 12;
/** 剛點著時火源的熱度，再小就看不出是火。 */
const MIN_HEAT = 3;

/** 火勢（0～1）在這段時間後剩多少。 */
export function cooledLevel({ level, elapsedMs }: { level: number; elapsedMs: number }): number {
  const cooled = level * Math.exp((-COOLING_PER_SEC * Math.max(0, elapsedMs)) / MS_PER_SEC);
  return cooled < EMBER_LEVEL ? 0 : cooled;
}

/** 敲一下之後的火勢。 */
export function stokedLevel(level: number): number {
  return Math.min(1, level + HEAT_PER_KEY);
}

/** 一片火：每格的熱度，由上到下、由左到右；最後一列是火源。 */
export interface Fire {
  cols: number;
  cells: Uint8Array;
}

export function coldFire(cols: number): Fire {
  return { cols, cells: new Uint8Array(cols * FLAME_ROWS) };
}

export function isFireOut(fire: Fire): boolean {
  return fire.cells.every((heat) => heat === 0);
}

/**
 * 往下一格動畫：火源依火勢添柴，其他每格取下面那格（左右隨機偏一格）減掉一點熱度。
 * 火勢是 0 時火源也是 0，冷的往上推，最多 FLAME_ROWS 步一定全熄。
 */
export function nextFire({
  fire,
  level,
  random,
}: {
  fire: Fire;
  level: number;
  random: () => number;
}): Fire {
  const { cols, cells } = fire;
  const sourceStart = cols * (FLAME_ROWS - 1);
  const sourceHeat = level === 0 ? 0 : MIN_HEAT + level * (MAX_HEAT - MIN_HEAT);
  const next = cells.map((_, index) => {
    // 火源有深有淺，火舌才會高低不一
    if (index >= sourceStart) return Math.round(sourceHeat * (0.5 + random() * 0.5));
    const col = index % cols;
    const drift = Math.floor(random() * 3) - 1;
    const fromCol = Math.min(cols - 1, Math.max(0, col + drift));
    const below = cells[index - col + cols + fromCol];
    return Math.max(0, below - Math.floor(random() * 3));
  });
  return { cols, cells: next };
}

type Rgba = readonly [red: number, green: number, blue: number, alpha: number];
/** 熱度 0（透明）到最熱：暗紅、橘、黃、近白。底下是終端機上方的按鈕，所以留一點透明。 */
const HEAT_COLORS: readonly Rgba[] = [
  [0, 0, 0, 0],
  [110, 20, 20, 120],
  [160, 32, 20, 170],
  [200, 52, 20, 200],
  [226, 80, 22, 215],
  [240, 112, 28, 225],
  [248, 144, 36, 230],
  [252, 176, 48, 230],
  [255, 204, 72, 230],
  [255, 224, 110, 235],
  [255, 238, 160, 235],
  [255, 247, 205, 240],
  [255, 252, 235, 240],
];

/** 換成畫布用的像素（RGBA，一格一點）。 */
export function firePixels(fire: Fire): Uint8ClampedArray<ArrayBuffer> {
  const pixels = new Uint8ClampedArray(fire.cells.length * 4);
  fire.cells.forEach((heat, index) => pixels.set(HEAT_COLORS[heat], index * 4));
  return pixels;
}
