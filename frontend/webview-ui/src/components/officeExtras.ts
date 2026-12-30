/** 看終端機／檔案時看得到辦公室的兩樣東西（角色卡表情、辦公室小窗）的開關。
 *  開關存在 localStorage，由工坊的 office-fun.js 寫。 */
import { useSyncExternalStore } from 'react';

const CHANGED_EVENT = 'pa-office-fun-changed';

function subscribe(listener: () => void) {
  window.addEventListener(CHANGED_EVENT, listener);
  window.addEventListener('storage', listener);
  return () => {
    window.removeEventListener(CHANGED_EVENT, listener);
    window.removeEventListener('storage', listener);
  };
}

function useStored(key: string) {
  return useSyncExternalStore(subscribe, () => localStorage.getItem(key));
}

/** 預設開 */
export const useCardAlive = () => useStored('pixel-agents-app:card-alive') !== '0';
/** 預設關 */
export const useOfficeWindowOn = () => useStored('pixel-agents-app:office-window') === '1';

export const toggleOfficeWindow = (isOn: boolean) =>
  (
    window as { __paOfficeFun?: { setSwitch: (s: { name: string; isOn: boolean }) => void } }
  ).__paOfficeFun?.setSwitch({ name: 'officeWindow', isOn });
