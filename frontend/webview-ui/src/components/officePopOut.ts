/**
 * 辦公室視窗彈到 app 外面：`window.open` 開一個子視窗（工坊的 office_window.rs 接手，永遠在最上層），
 * React 直接畫進它的 body，共用同一份辦公室狀態，所以互動跟在 app 裡一樣，也不用另外同步。
 */

type PopupHost = Window & typeof globalThis;
type HostWindow = Window & { __paOfficePopup?: PopupHost | null; __paUiChanged?: () => void };

const BOUNDS_KEY = 'pixel-agents-app:office-popup-bounds';
const DEFAULT_SIZE = 'width=640,height=384';

/** 上次放在哪、多大；沒記過就用預設大小 */
const savedFeatures = () => localStorage.getItem(BOUNDS_KEY) ?? DEFAULT_SIZE;

export function rememberBounds({ screenX, screenY, innerWidth, innerHeight }: Window) {
  // 縮到最小時座標會是畫面外的大負數，不記
  if (innerWidth === 0 || screenX <= -30000) return;
  const next = `left=${screenX},top=${screenY},width=${innerWidth},height=${innerHeight}`;
  if (next !== savedFeatures()) localStorage.setItem(BOUNDS_KEY, next);
}

/** 樣式表的全部規則；裡面的相對網址（字型、圖片）改成絕對的 */
const textOf = (sheet: CSSStyleSheet) =>
  [...sheet.cssRules]
    .map((rule) => rule.cssText)
    .join('\n')
    .replace(
      /url\("(?!data:)([^"]+)"\)/g,
      (_, path: string) => `url("${new URL(path, sheet.href!).href}")`,
    );

/**
 * 主畫面的樣式與主題搬過去（子視窗是空白頁，什麼都沒有）。之後才加的樣式與換主題也跟著：
 * 開機就開視窗時，有些腳本的樣式還沒放上來。
 */
function copyLook(target: Document) {
  const isStyle = (node: Node) =>
    node instanceof HTMLStyleElement ||
    (node instanceof HTMLLinkElement && node.rel === 'stylesheet');
  const append = (node: Node) => {
    // 外部樣式表抄主畫面已經載好的內容，不叫子視窗照網址重抓：
    // 程式開著時前端重建過的話舊網址抓不到，整個視窗會掉成沒樣式
    const sheet = node instanceof HTMLLinkElement ? node.sheet : null;
    if (sheet) {
      const style = target.createElement('style');
      style.textContent = textOf(sheet);
      target.head.append(style);
      return;
    }
    const copy = target.importNode(node, true) as Element;
    // 相對網址在空白頁裡找不到
    if (node instanceof HTMLLinkElement) copy.setAttribute('href', node.href);
    target.head.append(copy);
  };
  const theme = () =>
    [...document.documentElement.attributes].forEach(({ name, value }) =>
      target.documentElement.setAttribute(name, value),
    );
  [...document.head.childNodes].filter(isStyle).forEach(append);
  theme();
  target.body.className = document.body.className;
  target.body.style.margin = '0';

  const styles = new MutationObserver((records) =>
    records
      .flatMap((record) => [...record.addedNodes])
      .filter(isStyle)
      .forEach(append),
  );
  styles.observe(document.head, { childList: true });
  const themes = new MutationObserver(theme);
  themes.observe(document.documentElement, { attributes: true });
  target.defaultView!.addEventListener(
    'pagehide',
    () => {
      styles.disconnect();
      themes.disconnect();
    },
    { once: true },
  );
}

/** 開不出來回 null。其他注入腳本靠 `window.__paOfficePopup` 找到它。 */
export function openOfficeWindow(): PopupHost | null {
  const popup = window.open(
    'about:blank',
    'pa-office',
    `popup,${savedFeatures()}`,
  ) as PopupHost | null;
  if (!popup) return null;
  popup.document.title = '子母畫面 — 工坊';
  copyLook(popup.document);
  (window as HostWindow).__paOfficePopup = popup;
  // 主畫面重新整理時一起關掉，不留空殼
  window.addEventListener('pagehide', () => popup.close(), { once: true });
  return popup;
}

export function forgetOfficeWindow() {
  (window as HostWindow).__paOfficePopup = null;
  (window as HostWindow).__paUiChanged?.();
}
