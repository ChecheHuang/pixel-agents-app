/** 打字特效畫在一張畫布上的做法：終端機（TypingFlames）與設定裡的預覽共用。 */
import type { ParticleKind } from '../office/sprites/typingParticleSprites.js';
import { PARTICLE_COLORS, PARTICLE_EFFECTS } from '../office/sprites/typingParticleSprites.js';
import type { Fire } from './flameFire.js';
import { firePixels, FLAME_ROWS } from './flameFire.js';
import { createFlameLoop } from './flameLoop.js';
import { createParticleLoop } from './particleLoop.js';
import type { Particle } from './particles.js';
import { particleLook } from './particles.js';
import { canAnimate } from './typingEffects.js';

/** 火焰一格的大小（CSS px）。 */
export const FLAME_CELL_PX = 4;
/** 半透明：燒得旺的時候底下的分頁名稱仍看得到。 */
export const FLAME_OPACITY = 0.55;
/** 小圖類特效一點的大小與高度（點數）。 */
const PARTICLE_CELL_PX = 3;
const PARTICLE_ROWS = 20;
const PARTICLE_OPACITY = 0.85;

const isParticleKind = (kind: string): kind is ParticleKind => kind in PARTICLE_EFFECTS;

/** 畫布的寬度跟著它的外框；`stoke` 一次是敲一下鍵盤。 */
export function createEffectCanvas(canvas: HTMLCanvasElement): {
  stoke: (kind: string) => void;
  stop: () => void;
} {
  const draw = (fire: Fire) => {
    // 畫布一點就是一格，放大交給 CSS，每格動畫只寫幾千個點
    if (canvas.width !== fire.cols) canvas.width = fire.cols;
    if (canvas.style.display !== 'block') canvas.style.display = 'block';
    canvas
      .getContext('2d')
      ?.putImageData(new ImageData(firePixels(fire), fire.cols, FLAME_ROWS), 0, 0);
  };
  const flames = createFlameLoop({
    requestFrame: (callback) => requestAnimationFrame(callback),
    cancelFrame: (handle) => cancelAnimationFrame(handle),
    now: () => performance.now(),
    random: Math.random,
    canBurn: canAnimate,
    measureCols: () => Math.ceil((canvas.parentElement?.clientWidth ?? 0) / FLAME_CELL_PX),
    draw,
    onOut: () => {
      canvas.style.display = 'none';
    },
  });
  const hideCanvas = () => {
    canvas.style.display = 'none';
  };
  // 兩種特效共用一張畫布：換種類時把尺寸一起換掉
  const sizeCanvas = ({ rows, cell, opacity }: Record<'rows' | 'cell' | 'opacity', number>) => {
    if (canvas.height !== rows) canvas.height = rows;
    canvas.style.height = `${rows * cell}px`;
    canvas.style.opacity = String(opacity);
  };
  const drawParticles =
    (kind: ParticleKind) =>
    ({ items, cols }: { items: readonly Particle[]; cols: number }) => {
      const paint = canvas.getContext('2d');
      if (!paint) return;
      if (canvas.width !== cols) canvas.width = cols;
      canvas.style.display = 'block';
      paint.clearRect(0, 0, cols, PARTICLE_ROWS);
      items.forEach((item) => {
        const look = particleLook({ effect: PARTICLE_EFFECTS[kind], item });
        paint.globalAlpha = look.alpha;
        const shown = item.sprite.slice(item.sprite.length - look.rows);
        const top = Math.round(item.y) + item.sprite.length - look.rows;
        shown.forEach((line, r) =>
          [...line].forEach((dot, c) => {
            if (!PARTICLE_COLORS[dot]) return;
            paint.fillStyle = PARTICLE_COLORS[dot];
            paint.fillRect(Math.round(item.x) + c, top + r, 1, 1);
          }),
        );
      });
    };
  let active: { kind: string; loop: { stoke: () => void; stop: () => void } } | null = null;
  const loopOf = (kind: string) => {
    if (active?.kind === kind) return active.loop;
    active?.loop.stop();
    if (!isParticleKind(kind)) {
      sizeCanvas({ rows: FLAME_ROWS, cell: FLAME_CELL_PX, opacity: FLAME_OPACITY });
      active = { kind, loop: flames };
      return flames;
    }
    sizeCanvas({ rows: PARTICLE_ROWS, cell: PARTICLE_CELL_PX, opacity: PARTICLE_OPACITY });
    const loop = createParticleLoop({
      effect: PARTICLE_EFFECTS[kind],
      rows: PARTICLE_ROWS,
      canPlay: canAnimate,
      measureCols: () => Math.ceil((canvas.parentElement?.clientWidth ?? 0) / PARTICLE_CELL_PX),
      draw: drawParticles(kind),
      onOut: hideCanvas,
    });
    active = { kind, loop };
    return loop;
  };

  return {
    stoke: (kind) => loopOf(kind).stoke(),
    stop: () => active?.loop.stop(),
  };
}
