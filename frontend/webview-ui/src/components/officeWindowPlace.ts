/** 辦公室小窗擺在哪、多大、多透明（純計算）。 */

export interface Placement {
  /** 離右邊、下面多遠 */
  right: number;
  bottom: number;
  width: number;
  /** 0.3～1 */
  opacity: number;
}

/** 拖的是哪一邊：-1＝左／上，1＝右／下，0＝這個方向不動 */
export interface Edges {
  x: -1 | 0 | 1;
  y: -1 | 0 | 1;
}

export const DEFAULT_PLACEMENT: Placement = { right: 16, bottom: 90, width: 260, opacity: 1 };
export const WIDTH_LIMIT = { min: 180, max: 900 };
export const OPACITY_LIMIT = { min: 0.3, max: 1 };

const clamp = ({ value, min, max }: { value: number; min: number; max: number }) =>
  Math.min(max, Math.max(min, value));

/**
 * 拖邊框改大小。高度跟著畫面比例走，所以上下拖也是換算成寬度；
 * 拖右邊或下邊時要同時改離右邊、下面的距離，另一邊才不會跟著跑。
 * `aspect` 是畫面的高除以寬。
 */
export function resizedPlacement({
  start,
  edges,
  dx,
  dy,
  aspect,
}: {
  start: Placement;
  edges: Edges;
  dx: number;
  dy: number;
  aspect: number;
}): Placement {
  const fromX = edges.x * dx;
  const fromY = (edges.y * dy) / aspect;
  // 拖角落時兩個方向都有值：照動得多的那個
  const delta = Math.abs(fromX) >= Math.abs(fromY) ? fromX : fromY;
  const width = clamp({ value: start.width + delta, ...WIDTH_LIMIT });
  const grown = width - start.width;
  return {
    ...start,
    width,
    right: edges.x === 1 ? Math.max(0, start.right - grown) : start.right,
    bottom: edges.y === 1 ? Math.max(0, start.bottom - grown * aspect) : start.bottom,
  };
}

/** 存著的設定（可能是舊版或壞掉的）整理成能用的 */
export function parsePlacement(text: string | null): Placement {
  try {
    const saved = JSON.parse(text ?? '{}') as Partial<Placement>;
    const merged = { ...DEFAULT_PLACEMENT, ...saved };
    return {
      right: Math.max(0, Number(merged.right) || 0),
      bottom: Math.max(0, Number(merged.bottom) || 0),
      width: clamp({ value: Number(merged.width) || DEFAULT_PLACEMENT.width, ...WIDTH_LIMIT }),
      opacity: clamp({ value: Number(merged.opacity) || 1, ...OPACITY_LIMIT }),
    };
  } catch {
    return DEFAULT_PLACEMENT;
  }
}
