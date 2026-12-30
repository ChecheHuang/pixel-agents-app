/** 「跟著敲」的動作：每敲一下換一隻手，停手後兩手放回鍵盤，再一下子收起來。 */

/** left／right：那隻手按下、另一隻抬起；rest：兩手都放在鍵盤上。 */
export type HandsPose = 'hidden' | 'rest' | 'left' | 'right';

/** 停手多久把手放回鍵盤。 */
export const HANDS_REST_MS = 250;
/** 放回之後再多久收起來。 */
export const HANDS_HIDE_MS = 600;

type Hand = 'left' | 'right';
const otherHand = (hand: Hand): Hand => (hand === 'left' ? 'right' : 'left');

interface TypingHands {
  /** 敲了一下。 */
  press: () => void;
  /** 立刻收起並清掉計時器。 */
  stop: () => void;
}

/** 收起來之後沒有任何計時器；同一時間最多一個。 */
export function createTypingHands(onPose: (pose: HandsPose) => void): TypingHands {
  let hand: Hand = 'right';
  let timer: ReturnType<typeof setTimeout> | null = null;

  const clearTimer = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const hide = () => {
    clearTimer();
    onPose('hidden');
  };
  const rest = () => {
    onPose('rest');
    timer = setTimeout(hide, HANDS_HIDE_MS);
  };

  return {
    press: () => {
      clearTimer();
      hand = otherHand(hand);
      onPose(hand);
      timer = setTimeout(rest, HANDS_REST_MS);
    },
    stop: hide,
  };
}
