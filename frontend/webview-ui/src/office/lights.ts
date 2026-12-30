// 辦公室的燈：下班時關掉，回來再打開。只在這個畫面有效、不存檔，所以重開程式一定是開燈。
// 放在模組裡而不是一路當參數傳：角色的行為、renderer 每一格都要讀它（跟 renderer 的 ghostHeadlessAgents 同一種做法）。

import type { Character } from './types.js';
import { CharacterState } from './types.js';

let isOff = false;
const listeners = new Set<() => void>();

export const areLightsOff = (): boolean => isOff;

function setLights(nextIsOff: boolean): void {
  if (isOff === nextIsOff) return;
  isOff = nextIsOff;
  for (const listener of listeners) listener();
}

export const turnLightsOff = (): void => setLights(true);
export const turnLightsOn = (): void => setLights(false);

/** 燈開了或關了就通知；回傳取消訂閱的函式。 */
export function subscribeLights(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

type Sleeper = Pick<
  Character,
  'state' | 'isActive' | 'isSubagent' | 'seatId' | 'bubbleType' | 'gesture' | 'matrixEffect'
>;

/** 關燈後這個角色是不是睡著了：手上沒事、沒有在等使用者，而且已經坐下（沒有座位的就地睡）。 */
export function isAsleep(ch: Sleeper): boolean {
  if (!isOff || ch.isActive || ch.matrixEffect) return false;
  if (ch.bubbleType === 'permission' || ch.gesture === 'raiseHand') return false;
  // 小幫手兩個工具之間也會短暫沒事，坐著的時候還算在忙（見 characters.ts 的 updateHelper）
  if (ch.state === CharacterState.TYPE) return !ch.isSubagent;
  return ch.state === CharacterState.IDLE && ch.seatId === null;
}

/** 關燈後這個角色的桌燈亮不亮：坐著工作的才亮。 */
export const hasDeskLamp = (
  ch: Pick<Character, 'state' | 'isActive' | 'isSubagent' | 'matrixEffect'>,
): boolean =>
  isOff && !ch.matrixEffect && ch.state === CharacterState.TYPE && (ch.isActive || ch.isSubagent);
