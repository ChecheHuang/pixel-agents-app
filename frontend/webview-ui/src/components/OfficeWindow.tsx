/** 辦公室小窗：看終端機／檔案時，浮在角落看小人在幹嘛。可拖曳、放大、關掉。 */
import { useEffect, useRef, useState } from 'react';

import { renderFrame } from '../office/engine/renderer.js';
import { getOfficeState } from '../office/officeStateInstance.js';
import { TILE_SIZE } from '../office/types.js';
import { isPowerSaving } from '../workshopHost.js';
import { useOfficeWindowOn } from './officeExtras.js';
import { PixelIcon } from './ui/PixelIcon.js';

interface Placement {
  /** 離右邊、下面多遠 */
  right: number;
  bottom: number;
  isBig: boolean;
}

const PLACEMENT_KEY = 'pixel-agents-app:office-window-place';
const DEFAULT_PLACEMENT: Placement = { right: 16, bottom: 90, isBig: false };
const WIDTH_PX = { small: 260, big: 460 };
const ZOOM = 2;
const DRAW_MS = 125;
const SAVING_DRAW_MS = 600;

function readPlacement(): Placement {
  try {
    return {
      ...DEFAULT_PLACEMENT,
      ...(JSON.parse(localStorage.getItem(PLACEMENT_KEY) ?? '{}') as Partial<Placement>),
    };
  } catch {
    return DEFAULT_PLACEMENT;
  }
}

/** 整間辦公室畫進小窗的畫布（用 CSS 縮放） */
function drawOffice(canvas: HTMLCanvasElement) {
  const office = getOfficeState();
  const layout = office.getLayout();
  const width = layout.cols * TILE_SIZE * ZOOM;
  const height = layout.rows * TILE_SIZE * ZOOM;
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
    0,
    0,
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
  const [place, setPlace] = useState(readPlacement);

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
  const startDrag = (start: React.PointerEvent) => {
    if ((start.target as Element).closest('button')) return;
    start.preventDefault();
    const onMove = (event: PointerEvent) =>
      move({
        ...place,
        right: Math.max(0, place.right - (event.clientX - start.clientX)),
        bottom: Math.max(0, place.bottom - (event.clientY - start.clientY)),
      });
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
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
        width: place.isBig ? WIDTH_PX.big : WIDTH_PX.small,
      }}
      data-testid="office-window"
    >
      <div
        className="flex items-center justify-between gap-4 px-6 cursor-move select-none touch-none"
        onPointerDown={startDrag}
      >
        <span className="text-xs text-text-muted">辦公室</span>
        <span className="flex gap-4">
          <button
            type="button"
            className="bg-transparent border-0 text-text-muted cursor-pointer text-xs"
            aria-label={place.isBig ? '縮小' : '放大'}
            onClick={() => move({ ...place, isBig: !place.isBig })}
          >
            {place.isBig ? '⤡' : '⤢'}
          </button>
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
    </div>
  );
}
