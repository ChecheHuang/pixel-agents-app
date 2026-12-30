// 抓起來排序：按住一個項目拖，跟著游標的是它的複製品，原位留虛線空格，被擠開的滑過去。
// 右下角工具列按鈕（voice-input.js）與設定裡的按鈕清單（settings-integration.js）共用。
// 用 pointer 事件：HTML5 拖放會被工坊的「拖檔案進視窗」接走。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  // 移動超過這麼多才算拖，不然是點一下
  const DRAG_START_PX = 6;
  const SLIDE_MS = 160;

  // 複製品掛在 body 下，靠 id 或父層套到的樣式會掉，所以照算出來的樣子抄一份
  const copyStyle = (from, to) => {
    const style = getComputedStyle(from);
    [...style].forEach((name) => to.style.setProperty(name, style.getPropertyValue(name)));
    [...from.children].forEach((child, index) => copyStyle(child, to.children[index]));
  };

  const liftCopy = (element, at) => {
    const rect = element.getBoundingClientRect();
    const ghost = element.cloneNode(true);
    copyStyle(element, ghost);
    // 只拿掉自己的 id；裡面的不能拿（SVG 靠 id 找漸層）
    ghost.removeAttribute('id');
    ghost.setAttribute('aria-hidden', 'true');
    const offset = { x: at.x - rect.left, y: at.y - rect.top };
    Object.assign(ghost.style, {
      position: 'fixed', margin: '0', right: 'auto', bottom: 'auto', width: `${rect.width}px`, height: `${rect.height}px`, boxSizing: 'border-box',
      zIndex: '3000', pointerEvents: 'none', opacity: '1', transform: 'scale(1.12) rotate(4deg)', boxShadow: '0 14px 28px rgba(0,0,0,0.55)',
      outline: '2px solid var(--color-accent, #5b4bd5)', transition: 'transform 120ms ease-out',
    });
    const follow = ({ x, y }) => Object.assign(ghost.style, { left: `${x - offset.x}px`, top: `${y - offset.y}px` });
    follow(at);
    document.body.append(ghost);
    return { ghost, follow };
  };

  // 換位置：先記舊位置，move() 排完再從舊位置滑到新位置
  const moveWithSlide = ({ items, move }) => {
    const before = new Map(items().map((item) => [item, item.getBoundingClientRect()]));
    move();
    before.forEach((old, item) => {
      const now = item.getBoundingClientRect();
      const dx = old.left - now.left;
      const dy = old.top - now.top;
      if (dx || dy) item.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration: SLIDE_MS, easing: 'ease-out' });
    });
  };

  /**
   * element：可以抓的項目；items：同一排的所有項目；move(target)：把 element 排到 target 現在的位置（要同步排好）；
   * ignore：按在這些子元素上不算抓
   */
  const attach = ({ element, items, move, ignore }) => {
    const drag = { wasDragged: false };
    // 拖完放開會多一個 click，不能讓它觸發原本的功能
    element.addEventListener(
      'click',
      (event) => {
        if (!drag.wasDragged) return;
        drag.wasDragged = false;
        event.stopImmediatePropagation();
      },
      true,
    );
    element.addEventListener('pointerdown', (start) => {
      if (start.button !== 0 || (ignore && start.target.closest(ignore))) return;
      drag.wasDragged = false;
      const lifted = { copy: null };
      const onMove = (event) => {
        const at = { x: event.clientX, y: event.clientY };
        if (!lifted.copy && Math.hypot(at.x - start.clientX, at.y - start.clientY) < DRAG_START_PX) return;
        if (!lifted.copy) {
          drag.wasDragged = true;
          lifted.copy = liftCopy(element, { x: start.clientX, y: start.clientY });
          element.setAttribute('data-pa-lifted', 'true');
          document.documentElement.setAttribute('data-pa-lifting', 'true');
        }
        lifted.copy.follow(at);
        const under = document.elementFromPoint(at.x, at.y);
        const target = items().find((item) => item.contains(under));
        // 還在滑動中的不算，免得來回跳
        if (target && target !== element && !target.getAnimations().length) moveWithSlide({ items, move: () => move(target) });
      };
      const onUp = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        window.removeEventListener('pointercancel', onUp);
        if (!lifted.copy) return;
        document.documentElement.removeAttribute('data-pa-lifting');
        const { ghost } = lifted.copy;
        const home = element.getBoundingClientRect();
        ghost.animate([{ left: `${home.left}px`, top: `${home.top}px`, transform: 'none' }], { duration: SLIDE_MS, easing: 'ease-in', fill: 'forwards' });
        // 用計時器收尾：視窗被蓋住時動畫不會跑完
        setTimeout(() => {
          ghost.remove();
          element.removeAttribute('data-pa-lifted');
        }, SLIDE_MS);
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      window.addEventListener('pointercancel', onUp);
    });
  };

  const style = document.createElement('style');
  style.textContent = `
    html[data-pa-lifting], html[data-pa-lifting] * { cursor: grabbing !important; user-select: none !important; }
    [data-pa-lifted] { outline: 2px dashed var(--color-accent, #5b4bd5) !important; outline-offset: -2px; opacity: 0.35 !important; }
  `;
  const install = () => document.head.append(style);
  if (document.head) install();
  else document.addEventListener('DOMContentLoaded', install);

  window.__paLiftDrag = Object.freeze({ attach });
})();
