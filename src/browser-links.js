// 內建瀏覽器每個分頁都注入（browser.rs 的 create_tab）：讓點連結開新分頁的方式跟 Chrome 一樣。
// - Ctrl／Cmd＋點、中鍵點：在背景開新分頁（加 Shift 就在前景開）。WebView2 對這些點法的處理跟 Chrome 不一樣，
//   所以這裡先攔下來，記下「要在背景開」，再用 window.open 開；browser.rs 收到開新視窗的要求時讀 __paLinkIntent 決定前景或背景
// - Shift＋點：Chrome 是開新視窗；工坊只有一個瀏覽器，改成在前景開新分頁
// - 一般點 target=_blank 的連結不攔，照常交給 browser.rs（前景開新分頁）
(() => {
  const MIDDLE_BUTTON = 1;
  const linkOf = (event) => event.target?.closest?.('a[href]');
  const isWebLink = (link) => /^https?:$/.test(link.protocol);
  const open = (event) => {
    const link = linkOf(event);
    if (!link || !isWebLink(link) || event.defaultPrevented) return;
    const isMiddle = event.button === MIDDLE_BUTTON;
    const isModified = event.ctrlKey || event.metaKey;
    if (!isMiddle && !isModified && !event.shiftKey) return;
    event.preventDefault();
    window.__paLinkIntent = { isBackground: (isMiddle || isModified) && !event.shiftKey, at: Date.now() };
    window.open(link.href, '_blank', 'noopener');
  };
  // 冒泡階段才處理：網頁自己的處理先跑，網頁取消了（preventDefault）就不開，跟 Chrome 一樣
  window.addEventListener('click', (event) => event.button === 0 && open(event));
  window.addEventListener('auxclick', (event) => event.button === MIDDLE_BUTTON && open(event));
  // 中鍵按在連結上不要進入自動捲動
  window.addEventListener('mousedown', (event) => event.button === MIDDLE_BUTTON && linkOf(event) && event.preventDefault(), true);
})();
