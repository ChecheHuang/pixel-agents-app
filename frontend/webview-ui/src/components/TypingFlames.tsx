import { useEffect, useRef } from 'react';

import type { ParticleKind } from '../office/sprites/typingParticleSprites.js';
import { PARTICLE_COLORS, PARTICLE_EFFECTS } from '../office/sprites/typingParticleSprites.js';
import type { Fire } from '../typing/flameFire.js';
import { firePixels, FLAME_ROWS } from '../typing/flameFire.js';
import { createFlameLoop } from '../typing/flameLoop.js';
import { findInputBoxRow } from '../typing/inputBox.js';
import { createParticleLoop } from '../typing/particleLoop.js';
import type { Particle } from '../typing/particles.js';
import { particleLook } from '../typing/particles.js';
import {
  canAnimate,
  isEffectOn,
  TYPING_EFFECT_KIND_KEY,
  TYPING_FLAMES_KEY,
} from '../typing/typingEffects.js';
import { onTypingKey } from '../typing/typingKeys.js';

/** 火焰一格的大小（CSS px）。 */
const FLAME_CELL_PX = 4;
/** 蓋過停靠面板與分頁列（工坊的 git-style.js、shell-panel.js，最高 50）：
 *  檔案／Git 面板開著時，終端機上緣正上方就是它們，不蓋過去火會整個被擋住。 */
const FLAME_Z_INDEX = 51;
/** 半透明：燒得旺的時候底下的分頁名稱仍看得到。 */
const FLAME_OPACITY = 0.55;
/** 小圖類特效一點的大小與高度（點數）。 */
const PARTICLE_CELL_PX = 3;
const PARTICLE_ROWS = 20;
const PARTICLE_OPACITY = 0.85;

const isParticleKind = (kind: string | null): kind is ParticleKind =>
  kind !== null && kind in PARTICLE_EFFECTS;

/**
 * 火焰底部離外框底邊多遠：貼著 Claude 輸入框的上框線。
 * 畫面上找不到輸入框（選單、一般 shell）時回 '100%'，改在終端機上緣燒。
 */
function flameBottom({ agentId, host }: { agentId: number; host: Element }): string {
  const terminal = window.__pixelAgents?.getTerminal(agentId);
  const screen = terminal?.element?.querySelector('.xterm-screen');
  if (!terminal || !screen) return '100%';
  const buffer = terminal.buffer.active;
  const lines = Array.from(
    { length: terminal.rows },
    (_, row) => buffer.getLine(buffer.viewportY + row)?.translateToString(true) ?? '',
  );
  const row = findInputBoxRow(lines);
  if (row === null) return '100%';
  const screenRect = screen.getBoundingClientRect();
  // 框線畫在那一列的中間
  const lineTop = screenRect.top + ((row + 0.5) * screenRect.height) / terminal.rows;
  return `${Math.round(host.getBoundingClientRect().bottom - lineTop)}px`;
}

/**
 * 顯示中終端機的打字火焰：底部貼著輸入框上緣往上燒（半透明，蓋到的字仍看得到）。
 * 放在終端機的外框（TerminalPaneStack）裡，工坊用 margin 縮小終端機時會跟著走。
 */
export function TypingFlames({ agentId }: { agentId: number }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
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
    const unsubscribe = onTypingKey({
      agentId,
      listener: () => {
        const host = canvas.parentElement;
        if (!isEffectOn(TYPING_FLAMES_KEY) || !host) return;
        // 每敲一下對一次位置：輸入框會隨輸入變高、隨回覆移動
        const bottom = flameBottom({ agentId, host });
        if (canvas.style.bottom !== bottom) canvas.style.bottom = bottom;
        loopOf(localStorage.getItem(TYPING_EFFECT_KIND_KEY) ?? 'flames').stoke();
      },
    });
    // 視窗看不到時瀏覽器不給動畫格，迴圈停在半路：直接熄掉，回來時不會接著燒
    const onVisibilityChange = () => {
      if (document.hidden) active?.loop.stop();
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      unsubscribe();
      active?.loop.stop();
    };
  }, [agentId]);

  return (
    <canvas
      ref={canvasRef}
      width={1}
      height={FLAME_ROWS}
      aria-hidden="true"
      className="absolute left-0 w-full pointer-events-none"
      style={{
        display: 'none',
        height: FLAME_ROWS * FLAME_CELL_PX,
        zIndex: FLAME_Z_INDEX,
        opacity: FLAME_OPACITY,
        imageRendering: 'pixelated',
      }}
    />
  );
}
