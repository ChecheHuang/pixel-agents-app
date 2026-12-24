// Git 面板的右鍵選單與複製到剪貼簿。掛在 window.__paGitMenu：
//   show({ x, y, items })：在滑鼠位置開選單；items 是 { label, detail?, onClick, isDisabled? }（detail 是第二行小字說明）或 'separator'
//   close()：關掉選單
//   copyText(text)：複製文字，成功回 true
// 選單點選項目、點別處、按 Esc、視窗失焦或捲動時都會關閉；↑↓ 可以用鍵盤選。
(() => {
  const MENU_CLASS = 'pa-git-menu';
  const EDGE_GAP = 4;

  const state = { menu: null, stop: null };

  const close = () => {
    state.stop?.();
    state.menu?.remove();
    Object.assign(state, { menu: null, stop: null });
  };

  const buttonsOf = (menu) => [...menu.querySelectorAll('button:not(:disabled)')];

  const show = ({ x, y, items }) => {
    close();
    const menu = document.createElement('div');
    menu.className = MENU_CLASS;
    menu.setAttribute('role', 'menu');
    items.forEach((item) => {
      if (item === 'separator') return menu.append(document.createElement('hr'));
      const button = document.createElement('button');
      button.type = 'button';
      button.setAttribute('role', 'menuitem');
      button.textContent = item.label;
      if (item.detail) button.append(Object.assign(document.createElement('small'), { textContent: item.detail }));
      button.disabled = Boolean(item.isDisabled);
      button.addEventListener('click', () => {
        close();
        item.onClick();
      });
      menu.append(button);
    });
    document.body.append(menu);
    // 量過大小再放，免得超出視窗
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(EDGE_GAP, Math.min(x, window.innerWidth - width - EDGE_GAP))}px`;
    menu.style.top = `${Math.max(EDGE_GAP, Math.min(y, window.innerHeight - height - EDGE_GAP))}px`;

    const onPointerDown = (event) => {
      if (!menu.contains(event.target)) close();
    };
    const onKeyDown = (event) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        return close();
      }
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      event.stopPropagation();
      const buttons = buttonsOf(menu);
      const index = buttons.indexOf(document.activeElement);
      const step = event.key === 'ArrowDown' ? 1 : -1;
      buttons[(index + step + buttons.length) % buttons.length]?.focus();
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('blur', close);
    window.addEventListener('scroll', close, true);
    Object.assign(state, {
      menu,
      stop: () => {
        document.removeEventListener('pointerdown', onPointerDown, true);
        document.removeEventListener('keydown', onKeyDown, true);
        window.removeEventListener('blur', close);
        window.removeEventListener('scroll', close, true);
      },
    });
    buttonsOf(menu)[0]?.focus();
  };

  // 優先用瀏覽器的剪貼簿 API；不給用（沒有權限）就退回舊的 execCommand 做法
  const copyText = async (text) => {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      const area = document.createElement('textarea');
      area.value = text;
      Object.assign(area.style, { position: 'fixed', opacity: '0', pointerEvents: 'none' });
      document.body.append(area);
      area.select();
      const isCopied = document.execCommand('copy');
      area.remove();
      return isCopied;
    }
  };

  window.__paGitMenu = { show, close, copyText };
})();
