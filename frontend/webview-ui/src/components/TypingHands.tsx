import { useEffect, useRef } from 'react';

import {
  CARD_CONTEXT_BAR_HEIGHT_PX,
  MUGSHOT_CROP_SIDE_PX,
  MUGSHOT_RENDER_ZOOM,
} from '../constants.js';
import { getCachedSprite } from '../office/sprites/spriteCache.js';
import { TYPING_HANDS_SPRITES } from '../office/sprites/typingHandsSprites.js';
import { canAnimate, isEffectOn, TYPING_HANDS_KEY } from '../typing/typingEffects.js';
import type { HandsPose } from '../typing/typingHands.js';
import { createTypingHands } from '../typing/typingHands.js';
import { onTypingKey } from '../typing/typingKeys.js';

const WIDTH_PX = MUGSHOT_CROP_SIDE_PX * MUGSHOT_RENDER_ZOOM;
const HEIGHT_PX = TYPING_HANDS_SPRITES.rest.length * MUGSHOT_RENDER_ZOOM;
/** 卡片的內距（AgentCard 的 p-1）：對齊大頭照的左緣。 */
const CARD_PADDING_PX = 1;

/**
 * 正在看的 agent 的卡片上，大頭照下緣跟著使用者敲鍵盤的兩隻小手。
 * 直接畫在畫布上、不經過 React state：每按一鍵都重畫整張卡片太浪費。
 */
export function TypingHands({ agentId }: { agentId: number }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const show = (pose: HandsPose) => {
      canvas.style.display = pose === 'hidden' ? 'none' : 'block';
      if (pose === 'hidden') return;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      ctx.clearRect(0, 0, WIDTH_PX, HEIGHT_PX);
      ctx.drawImage(getCachedSprite(TYPING_HANDS_SPRITES[pose], MUGSHOT_RENDER_ZOOM), 0, 0);
    };
    const hands = createTypingHands(show);
    const unsubscribe = onTypingKey({
      agentId,
      listener: () => {
        if (canAnimate() && isEffectOn(TYPING_HANDS_KEY)) hands.press();
      },
    });
    return () => {
      unsubscribe();
      hands.stop();
    };
  }, [agentId]);

  return (
    <canvas
      ref={canvasRef}
      width={WIDTH_PX}
      height={HEIGHT_PX}
      aria-hidden="true"
      className="absolute pointer-events-none"
      style={{
        display: 'none',
        left: CARD_PADDING_PX,
        bottom: CARD_CONTEXT_BAR_HEIGHT_PX,
        width: WIDTH_PX,
        height: HEIGHT_PX,
        imageRendering: 'pixelated',
      }}
    />
  );
}
