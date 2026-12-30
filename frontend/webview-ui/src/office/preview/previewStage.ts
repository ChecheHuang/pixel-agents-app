/**
 * 設定裡「▶ 看一下」的小舞台：固定的示範房間、只有示範小人（跟使用者的格局與 agent 無關，每一項都演得出來），
 * 跟正式辦公室同一套引擎與畫法，不用開 agent 也看得到。只在播放時跑動畫。
 */
import { createEffectCanvas } from '../../typing/effectCanvas.js';
import { createTypingHands } from '../../typing/typingHands.js';
import { OfficeState } from '../engine/officeState.js';
import { renderFrame } from '../engine/renderer.js';
import { getCachedSprite } from '../sprites/spriteCache.js';
import { getCharacterSprites } from '../sprites/spriteData.js';
import { TYPING_HANDS_SPRITES } from '../sprites/typingHandsSprites.js';
import type { FurnitureInstance, OfficeLayout } from '../types.js';
import { Direction, TILE_SIZE } from '../types.js';
import demoRoom from './demoRoom.json';

export type PreviewDemo =
  | { kind: 'hands' }
  | { kind: 'typing'; effect: string }
  | { kind: 'reactions' }
  | { kind: 'lights' }
  | { kind: 'chatter'; line: string }
  | { kind: 'motions' }
  | { kind: 'busy' }
  | { kind: 'peek' }
  | { kind: 'festival'; decor: FurnitureInstance[] };

export interface PreviewStage {
  /** 播一段示範；回傳 false 表示這個格局演不了（例如沒有電腦座位）。 */
  play(demo: PreviewDemo): boolean;
  /** 示範房間的格局（節慶佈置要照它擺）。 */
  layout: OfficeLayout;
  /** 示範小人的大頭照（對話區的示範用）。 */
  mugshot(): HTMLCanvasElement;
  stop(): void;
}

const STAGE_W = 320;
const STAGE_H = 240;
const ZOOM = 3;
/** 示範小人的 id 用負數，不會撞到真的 agent。 */
const FIRST_ID = -1;
const SECOND_ID = -2;
/** 開演前先讓小人走到位子上坐好。 */
const SETTLE_STEPS = 200;
const STEP_SEC = 0.05;
const DEMO_MS = 14_000;
const TYPING_MS = 4000;
const KEY_MS = 90;
const SWAP_MS = 3000;
const MUGSHOT_PX = 40;
const HANDS_ZOOM = 4;

export function createPreviewStage({ container }: { container: HTMLElement }): PreviewStage {
  const layout = demoRoom as unknown as OfficeLayout;
  const timers = new Set<number>();
  let frame = 0;
  let office: OfficeState | null = null;
  let effects: ReturnType<typeof createEffectCanvas> | null = null;

  const later = (ms: number, task: () => void) => timers.add(window.setTimeout(task, ms));
  const every = (ms: number, task: () => void) => timers.add(window.setInterval(task, ms));

  const stop = () => {
    timers.forEach((timer) => {
      clearTimeout(timer);
      clearInterval(timer);
    });
    timers.clear();
    cancelAnimationFrame(frame);
    office?.stopSkit();
    office = null;
    effects?.stop();
    effects = null;
    container.replaceChildren();
  };

  const makeCanvas = (width: number, height: number) => {
    const canvas = document.createElement('canvas');
    Object.assign(canvas, { width, height });
    canvas.style.imageRendering = 'pixelated';
    return canvas;
  };

  const newOffice = () => {
    const next = new OfficeState(structuredClone(layout));
    [FIRST_ID, SECOND_ID].forEach((id) => {
      next.addAgent(id, undefined, undefined, undefined, true);
      next.setAgentActive(id, false);
    });
    Array.from({ length: SETTLE_STEPS }).forEach(() => next.update(STEP_SEC));
    return next;
  };

  const settle = (state: OfficeState) =>
    Array.from({ length: SETTLE_STEPS }).forEach(() => state.update(STEP_SEC));

  /** 小劇場要挑得到位子（偷看要背後走得到、裝忙要旁邊站得下），使用者的格局不是每張桌子都行：
   *  讓戲在誰的座位旁演就把誰換著坐，坐到演得成為止。回傳有沒有開演。 */
  const startSkitAnySeat = (state: OfficeState, kind: 'busy' | 'peek') => {
    const hostId = kind === 'peek' ? SECOND_ID : FIRST_ID;
    return [...state.seats.keys()].some((seatId) => {
      state.reassignSeat(hostId, seatId);
      settle(state);
      return state.startSkit(kind);
    });
  };

  /** 鏡頭對著戲在演的那一位（兩個人隔很遠時看中間只會拍到牆）。 */
  const film = (state: OfficeState, canvas: HTMLCanvasElement, focusId: number) => {
    const ctx = canvas.getContext('2d')!;
    let last = performance.now();
    const draw = (now: number) => {
      state.update(Math.min((now - last) / 1000, STEP_SEC * 2));
      last = now;
      const cast = state.getCharacters();
      const { x, y } = cast.find((ch) => ch.id === focusId) ?? cast[0];
      const { cols, rows, tileColors, carpetTiles } = state.getLayout();
      ctx.imageSmoothingEnabled = false;
      renderFrame(
        ctx,
        canvas.width,
        canvas.height,
        state.tileMap,
        state.decor.length > 0 ? [...state.furniture, ...state.decor] : state.furniture,
        cast,
        ZOOM,
        ((cols * TILE_SIZE) / 2 - x) * ZOOM,
        ((rows * TILE_SIZE) / 2 - y) * ZOOM,
        undefined,
        undefined,
        tileColors,
        cols,
        rows,
        carpetTiles,
      );
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
  };

  const portrait = (size: number) => {
    const canvas = makeCanvas(size, size);
    const sprite = getCharacterSprites(0).walk[Direction.DOWN][1];
    const image = getCachedSprite(sprite, 1);
    const ctx = canvas.getContext('2d')!;
    ctx.imageSmoothingEnabled = false;
    // 上半身的正方形
    const side = image.width;
    ctx.drawImage(image, 0, Math.max(0, image.height - side * 1.75), side, side, 0, 0, size, size);
    return canvas;
  };

  const playHands = () => {
    const rows = TYPING_HANDS_SPRITES.rest.length;
    const cols = TYPING_HANDS_SPRITES.rest[0].length;
    const face = portrait(cols * HANDS_ZOOM);
    const paws = makeCanvas(cols * HANDS_ZOOM, rows * HANDS_ZOOM);
    paws.style.marginTop = `-${rows * HANDS_ZOOM}px`;
    paws.style.position = 'relative';
    const ctx = paws.getContext('2d')!;
    const hands = createTypingHands((pose) => {
      ctx.clearRect(0, 0, paws.width, paws.height);
      if (pose !== 'hidden')
        ctx.drawImage(getCachedSprite(TYPING_HANDS_SPRITES[pose], HANDS_ZOOM), 0, 0);
    });
    container.append(face, paws);
    every(KEY_MS * 2, hands.press);
    later(TYPING_MS, stop);
    return true;
  };

  const playTyping = (effect: string) => {
    const box = document.createElement('div');
    box.style.cssText = `position:relative;width:${STAGE_W - 24}px;margin-top:110px;border:1px solid currentColor;border-radius:6px;padding:8px;font:13px monospace;`;
    box.textContent = '❯ ';
    const canvas = makeCanvas(1, 1);
    canvas.style.cssText += 'position:absolute;left:0;bottom:100%;width:100%;display:none;';
    box.append(canvas);
    container.append(box);
    const painter = createEffectCanvas(canvas);
    effects = painter;
    every(KEY_MS, () => {
      box.firstChild!.textContent += 'a';
      if (box.firstChild!.textContent!.length > 30) box.firstChild!.textContent = '❯ ';
      painter.stoke(effect);
    });
    later(TYPING_MS, () => {
      timers.forEach((timer) => clearInterval(timer));
    });
    return true;
  };

  /** 頭上的台詞泡泡（跟辦公室裡的一樣是疊在畫布上的字）。 */
  const bubble = (line: string) => {
    const node = document.createElement('div');
    node.textContent = line;
    node.className =
      'absolute left-1/2 -translate-x-1/2 bg-bg text-text border-2 border-border rounded-none py-2 px-8 text-xs whitespace-nowrap';
    node.style.top = '22%';
    return node;
  };

  const playOffice = (demo: Exclude<PreviewDemo, { kind: 'hands' | 'typing' }>) => {
    const state = newOffice();
    office = state;
    const canvas = makeCanvas(STAGE_W, STAGE_H);
    container.append(canvas);
    if (demo.kind === 'festival') state.decor = demo.decor;
    if (demo.kind === 'chatter') container.append(bubble(demo.line));
    if (demo.kind === 'lights') {
      canvas.style.transition = 'filter 1.2s';
      later(800, () => (canvas.style.filter = 'brightness(0.25)'));
      later(5000, () => (canvas.style.filter = ''));
    }
    if (demo.kind === 'reactions') {
      // 先舉手（等你回答），再抱頭（出事了）
      state.showPermissionBubble(FIRST_ID);
      later(SWAP_MS, () => {
        state.clearPermissionBubble(FIRST_ID);
        state.setTurnFailed(FIRST_ID, true);
      });
    }
    if (demo.kind === 'motions') {
      const moves = ['stretch', 'yawn', 'coffee', 'hop', 'cheer'] as const;
      let index = 0;
      const next = () => {
        state.playMotion(FIRST_ID, moves[index % moves.length]);
        state.playMotion(SECOND_ID, moves[(index + 1) % moves.length]);
        index += 1;
      };
      next();
      every(SWAP_MS, next);
    }
    if (demo.kind === 'peek') state.setAgentActive(SECOND_ID, true);
    const isStarted =
      demo.kind === 'busy' || demo.kind === 'peek' ? startSkitAnySeat(state, demo.kind) : true;
    film(state, canvas, demo.kind === 'peek' ? SECOND_ID : FIRST_ID);
    later(DEMO_MS, stop);
    return isStarted;
  };

  return {
    play: (demo) => {
      stop();
      if (demo.kind === 'hands') return playHands();
      if (demo.kind === 'typing') return playTyping(demo.effect);
      return playOffice(demo);
    },
    mugshot: () => portrait(MUGSHOT_PX),
    stop,
    layout,
  };
}
