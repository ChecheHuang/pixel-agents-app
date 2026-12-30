/**
 * 角色名單的拖曳排序。用 pointer 事件而不是 HTML5 拖放：Mac 版的 Tauri 會攔截網頁拖放。
 */

import { type PointerEvent as ReactPointerEvent, useRef } from 'react';

import { castStore } from '../castStore.js';

/** 移動超過這麼多像素才算拖曳，不然是點選 */
const DRAG_START_PX = 6;
const INDEX_ATTRIBUTE = 'data-roster-index';

/** 其他卡片讓位的滑動時間 */
const SLIDE_MS = 160;
/** 拖到名單上下緣這麼近就自動捲動，每一格畫面捲這麼多 */
const EDGE_PX = 40;
const SCROLL_STEP_PX = 8;

const cardAt = (x: number, y: number): HTMLElement | null =>
  document.elementFromPoint(x, y)?.closest<HTMLElement>(`[${INDEX_ATTRIBUTE}]`) ?? null;

const cardsOf = (rail: HTMLElement) => [
  ...rail.querySelectorAll<HTMLElement>(`[${INDEX_ATTRIBUTE}]`),
];

/** 抓起來的那一張：跟著游標走的複製品。畫布的內容 cloneNode 不會帶過去，要自己畫 */
function liftCard(card: HTMLElement, at: { x: number; y: number }) {
  const rect = card.getBoundingClientRect();
  const ghost = card.cloneNode(true) as HTMLElement;
  const canvases = card.querySelectorAll('canvas');
  ghost.querySelectorAll('canvas').forEach((canvas, i) => {
    canvas.getContext('2d')?.drawImage(canvases[i], 0, 0);
  });
  ghost.removeAttribute(INDEX_ATTRIBUTE);
  ghost.setAttribute('aria-hidden', 'true');
  ghost.classList.add('chv-card-ghost');
  ghost.style.width = `${rect.width}px`;
  ghost.style.height = `${rect.height}px`;
  const offset = { x: at.x - rect.left, y: at.y - rect.top };
  const follow = (x: number, y: number) => {
    ghost.style.left = `${x - offset.x}px`;
    ghost.style.top = `${y - offset.y}px`;
  };
  follow(at.x, at.y);
  (card.closest('.chv-root') ?? document.body).append(ghost);
  return { ghost, follow };
}

/** 換位置並讓被擠開的卡片滑過去（先記舊位置，重畫完再從舊位置播到新位置） */
function moveWithSlide(rail: HTMLElement, from: number, to: number) {
  const before = new Map(cardsOf(rail).map((el) => [el, el.getBoundingClientRect()]));
  castStore.move(from, to);
  requestAnimationFrame(() => {
    cardsOf(rail).forEach((el) => {
      const old = before.get(el);
      if (!old) return;
      const now = el.getBoundingClientRect();
      const dx = old.left - now.left;
      const dy = old.top - now.top;
      if (dx || dy)
        el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], {
          duration: SLIDE_MS,
          easing: 'ease-out',
        });
    });
  });
}

/** 回傳每張卡片要掛的屬性 */
export function useRosterDrag() {
  const dragged = useRef(false);
  return (index: number) => ({
    [INDEX_ATTRIBUTE]: index,
    onPointerDown: (start: ReactPointerEvent<HTMLElement>) => {
      // 名稱欄要能選字、× 要能按；觸控留給名單捲動
      if (start.button !== 0 || start.pointerType === 'touch') return;
      if ((start.target as HTMLElement).closest('input, .chv-card-x')) return;
      const card = start.currentTarget;
      const rail = card.parentElement;
      if (!rail) return;
      let from = index;
      let lifted: ReturnType<typeof liftCard> | null = null;
      let pointer = { x: start.clientX, y: start.clientY };
      let frame = 0;
      dragged.current = false;
      // 換到游標下那一張的位置；還在滑動中的卡片不算，免得來回跳
      const settle = () => {
        const over = cardAt(pointer.x, pointer.y);
        if (!over || over.getAnimations().length) return;
        const to = Number(over.getAttribute(INDEX_ATTRIBUTE));
        if (to === from) return;
        moveWithSlide(rail, from, to);
        from = to;
      };
      const autoScroll = () => {
        const rect = rail.getBoundingClientRect();
        const step =
          pointer.y < rect.top + EDGE_PX
            ? -SCROLL_STEP_PX
            : pointer.y > rect.bottom - EDGE_PX
              ? SCROLL_STEP_PX
              : 0;
        if (step) {
          rail.scrollTop += step;
          settle();
        }
        frame = requestAnimationFrame(autoScroll);
      };
      const onMove = (event: PointerEvent) => {
        pointer = { x: event.clientX, y: event.clientY };
        const distance = Math.hypot(pointer.x - start.clientX, pointer.y - start.clientY);
        if (!lifted && distance < DRAG_START_PX) return;
        if (!lifted) {
          dragged.current = true;
          lifted = liftCard(card, { x: start.clientX, y: start.clientY });
          card.setAttribute('data-lifted', 'true');
          rail.setAttribute('data-dragging', 'true');
          frame = requestAnimationFrame(autoScroll);
        }
        lifted.follow(pointer.x, pointer.y);
        settle();
      };
      const onUp = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        window.removeEventListener('pointercancel', onUp);
        if (!lifted) return;
        cancelAnimationFrame(frame);
        rail.removeAttribute('data-dragging');
        // 放下：複製品滑回空位再消失
        const { ghost } = lifted;
        const home = card.getBoundingClientRect();
        ghost.animate([{ left: `${home.left}px`, top: `${home.top}px`, transform: 'none' }], {
          duration: SLIDE_MS,
          easing: 'ease-in',
          fill: 'forwards',
        });
        // 用計時器收尾：視窗被蓋住時動畫不會跑完，複製品會一直留著
        setTimeout(() => {
          ghost.remove();
          card.removeAttribute('data-lifted');
        }, SLIDE_MS);
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      window.addEventListener('pointercancel', onUp);
    },
    // 拖完放開的那一下不算點選
    onClickCapture: (event: { stopPropagation: () => void }) => {
      if (dragged.current) event.stopPropagation();
      dragged.current = false;
    },
  });
}
