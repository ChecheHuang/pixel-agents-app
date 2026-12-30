import type { Fire } from './flameFire.js';
import { coldFire, cooledLevel, isFireOut, nextFire, stokedLevel } from './flameFire.js';

/** 兩格動畫至少隔這麼久：工坊預設 30 fps 時每格都畫，開流暢動畫（60 fps）時隔一格畫一次。 */
const MIN_STEP_MS = 28;

interface FlameLoopOptions {
  requestFrame: (callback: (now: number) => void) => number;
  cancelFrame: (handle: number) => void;
  now: () => number;
  random: () => number;
  /** 省電模式或視窗看不到時是 false：正在燒的也馬上熄掉。 */
  canBurn: () => boolean;
  /** 點火時量一次終端機有幾格寬；0 表示現在看不到，不點火。 */
  measureCols: () => number;
  draw: (fire: Fire) => void;
  /** 熄了（或被停掉）：清掉畫面。 */
  onOut: () => void;
}

interface FlameLoop {
  /** 敲了一下：沒在燒就點火，在燒就添柴。 */
  stoke: () => void;
  /** 立刻熄掉。 */
  stop: () => void;
}

/** 只有火還在燒時才有動畫迴圈，熄了就不再要下一格。 */
export function createFlameLoop({
  requestFrame,
  cancelFrame,
  now,
  random,
  canBurn,
  measureCols,
  draw,
  onOut,
}: FlameLoopOptions): FlameLoop {
  let burning: { fire: Fire; level: number; levelAt: number; steppedAt: number } | null = null;
  let frame: number | null = null;

  const stop = () => {
    if (frame !== null) cancelFrame(frame);
    frame = null;
    if (burning === null) return;
    burning = null;
    onOut();
  };

  const tick = () => {
    frame = null;
    if (burning === null) return;
    if (!canBurn()) {
      stop();
      return;
    }
    const time = now();
    if (time - burning.steppedAt >= MIN_STEP_MS) {
      const level = cooledLevel({ level: burning.level, elapsedMs: time - burning.levelAt });
      const fire = nextFire({ fire: burning.fire, level, random });
      if (level === 0 && isFireOut(fire)) {
        stop();
        return;
      }
      burning = { fire, level, levelAt: time, steppedAt: time };
      draw(fire);
    }
    frame = requestFrame(tick);
  };

  return {
    stoke: () => {
      if (!canBurn()) return;
      const time = now();
      if (burning !== null) {
        const level = cooledLevel({ level: burning.level, elapsedMs: time - burning.levelAt });
        burning = { ...burning, level: stokedLevel(level), levelAt: time };
        return;
      }
      const cols = measureCols();
      if (cols <= 0) return;
      burning = { fire: coldFire(cols), level: stokedLevel(0), levelAt: time, steppedAt: 0 };
      frame = requestFrame(tick);
    },
    stop,
  };
}
