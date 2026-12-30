import type { Particle, ParticleEffect } from './particles.js';
import { spawnParticle, stepParticles } from './particles.js';

/** 一格動畫的間隔。 */
const STEP_MS = 50;

/** 跟 flameLoop.ts 同一套約定：還有東西在飄才有動畫迴圈。 */
export function createParticleLoop({
  effect,
  rows,
  canPlay,
  measureCols,
  draw,
  onOut,
}: {
  effect: ParticleEffect;
  rows: number;
  canPlay: () => boolean;
  measureCols: () => number;
  draw: (frame: { items: readonly Particle[]; cols: number }) => void;
  onOut: () => void;
}): { stoke: () => void; stop: () => void } {
  let items: readonly Particle[] = [];
  let cols = 0;
  let frame: number | null = null;
  let steppedAt = 0;

  const stop = () => {
    if (frame === null) return;
    cancelAnimationFrame(frame);
    frame = null;
    items = [];
    onOut();
  };

  const tick = (time: number) => {
    if (!canPlay()) return stop();
    if (time - steppedAt >= STEP_MS) {
      steppedAt = time;
      items = stepParticles({ effect, items, rows });
      if (items.length === 0) return stop();
      draw({ items, cols });
    }
    frame = requestAnimationFrame(tick);
  };

  return {
    stoke: () => {
      if (!canPlay()) return;
      if (frame === null) cols = measureCols();
      if (cols <= 0) return;
      items = spawnParticle({ effect, items, cols, rows, random: Math.random });
      frame ??= requestAnimationFrame(tick);
    },
    stop,
  };
}
