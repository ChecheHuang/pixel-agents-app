// 辦公室畫布的 Figma 式操作：按住空白鍵＋左鍵拖曳＝平移。
// pixel-agents 本身已有 Ctrl/⌘＋滾輪縮放、滾輪平移、中鍵拖曳平移；平移邏輯只認中鍵（button 1），
// 移動時只看滑鼠座標。所以空白鍵按住時把左鍵的按下／放開改成中鍵送給畫布，沿用原本的平移。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const MIDDLE_BUTTON = 1;
  const MIDDLE_BUTTONS_MASK = 4;

  let isSpaceHeld = false;
  let panCanvas = null;
  let hoveredCanvas = null;

  // 頭像卡片、終端機也是 canvas，只認辦公室那一張
  const asOfficeCanvas = (target) =>
    target instanceof HTMLCanvasElement && target.dataset.testid === 'office-canvas' ? target : null;

  // 打字的地方（終端機輸入、搜尋框）空白鍵照常輸入
  const isTyping = () => {
    const el = document.activeElement;
    return !!el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable);
  };

  const setCursor = (cursor) => {
    if (hoveredCanvas) hoveredCanvas.style.cursor = cursor;
  };

  const forwardAsMiddle = ({ type, source, canvas }) =>
    canvas.dispatchEvent(
      new MouseEvent(type, {
        bubbles: true,
        cancelable: true,
        clientX: source.clientX,
        clientY: source.clientY,
        button: MIDDLE_BUTTON,
        buttons: type === 'mousedown' ? MIDDLE_BUTTONS_MASK : 0,
      }),
    );

  window.addEventListener(
    'mousemove',
    (e) => {
      hoveredCanvas = asOfficeCanvas(e.target);
    },
    true,
  );

  window.addEventListener(
    'keydown',
    (e) => {
      if (e.code !== 'Space' || isTyping() || !hoveredCanvas) return;
      e.preventDefault();
      if (isSpaceHeld) return;
      isSpaceHeld = true;
      setCursor('grab');
    },
    true,
  );

  window.addEventListener(
    'keyup',
    (e) => {
      if (e.code !== 'Space' || !isSpaceHeld) return;
      isSpaceHeld = false;
      if (!panCanvas) setCursor('');
    },
    true,
  );

  window.addEventListener(
    'mousedown',
    (e) => {
      const canvas = asOfficeCanvas(e.target);
      if (!isSpaceHeld || e.button !== 0 || !canvas) return;
      e.preventDefault();
      e.stopPropagation();
      panCanvas = canvas;
      forwardAsMiddle({ type: 'mousedown', source: e, canvas });
    },
    true,
  );

  window.addEventListener(
    'mouseup',
    (e) => {
      if (!panCanvas || e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      forwardAsMiddle({ type: 'mouseup', source: e, canvas: panCanvas });
      panCanvas = null;
      setCursor(isSpaceHeld ? 'grab' : '');
    },
    true,
  );

  // 放開左鍵後瀏覽器仍會送 click，別讓它被當成點選角色
  window.addEventListener(
    'click',
    (e) => {
      if (!isSpaceHeld || !asOfficeCanvas(e.target)) return;
      e.preventDefault();
      e.stopPropagation();
    },
    true,
  );
})();
