import { useEffect, useRef } from 'react';

import { createEffectCanvas, FLAME_CELL_PX, FLAME_OPACITY } from '../typing/effectCanvas.js';
import { FLAME_ROWS } from '../typing/flameFire.js';
import { findInputBoxRow } from '../typing/inputBox.js';
import { isEffectOn, TYPING_EFFECT_KIND_KEY, TYPING_FLAMES_KEY } from '../typing/typingEffects.js';
import { onTypingKey } from '../typing/typingKeys.js';

/** 蓋過停靠面板與分頁列（工坊的 git-style.js、shell-panel.js，最高 50）：
 *  檔案／Git 面板開著時，終端機上緣正上方就是它們，不蓋過去火會整個被擋住。 */
const FLAME_Z_INDEX = 51;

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
    const effects = createEffectCanvas(canvas);
    const unsubscribe = onTypingKey({
      agentId,
      listener: () => {
        const host = canvas.parentElement;
        if (!isEffectOn(TYPING_FLAMES_KEY) || !host) return;
        // 每敲一下對一次位置：輸入框會隨輸入變高、隨回覆移動
        const bottom = flameBottom({ agentId, host });
        if (canvas.style.bottom !== bottom) canvas.style.bottom = bottom;
        effects.stoke(localStorage.getItem(TYPING_EFFECT_KIND_KEY) ?? 'flames');
      },
    });
    // 視窗看不到時瀏覽器不給動畫格，迴圈停在半路：直接熄掉，回來時不會接著燒
    const onVisibilityChange = () => {
      if (document.hidden) effects.stop();
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      unsubscribe();
      effects.stop();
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
