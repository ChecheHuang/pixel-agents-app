import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MUGSHOT_CROP_SIDE_PX } from '../src/constants.js';
import { TYPING_HANDS_SPRITES } from '../src/office/sprites/typingHandsSprites.js';
import type { Fire } from '../src/typing/flameFire.js';
import {
  coldFire,
  cooledLevel,
  firePixels,
  FLAME_ROWS,
  isFireOut,
  nextFire,
  stokedLevel,
} from '../src/typing/flameFire.js';
import { createFlameLoop } from '../src/typing/flameLoop.js';
import {
  canAnimate,
  isEffectOn,
  TYPING_FLAMES_KEY,
  TYPING_HANDS_KEY,
} from '../src/typing/typingEffects.js';
import type { HandsPose } from '../src/typing/typingHands.js';
import { createTypingHands, HANDS_HIDE_MS, HANDS_REST_MS } from '../src/typing/typingHands.js';
import { attachTypingKeys, isTypingKey, onTypingKey } from '../src/typing/typingKeys.js';

const key = (fields: Partial<KeyboardEvent> = {}) => ({
  key: 'a',
  repeat: false,
  isTrusted: true,
  ctrlKey: false,
  altKey: false,
  metaKey: false,
  ...fields,
});

/** 固定順序的亂數，測試結果才會每次一樣。 */
const seededRandom = () => {
  let seed = 1;
  return () => {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
  };
};

describe('isTypingKey', () => {
  it('一般按鍵、Enter 與輸入法處理中的按鍵都算', () => {
    expect(['a', 'Enter', 'Backspace', 'Process'].map((k) => isTypingKey(key({ key: k })))).toEqual(
      [true, true, true, true],
    );
  });

  it('單獨的修飾鍵、長按重複、程式送的事件、快捷鍵不算', () => {
    expect(isTypingKey(key({ key: 'Shift' }))).toBe(false);
    expect(isTypingKey(key({ repeat: true }))).toBe(false);
    expect(isTypingKey(key({ isTrusted: false }))).toBe(false);
    expect(isTypingKey(key({ key: 'c', ctrlKey: true }))).toBe(false);
    expect(isTypingKey(key({ key: 'c', metaKey: true }))).toBe(false);
  });

  it('AltGr（Ctrl+Alt）打出來的字算', () => {
    expect(isTypingKey(key({ key: '@', ctrlKey: true, altKey: true }))).toBe(true);
  });
});

describe('attachTypingKeys', () => {
  /** 只記下掛上去的 keydown：測試裡做不出 isTrusted 的真事件。 */
  const fakeHost = () => {
    const handlers = new Set<(event: Event) => void>();
    return {
      press: () => handlers.forEach((handler) => handler(key() as unknown as Event)),
      addEventListener: (_: string, handler: unknown) => {
        handlers.add(handler as (event: Event) => void);
      },
      removeEventListener: (_: string, handler: unknown) => {
        handlers.delete(handler as (event: Event) => void);
      },
    };
  };

  it('只通知那個 agent 的訂閱者，拆掉或取消訂閱後就不再通知', () => {
    const first = vi.fn();
    const second = vi.fn();
    const unsubscribeFirst = onTypingKey({ agentId: 1, listener: first });
    const unsubscribeSecond = onTypingKey({ agentId: 2, listener: second });
    const host = fakeHost();
    const detach = attachTypingKeys({ host, agentId: 1 });
    host.press();
    expect([first.mock.calls.length, second.mock.calls.length]).toEqual([1, 0]);
    unsubscribeFirst();
    host.press();
    expect(first).toHaveBeenCalledTimes(1);
    detach();
    onTypingKey({ agentId: 1, listener: first })();
    host.press();
    expect(first).toHaveBeenCalledTimes(1);
    unsubscribeSecond();
  });
});

describe('createTypingHands', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('每敲一下換一隻手，停手後放回、再收起，之後沒有計時器', () => {
    const poses: HandsPose[] = [];
    const hands = createTypingHands((pose) => poses.push(pose));
    hands.press();
    hands.press();
    hands.press();
    expect(poses).toEqual(['left', 'right', 'left']);
    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersByTime(HANDS_REST_MS);
    expect(poses.at(-1)).toBe('rest');
    vi.advanceTimersByTime(HANDS_HIDE_MS);
    expect(poses.at(-1)).toBe('hidden');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('一直敲就不會放下；stop 馬上收起並清掉計時器', () => {
    const poses: HandsPose[] = [];
    const hands = createTypingHands((pose) => poses.push(pose));
    Array.from({ length: 5 }).forEach(() => {
      hands.press();
      vi.advanceTimersByTime(HANDS_REST_MS - 1);
    });
    expect(poses).not.toContain('rest');
    hands.stop();
    expect(poses.at(-1)).toBe('hidden');
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('TYPING_HANDS_SPRITES', () => {
  it('三種姿勢一樣大、跟大頭照同寬，每一格都有顏色定義', () => {
    const sprites = Object.values(TYPING_HANDS_SPRITES);
    const height = TYPING_HANDS_SPRITES.rest.length;
    sprites.forEach((sprite) => {
      expect(sprite).toHaveLength(height);
      sprite.forEach((row) => {
        expect(row).toHaveLength(MUGSHOT_CROP_SIDE_PX);
        expect(row.every((color) => typeof color === 'string')).toBe(true);
      });
    });
    expect(TYPING_HANDS_SPRITES.left).not.toEqual(TYPING_HANDS_SPRITES.right);
  });
});

describe('火勢', () => {
  /** 每秒敲幾下、敲 5 秒後的火勢。 */
  const levelAfterTyping = (keysPerSec: number) =>
    Array.from({ length: keysPerSec * 5 }).reduce<number>(
      (level) => stokedLevel(cooledLevel({ level, elapsedMs: 1000 / keysPerSec })),
      0,
    );

  it('打越快越旺，最多到 1', () => {
    const [slow, normal, fast] = [2, 5, 12].map(levelAfterTyping);
    expect(slow).toBeLessThan(normal);
    expect(normal).toBeLessThan(fast);
    expect(fast).toBeLessThanOrEqual(1);
    expect(fast).toBeGreaterThan(0.9);
  });

  it('停手兩秒內熄掉', () => {
    expect(cooledLevel({ level: 1, elapsedMs: 500 })).toBeGreaterThan(0);
    expect(cooledLevel({ level: 1, elapsedMs: 2000 })).toBe(0);
  });
});

describe('nextFire', () => {
  const burnt = ({ level, steps }: { level: number; steps: number }): Fire => {
    const random = seededRandom();
    return Array.from({ length: steps }).reduce<Fire>(
      (fire) => nextFire({ fire, level, random }),
      coldFire(40),
    );
  };
  const litCells = (fire: Fire) => fire.cells.filter((heat) => heat > 0).length;

  it('火勢大時燒得比較高，不改到傳入的火', () => {
    const small = burnt({ level: 0.2, steps: 30 });
    const big = burnt({ level: 1, steps: 30 });
    expect(litCells(big)).toBeGreaterThan(litCells(small));
    const before = Uint8Array.from(big.cells);
    nextFire({ fire: big, level: 1, random: seededRandom() });
    expect(big.cells).toEqual(before);
  });

  it('不再添柴後，最多 FLAME_ROWS 步全熄', () => {
    const random = () => 0; // 完全不降溫，最慢熄的情況
    const out = Array.from({ length: FLAME_ROWS }).reduce<Fire>(
      (fire) => nextFire({ fire, level: 0, random }),
      burnt({ level: 1, steps: 30 }),
    );
    expect(isFireOut(out)).toBe(true);
  });

  it('最熱與最冷都有對應的顏色，冷的是透明', () => {
    const hottest = nextFire({ fire: coldFire(1), level: 1, random: () => 0.999 });
    const pixels = firePixels(hottest);
    expect(pixels).toHaveLength(FLAME_ROWS * 4);
    expect(pixels[3]).toBe(0);
    expect(pixels.at(-1)).toBeGreaterThan(0);
  });
});

describe('createFlameLoop', () => {
  const FRAME_MS = 33;
  const setUp = ({ cols = 20 } = {}) => {
    const world = { time: 1000, canBurn: true, pending: null as (() => void) | null };
    const draw = vi.fn();
    const onOut = vi.fn();
    const loop = createFlameLoop({
      requestFrame: (callback) => {
        world.pending = () => callback(world.time);
        return 1;
      },
      cancelFrame: () => {
        world.pending = null;
      },
      now: () => world.time,
      random: seededRandom(),
      canBurn: () => world.canBurn,
      measureCols: () => cols,
      draw,
      onOut,
    });
    const runFrame = () => {
      const frame = world.pending;
      world.pending = null;
      world.time += FRAME_MS;
      frame?.();
    };
    return { world, loop, draw, onOut, runFrame };
  };

  it('敲一下就燒，停手後自己熄掉、不再要下一格；之後還能再點著', () => {
    const { world, loop, draw, onOut, runFrame } = setUp();
    expect(world.pending).toBeNull();
    loop.stoke();
    Array.from({ length: 3000 / FRAME_MS }).forEach(runFrame);
    expect(draw).toHaveBeenCalled();
    expect(onOut).toHaveBeenCalledTimes(1);
    expect(world.pending).toBeNull();
    loop.stoke();
    expect(world.pending).not.toBeNull();
  });

  it('省電模式或看不到時不點火，正在燒的下一格就停', () => {
    const { world, loop, onOut, runFrame } = setUp();
    world.canBurn = false;
    loop.stoke();
    expect(world.pending).toBeNull();
    world.canBurn = true;
    loop.stoke();
    runFrame();
    world.canBurn = false;
    runFrame();
    expect(world.pending).toBeNull();
    expect(onOut).toHaveBeenCalledTimes(1);
  });

  it('stop 取消排好的那一格；終端機沒有寬度時不點火', () => {
    const { world, loop } = setUp();
    loop.stoke();
    loop.stop();
    expect(world.pending).toBeNull();
    const hidden = setUp({ cols: 0 });
    hidden.loop.stoke();
    expect(hidden.world.pending).toBeNull();
  });
});

describe('開關', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('預設開，存了 0 才是關；讀不到 localStorage 也當開', () => {
    const saved: Record<string, string> = { [TYPING_HANDS_KEY]: '0' };
    vi.stubGlobal('localStorage', { getItem: (name: string) => saved[name] ?? null });
    expect([TYPING_HANDS_KEY, TYPING_FLAMES_KEY].map(isEffectOn)).toEqual([false, true]);
    vi.stubGlobal('localStorage', {
      getItem: () => {
        throw new Error('不能用');
      },
    });
    expect(isEffectOn(TYPING_HANDS_KEY)).toBe(true);
  });

  it('省電模式或視窗看不到時不動', () => {
    vi.stubGlobal('window', {});
    vi.stubGlobal('document', { hidden: false });
    expect(canAnimate()).toBe(true);
    vi.stubGlobal('window', { __paPowerSave: { isOn: () => true } });
    expect(canAnimate()).toBe(false);
    vi.stubGlobal('window', { __paPowerSave: { isOn: () => false } });
    vi.stubGlobal('document', { hidden: true });
    expect(canAnimate()).toBe(false);
  });
});
