/** 打字特效的開關。指令面板（工坊的 src/command-palette.js）寫同樣的 localStorage 鍵，改名要兩邊一起改。 */
export const TYPING_HANDS_KEY = 'pixel-agents-app:typing-hands';
export const TYPING_FLAMES_KEY = 'pixel-agents-app:typing-flames';

/** 打字特效用哪一種（開關仍是 TYPING_FLAMES_KEY）。 */
export const TYPING_EFFECT_KIND_KEY = 'pixel-agents-app:typing-effect';

/** 預設開，只有存了 '0' 才是關。每次按鍵才讀，所以切換後（包含別的視窗切的）下一鍵就生效。 */
export function isEffectOn(storageKey: string): boolean {
  try {
    return localStorage.getItem(storageKey) !== '0';
  } catch {
    return true;
  }
}

/** 省電模式（工坊的 ticker.js）或視窗看不到時，什麼都不動。 */
export function canAnimate(): boolean {
  const { __paPowerSave: powerSave } = window as { __paPowerSave?: { isOn: () => boolean } };
  return !document.hidden && !powerSave?.isOn();
}
