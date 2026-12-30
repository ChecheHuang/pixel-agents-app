import { useEffect, useSyncExternalStore } from 'react';

import { areLightsOff, subscribeLights } from '../office/lights.js';

/** 燈關了沒；同時寫在 `<html data-pa-lights-off="true">`，讓注入腳本也看得到（開燈時拿掉）。 */
export function useLights(): boolean {
  const isOff = useSyncExternalStore(subscribeLights, areLightsOff);
  useEffect(() => {
    if (isOff) document.documentElement.dataset.paLightsOff = 'true';
    else delete document.documentElement.dataset.paLightsOff;
  }, [isOff]);
  return isOff;
}
