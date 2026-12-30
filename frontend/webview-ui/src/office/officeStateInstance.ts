/** 整個畫面共用的那一間辦公室（模擬在 React 外面，訊息處理直接改它）。 */
import { OfficeState } from './engine/officeState.js';

export const officeStateRef = { current: null as OfficeState | null };

export function getOfficeState(): OfficeState {
  if (!officeStateRef.current) officeStateRef.current = new OfficeState();
  return officeStateRef.current;
}
