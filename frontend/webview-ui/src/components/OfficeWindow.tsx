/**
 * 辦公室小窗：看終端機／檔案時看小人在幹嘛。跟大畫面一樣有名字，可以點了開那個 agent、拎起來、摸寵物、趕貓。
 * 工坊裡（Windows、Mac）是獨立視窗（永遠在最上層，關掉它就是關掉開關）；
 * 開不出視窗、或不在工坊裡時，退回浮在工坊角落的小框，可拖曳、縮放。
 */
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

import { MAX_DELTA_TIME_SEC } from '../constants.js';
import { useDisplayNames } from '../hooks/useDisplayNames.js';
import { renderFrame } from '../office/engine/renderer.js';
import { getOfficeState } from '../office/officeStateInstance.js';
import type { ToolActivity } from '../office/types.js';
import { TILE_SIZE, TileType } from '../office/types.js';
import {
  isPowerSaving,
  isWorkshop,
  lockOfficeWindowAspect,
  showAgentInWorkshop,
} from '../workshopHost.js';
import { toggleOfficeWindow, useOfficeWindowOn } from './officeExtras.js';
import { forgetOfficeWindow, openOfficeWindow, rememberBounds } from './officePopOut.js';
import type { WindowLabel } from './officeWindowLabelData.js';
import { labelsOf } from './officeWindowLabelData.js';
import { OfficeWindowLabels } from './OfficeWindowLabels.js';
import type { Edges, Placement } from './officeWindowPlace.js';
import { OPACITY_LIMIT, parsePlacement, resizedPlacement } from './officeWindowPlace.js';
import { PixelIcon } from './ui/PixelIcon.js';

const PLACEMENT_KEY = 'pixel-agents-app:office-window-place';
// 四邊與四角的拖曳區：cursor 與位置。一半伸到視窗外面，才好抓
const HANDLES: { edges: Edges; className: string }[] = [
  { edges: { x: -1, y: 0 }, className: '-left-[8px] inset-y-0 w-[16px] cursor-ew-resize' },
  { edges: { x: 1, y: 0 }, className: '-right-[8px] inset-y-0 w-[16px] cursor-ew-resize' },
  { edges: { x: 0, y: -1 }, className: '-top-[8px] inset-x-0 h-[14px] cursor-ns-resize' },
  { edges: { x: 0, y: 1 }, className: '-bottom-[8px] inset-x-0 h-[16px] cursor-ns-resize' },
  { edges: { x: -1, y: -1 }, className: '-left-[8px] -top-[8px] size-[24px] cursor-nwse-resize' },
  { edges: { x: 1, y: -1 }, className: '-right-[8px] -top-[8px] size-[24px] cursor-nesw-resize' },
  { edges: { x: -1, y: 1 }, className: '-left-[8px] -bottom-[8px] size-[24px] cursor-nesw-resize' },
  { edges: { x: 1, y: 1 }, className: '-right-[8px] -bottom-[8px] size-[24px] cursor-nwse-resize' },
];
const ZOOM = 2;
const DRAW_MS = 66;
// Mac 只有工坊裡才有接手 window.open 的程式（office_window.rs）；開不出來（回 null）就退回工坊裡的小框
const CAN_POP_OUT =
  /Win/.test(navigator.platform) || (/Mac/.test(navigator.platform) && isWorkshop);
// 按下到放開移動不到這麼多（CSS 像素）算點一下，不是拖曳
const CLICK_SLOP_PX = 5;
const SAVING_DRAW_MS = 600;
const CLOSED_CHECK_MS = 500;

/** 「做完了還沒看」記在工坊的 card-callout.js */
type AppHost = Window & {
  __pixelAgentsApp?: {
    isUnseenDone?: (agentId: number) => boolean;
    markSeen?: (agentId: number) => void;
  };
};

declare global {
  interface Window {
    __paUiChanged?: () => void;
  }
}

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

/** 畫布上畫的那一塊在世界座標的左上角與寬度：跟著人的小怪獸和球（pets.js）照這個對位置。 */
const shownArea = () => {
  const { col, row, cols, rows } = usedBounds(getOfficeState().getLayout());
  return {
    left: col * TILE_SIZE,
    top: row * TILE_SIZE,
    width: cols * TILE_SIZE,
    height: rows * TILE_SIZE,
  };
};

/** 滑鼠位置換成辦公室裡的座標。 */
function worldAt(canvas: HTMLCanvasElement, clientX: number, clientY: number) {
  const rect = canvas.getBoundingClientRect();
  const { left, top, width } = shownArea();
  const toWorld = rect.width > 0 ? width / rect.width : 0;
  return { x: left + (clientX - rect.left) * toWorld, y: top + (clientY - rect.top) * toWorld };
}

/** 點在貓或寵物身上；什麼都沒點到回傳 false。 */
function touchAnimal({ x, y }: { x: number; y: number }): boolean {
  const office = getOfficeState();
  if (office.shooCatAt(x, y)) return true;
  const petId = office.getPetAt(x, y);
  if (petId === null) return false;
  office.pokePet(petId);
  if (office.pets.find((pet) => pet.id === petId)?.bubbleType) office.dismissPetBubble(petId);
  else office.showPetBubble(petId);
  return true;
}

/** 按住之後追著滑鼠，直到放開；`hasMoved` 代表拖過了、不算點一下。 */
function track(
  start: React.PointerEvent,
  {
    onMove,
    onUp,
  }: {
    onMove: (event: PointerEvent, offset: { dx: number; dy: number }) => void;
    onUp: (hasMoved: boolean) => void;
  },
) {
  start.preventDefault();
  let hasMoved = false;
  const move = (event: PointerEvent) => {
    const offset = { dx: event.clientX - start.clientX, dy: event.clientY - start.clientY };
    hasMoved ||= Math.hypot(offset.dx, offset.dy) > CLICK_SLOP_PX;
    if (hasMoved) onMove(event, offset);
  };
  // 彈出的視窗有自己的 window
  const host = (start.target as Node).ownerDocument!.defaultView!;
  const up = () => {
    host.removeEventListener('pointermove', move);
    host.removeEventListener('pointerup', up);
    onUp(hasMoved);
  };
  host.addEventListener('pointermove', move);
  host.addEventListener('pointerup', up);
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
    office.overlays(),
  );
}

export function OfficeWindow({
  onPick,
  agentTools,
  terminalAgentIds,
}: {
  onPick: (agentId: number) => void;
  agentTools: Record<number, ToolActivity[]>;
  terminalAgentIds: readonly number[] | null;
}) {
  const isOn = useOfficeWindowOn();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const names = useDisplayNames();
  const [labels, setLabels] = useState<WindowLabel[]>([]);
  const hoveredRef = useRef<number | null>(null);
  // 重畫的計時器讀最新的資料，不因為資料變了就重開計時器
  const labelData = useRef({ names, agentTools, terminalAgentIds });
  labelData.current = { names, agentTools, terminalAgentIds };
  const [popup, setPopup] = useState<ReturnType<typeof openOfficeWindow>>(null);
  const [isBlocked, setBlocked] = useState(false);
  const [place, setPlace] = useState(() => parsePlacement(localStorage.getItem(PLACEMENT_KEY)));

  useEffect(() => {
    if (!isOn) return;
    let last = 0;
    const tick = () => {
      const now = performance.now();
      if ((document.hidden && !popup) || !canvasRef.current) return;
      if (now - last < (isPowerSaving() ? SAVING_DRAW_MS : 0)) return;
      // app 收起來時大畫面的迴圈停了：彈出的視窗還在看，這裡接手推進
      if (document.hidden && last > 0) {
        getOfficeState().update(Math.min((now - last) / 1000, MAX_DELTA_TIME_SEC));
      }
      last = now;
      drawOffice(canvasRef.current);
      const next = labelsOf({
        office: getOfficeState(),
        area: shownArea(),
        hoveredId: hoveredRef.current,
        isUnseenDone: (id) => (window as AppHost).__pixelAgentsApp?.isUnseenDone?.(id) ?? false,
        ...labelData.current,
      });
      // 沒變就沿用舊的，React 不會重新 render
      setLabels((shown) => (JSON.stringify(shown) === JSON.stringify(next) ? shown : next));
    };
    tick();
    // 用看得到的那個視窗的計時器：app 收起來時，主畫面的會被瀏覽器放慢
    const host = popup ?? window;
    const timer = host.setInterval(tick, DRAW_MS);
    return () => host.clearInterval(timer);
  }, [isOn, popup]);

  // 開關開著就開獨立視窗；開不出來（回 null）退回工坊裡的小框
  useEffect(() => {
    if (!isOn || !CAN_POP_OUT) return;
    const opened = openOfficeWindow();
    setPopup(opened);
    setBlocked(!opened);
    if (!opened) return;
    window.__paUiChanged?.();
    const watch = window.setInterval(() => {
      // 使用者關掉視窗：開關跟著關
      if (opened.closed) toggleOfficeWindow(false);
      else rememberBounds(opened);
    }, CLOSED_CHECK_MS);
    return () => {
      clearInterval(watch);
      opened.close();
      forgetOfficeWindow();
      setPopup(null);
    };
  }, [isOn]);

  // 視窗只能等比例縮放：比例跟著辦公室格局走（格局改了、剛開時還沒載入，下一次重畫會帶到）
  const { width: areaWidth, height: areaHeight } = shownArea();
  useEffect(() => {
    if (popup && areaHeight > 0) lockOfficeWindowAspect?.(areaWidth / areaHeight);
  }, [popup, areaWidth, areaHeight]);

  if (!isOn || (CAN_POP_OUT && !popup && !isBlocked)) return null;

  const move = (next: Placement) => {
    setPlace(next);
    localStorage.setItem(PLACEMENT_KEY, JSON.stringify(next));
  };
  const startDrag = (start: React.PointerEvent) =>
    track(start, {
      onMove: (_, { dx, dy }) =>
        move({
          ...place,
          right: Math.max(0, place.right - dx),
          bottom: Math.max(0, place.bottom - dy),
        }),
      onUp: (hasMoved) => {
        const canvas = canvasRef.current;
        if (!hasMoved && canvas && start.target === canvas) {
          touchAnimal(worldAt(canvas, start.clientX, start.clientY));
        }
      },
    });
  const startResize = (edges: Edges) => (start: React.PointerEvent) => {
    const canvas = canvasRef.current;
    const aspect = canvas && canvas.width > 0 ? canvas.height / canvas.width : 1;
    track(start, {
      onMove: (_, { dx, dy }) => move(resizedPlacement({ start: place, edges, dx, dy, aspect })),
      onUp: () => {},
    });
  };
  const pick = (id: number) => {
    const office = getOfficeState();
    office.dismissBubble(id);
    office.selectedAgentId = id;
    office.cameraFollowId = id;
    (window as AppHost).__pixelAgentsApp?.markSeen?.(id);
    onPick(id);
    // 在彈出的視窗點的：工坊可能縮著或被蓋住
    if (popup) showAgentInWorkshop?.(id);
  };
  /** 按在小人身上：拖就拎起來，點一下切換到它 */
  const pressCharacter = (start: React.PointerEvent, canvas: HTMLCanvasElement, id: number) => {
    const office = getOfficeState();
    let isLifted = false;
    track(start, {
      onMove: (event) => {
        if (document.documentElement.dataset.paLift === 'off') return;
        isLifted ||= office.liftCharacter(id);
        const at = worldAt(canvas, event.clientX, event.clientY);
        if (isLifted) office.carryCharacter(id, at.x, at.y);
      },
      onUp: (hasMoved) => {
        if (isLifted) office.dropCharacter(id);
        if (!hasMoved) pick(id);
      },
    });
  };
  const press = (start: React.PointerEvent) => {
    const target = start.target as Element;
    // 邊緣的縮放區自己處理；滑桿和關閉鈕照常用
    if (start.button !== 0 || target.closest('button,input,[data-resize]')) return;
    const tagged = target.closest<HTMLElement>('[data-agent-id]')?.dataset.agentId;
    if (tagged !== undefined) return pick(Number(tagged));
    const canvas = canvasRef.current;
    const at = canvas && target === canvas ? worldAt(canvas, start.clientX, start.clientY) : null;
    const id = at ? getOfficeState().getCharacterAt(at.x, at.y) : null;
    if (canvas && id !== null) pressCharacter(start, canvas, id);
    else startDrag(start);
  };
  const hover = (event: React.PointerEvent) => {
    const canvas = canvasRef.current;
    if (!canvas || event.target !== canvas) return;
    const office = getOfficeState();
    const { x, y } = worldAt(canvas, event.clientX, event.clientY);
    hoveredRef.current = office.getCharacterAt(x, y);
    const isClickable =
      hoveredRef.current !== null || office.getPetAt(x, y) !== null || office.isCatAt(x, y);
    canvas.style.cursor = isClickable ? 'pointer' : '';
  };
  const area = shownArea();
  const { left, top, width } = area;
  const view = (
    <div
      className="relative"
      data-office-window-view
      data-left={left}
      data-top={top}
      data-width={width}
    >
      <canvas ref={canvasRef} className="block w-full [image-rendering:pixelated]" />
      <OfficeWindowLabels labels={labels} area={area} />
    </div>
  );

  if (popup) {
    // 用要畫的那塊算比例：剛搬過去的畫布還是預設尺寸
    const { cols, rows } = usedBounds(getOfficeState().getLayout());
    return createPortal(
      <div
        className="fixed inset-0 flex items-center justify-center bg-bg select-none touch-none [container-type:size]"
        onPointerDown={press}
        onPointerMove={hover}
        data-testid="office-window"
      >
        {/* 維持比例塞滿視窗：寬高哪個先碰到邊就以它為準 */}
        <div style={{ width: `min(100cqw, calc(100cqh * ${cols / rows}))` }}>{view}</div>
      </div>,
      popup.document.body,
    );
  }

  return (
    <div
      // 按空地或標題列拖整個小窗；按在小人、寵物、貓身上是跟牠們互動
      className="fixed z-40 bg-bg border-2 border-accent shadow-pixel cursor-move select-none touch-none"
      onPointerDown={press}
      onPointerMove={hover}
      style={{
        right: place.right,
        bottom: place.bottom,
        width: place.width,
        opacity: place.opacity,
      }}
      data-testid="office-window"
    >
      <div className="flex items-center justify-between gap-4 px-6">
        <span className="text-xs text-text-muted">辦公室</span>
        {/* 浮在右上角的縮放區上面，滑桿和關閉鈕才按得到 */}
        <span className="relative z-10 flex items-center gap-4">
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
            onClick={() => toggleOfficeWindow(false)}
          >
            <PixelIcon name="close" scale={1} />
          </button>
        </span>
      </div>
      {view}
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
