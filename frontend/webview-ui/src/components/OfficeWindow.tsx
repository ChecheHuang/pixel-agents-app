/** 辦公室小窗：看終端機／檔案時，浮在角落看小人在幹嘛。可拖曳、放大、關掉。 */
import { useEffect, useRef, useState } from 'react';

import { renderFrame } from '../office/engine/renderer.js';
import { getOfficeState } from '../office/officeStateInstance.js';
import { TILE_SIZE, TileType } from '../office/types.js';
import { isPowerSaving } from '../workshopHost.js';
import { useOfficeWindowOn } from './officeExtras.js';
import type { Edges, Placement } from './officeWindowPlace.js';
import { OPACITY_LIMIT, parsePlacement, resizedPlacement } from './officeWindowPlace.js';
import { PixelIcon } from './ui/PixelIcon.js';

const PLACEMENT_KEY = 'pixel-agents-app:office-window-place';
// 四邊與四角的拖曳區：cursor 與位置
const HANDLES: { edges: Edges; className: string }[] = [
  { edges: { x: -1, y: 0 }, className: 'left-0 inset-y-0 w-6 cursor-ew-resize' },
  { edges: { x: 1, y: 0 }, className: 'right-0 inset-y-0 w-6 cursor-ew-resize' },
  { edges: { x: 0, y: -1 }, className: 'top-0 inset-x-0 h-4 cursor-ns-resize' },
  { edges: { x: 0, y: 1 }, className: 'bottom-0 inset-x-0 h-6 cursor-ns-resize' },
  { edges: { x: -1, y: -1 }, className: 'left-0 top-0 w-10 h-10 cursor-nwse-resize' },
  { edges: { x: 1, y: -1 }, className: 'right-0 top-0 w-10 h-10 cursor-nesw-resize' },
  { edges: { x: -1, y: 1 }, className: 'left-0 bottom-0 w-10 h-10 cursor-nesw-resize' },
  { edges: { x: 1, y: 1 }, className: 'right-0 bottom-0 w-10 h-10 cursor-nwse-resize' },
];
const ZOOM = 2;
const DRAW_MS = 125;
const SAVING_DRAW_MS = 600;

/** 有地板或牆的範圍（上面多留一格給牆面），小窗只畫這一塊，不留空白 */
function usedBounds({ tiles, cols, rows }: { tiles: number[]; cols: number; rows: number }) {
  const used = tiles.flatMap((tile, index) =>
    tile === TileType.VOID ? [] : [{ col: index % cols, row: Math.floor(index / cols) }],
  );
  if (used.length === 0) return { col: 0, row: 0, cols, rows };
  const col = Math.min(...used.map((t) => t.col));
  const row = Math.max(0, Math.min(...used.map((t) => t.row)) - 1);
  return {
    col,
    row,
    cols: Math.max(...used.map((t) => t.col)) - col + 1,
    rows: Math.max(...used.map((t) => t.row)) - row + 1,
  };
}

/** 整間辦公室畫進小窗的畫布（用 CSS 縮放） */
function drawOffice(canvas: HTMLCanvasElement) {
  const office = getOfficeState();
  const layout = office.getLayout();
  const bounds = usedBounds(layout);
  const tilePx = TILE_SIZE * ZOOM;
  const width = bounds.cols * tilePx;
  const height = bounds.rows * tilePx;
  // renderFrame 會先把整張地圖置中，這裡扣掉置中的位移，讓用得到的左上角對到畫布原點
  const panX = -bounds.col * tilePx - Math.floor((width - layout.cols * tilePx) / 2);
  const panY = -bounds.row * tilePx - Math.floor((height - layout.rows * tilePx) / 2);
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  const ctx = canvas.getContext('2d')!;
  ctx.imageSmoothingEnabled = false;
  renderFrame(
    ctx,
    width,
    height,
    office.tileMap,
    office.decor.length > 0 ? [...office.furniture, ...office.decor] : office.furniture,
    office.getCharacters(),
    ZOOM,
    panX,
    panY,
    undefined,
    undefined,
    layout.tileColors,
    layout.cols,
    layout.rows,
    layout.carpetTiles,
    layout.areas,
    layout.areaTiles,
    false,
    null,
    office.pets,
  );
}

export function OfficeWindow() {
  const isOn = useOfficeWindowOn();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [place, setPlace] = useState(() => parsePlacement(localStorage.getItem(PLACEMENT_KEY)));

  useEffect(() => {
    if (!isOn) return;
    let last = 0;
    const tick = () => {
      const now = performance.now();
      if (document.hidden || !canvasRef.current) return;
      if (now - last < (isPowerSaving() ? SAVING_DRAW_MS : 0)) return;
      last = now;
      drawOffice(canvasRef.current);
    };
    tick();
    const timer = window.setInterval(tick, DRAW_MS);
    return () => clearInterval(timer);
  }, [isOn]);

  if (!isOn) return null;

  const move = (next: Placement) => {
    setPlace(next);
    localStorage.setItem(PLACEMENT_KEY, JSON.stringify(next));
  };
  /** 按住拖曳：每次移動都從按下那一刻的位置算起 */
  const follow = (
    start: React.PointerEvent,
    next: (offset: { dx: number; dy: number }) => Placement,
  ) => {
    start.preventDefault();
    const onMove = (event: PointerEvent) =>
      move(next({ dx: event.clientX - start.clientX, dy: event.clientY - start.clientY }));
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };
  const startDrag = (start: React.PointerEvent) => {
    if ((start.target as Element).closest('button,input')) return;
    follow(start, ({ dx, dy }) => ({
      ...place,
      right: Math.max(0, place.right - dx),
      bottom: Math.max(0, place.bottom - dy),
    }));
  };
  const startResize = (edges: Edges) => (start: React.PointerEvent) => {
    const canvas = canvasRef.current;
    const aspect = canvas && canvas.width > 0 ? canvas.height / canvas.width : 1;
    follow(start, ({ dx, dy }) => resizedPlacement({ start: place, edges, dx, dy, aspect }));
  };
  const close = () =>
    (
      window as { __paOfficeFun?: { setSwitch: (s: { name: string; isOn: boolean }) => void } }
    ).__paOfficeFun?.setSwitch({ name: 'officeWindow', isOn: false });

  return (
    <div
      className="fixed z-40 bg-bg border-2 border-accent shadow-pixel"
      style={{
        right: place.right,
        bottom: place.bottom,
        width: place.width,
        opacity: place.opacity,
      }}
      data-testid="office-window"
    >
      <div
        className="flex items-center justify-between gap-4 px-6 cursor-move select-none touch-none"
        onPointerDown={startDrag}
      >
        <span className="text-xs text-text-muted">辦公室</span>
        <span className="flex items-center gap-4">
          <input
            type="range"
            className="w-48 cursor-pointer"
            min={OPACITY_LIMIT.min * 100}
            max={OPACITY_LIMIT.max * 100}
            value={Math.round(place.opacity * 100)}
            aria-label="小窗透明度"
            title="透明度"
            onChange={(event) => move({ ...place, opacity: Number(event.target.value) / 100 })}
          />
          <button
            type="button"
            className="bg-transparent border-0 text-text-muted cursor-pointer"
            aria-label="關閉辦公室小窗"
            onClick={close}
          >
            <PixelIcon name="close" scale={1} />
          </button>
        </span>
      </div>
      <canvas ref={canvasRef} className="block w-full [image-rendering:pixelated]" />
      {HANDLES.map(({ edges, className }) => (
        <div
          key={`${edges.x}${edges.y}`}
          className={`absolute touch-none ${className}`}
          data-resize={`${edges.x},${edges.y}`}
          onPointerDown={startResize(edges)}
        />
      ))}
    </div>
  );
}
