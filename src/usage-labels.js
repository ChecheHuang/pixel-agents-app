// 用量條：pixel-agents 原生的顯示「剩餘 %」、重置倒數只在 hover 才出現，而且是英文。
// 改成跟 Claude Code 的 /usage 一樣：「目前工作階段」「本週（所有模型）」、已用 %、重置的實際時間，一直顯示。
// 資料從原生用量條元件的 props（limits）讀；原生外框保留（位置、終端機畫面的固定定位都沿用），裡面換成自己畫的。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  // 用量條外框的 aria-label 是「<provider> usage. Weekly: …」，zh-tw.js 不翻它，可以拿來找
  const USAGE_ROOT = '[aria-label*=" usage. Weekly:"]';
  const PANEL_CLASS = 'pa-usage';
  const REFRESH_MS = 1000;
  const IDLE_MS = 20000;
  const MAX_FIBER_HOPS = 10;
  const PERCENT_MAX = 100;
  const PERIODS = [
    { key: 'fiveHour', label: '目前工作階段', shortLabel: '工作階段' },
    { key: 'sevenDay', label: '本週（所有模型）', shortLabel: '本週' },
  ];
  // 視窗比這窄，置中的用量條會被右上角的按鈕蓋到「已用 %」：改成精簡版（短標題、短條、不顯示重置時間）
  const COMPACT_MAX_WIDTH_PX = 860;

  const css = `
    ${USAGE_ROOT} > :not(.${PANEL_CLASS}) { display: none !important; }
    /* 頁面字型是像素字，數字會比中文小一截；整塊改用系統字型 */
    /* 排法照 /usage：標題／條＋已用 %／重置時間，三行一組，兩組左右並排 */
    .${PANEL_CLASS} {
      display: flex; gap: 20px; font-size: 12px; line-height: 1.15;
      white-space: nowrap; color: var(--color-text, #ffffffe6); text-shadow: 1px 1px 0 var(--color-text-shadow, #000);
    }
    /* 頁面的像素字型規則優先權較高，要 !important 才蓋得過 */
    .${PANEL_CLASS}, .${PANEL_CLASS} * { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif !important; }
    .${PANEL_CLASS} .pa-usage-item { display: grid; grid-template-columns: 140px auto; column-gap: 8px; row-gap: 2px; align-items: center; }
    .${PANEL_CLASS} .pa-usage-title { grid-column: 1 / -1; font-weight: 600; }
    .${PANEL_CLASS} .pa-usage-track { height: 9px; background: var(--color-btn-hover, #565475); box-shadow: 1px 1px 0 var(--color-text-shadow, #000); }
    .${PANEL_CLASS} .pa-usage-fill { height: 100%; background: var(--color-accent-bright, #b9b8f2); }
    .${PANEL_CLASS} .pa-usage-used { font-weight: 600; }
    .${PANEL_CLASS} .pa-usage-reset { grid-column: 1 / -1; font-size: 11px; color: var(--color-text-muted, #ffffffb3); }
    .${PANEL_CLASS} .pa-usage-short { display: none; }
    @media (max-width: ${COMPACT_MAX_WIDTH_PX}px) {
      .${PANEL_CLASS} { gap: 12px; }
      .${PANEL_CLASS} .pa-usage-item { grid-template-columns: 64px auto; }
      .${PANEL_CLASS} .pa-usage-full, .${PANEL_CLASS} .pa-usage-reset { display: none; }
      .${PANEL_CLASS} .pa-usage-short { display: inline; }
    }
  `;

  const isSameDay = ({ a, b }) => a.toDateString() === b.toDateString();
  // 例：「下午 5:30」；不是今天就加日期「12/10 下午 2:00」
  const formatResetTime = ({ resetAt, now }) => {
    const time = resetAt.toLocaleTimeString('zh-TW', { hour: 'numeric', minute: '2-digit' }).replace(/^(上午|下午)/, '$1 ');
    if (isSameDay({ a: resetAt, b: now })) return time;
    return `${resetAt.getMonth() + 1}/${resetAt.getDate()} ${time}`;
  };

  const viewOf = ({ period, now }) => {
    if (!period) return { used: null, usedText: '', reset: '尚無資料' };
    const resetAt = new Date(period.resetsAt * 1000);
    if (resetAt <= now) return { used: 0, usedText: '已用 0%', reset: '已重置，等下一次更新' };
    const used = Math.min(PERCENT_MAX, Math.max(0, Math.round(period.usedPercentage)));
    return { used, usedText: `已用 ${used}%`, reset: `${formatResetTime({ resetAt, now })} 重置` };
  };

  const findLimits = (fiber, hops = 0) =>
    !fiber || hops > MAX_FIBER_HOPS
      ? undefined
      : 'limits' in (fiber.memoizedProps ?? {})
        ? fiber.memoizedProps.limits
        : findLimits(fiber.return, hops + 1);

  const createElement = ({ tag = 'div', className, parent }) => {
    const el = document.createElement(tag);
    el.className = className;
    parent.append(el);
    return el;
  };

  const createPanel = (root) => {
    const panel = document.createElement('div');
    panel.className = PANEL_CLASS;
    PERIODS.forEach(({ key, label, shortLabel }) => {
      const item = createElement({ className: 'pa-usage-item', parent: panel });
      item.dataset.period = key;
      const title = createElement({ tag: 'span', className: 'pa-usage-title', parent: item });
      createElement({ tag: 'span', className: 'pa-usage-full', parent: title }).textContent = label;
      createElement({ tag: 'span', className: 'pa-usage-short', parent: title }).textContent = shortLabel;
      const track = createElement({ className: 'pa-usage-track', parent: item });
      createElement({ className: 'pa-usage-fill', parent: track });
      createElement({ tag: 'span', className: 'pa-usage-used', parent: item });
      createElement({ tag: 'span', className: 'pa-usage-reset', parent: item });
    });
    root.append(panel);
    return panel;
  };

  const setText = ({ el, text }) => {
    if (el.textContent !== text) el.textContent = text;
  };

  const render = () => {
    const root = document.querySelector(USAGE_ROOT);
    if (!root) return;
    const panel = root.querySelector(`:scope > .${PANEL_CLASS}`) ?? createPanel(root);
    // 自己 fork 的 pixel-agents 有正式接口；官方版沒有，退回從 React 內部結構找
    const api = window.__pixelAgents;
    const limits = api ? api.getState()?.usageLimits : findLimits(window.__pixelAgentsApp.fiberOf(root));
    const now = new Date();
    PERIODS.forEach(({ key }) => {
      const { used, usedText, reset } = viewOf({ period: limits?.[key], now });
      const item = panel.querySelector(`.pa-usage-item[data-period="${key}"]`);
      const fill = item.querySelector('.pa-usage-fill');
      const width = `${used ?? 0}%`;
      if (fill.style.width !== width) fill.style.width = width;
      setText({ el: item.querySelector('.pa-usage-used'), text: usedText });
      setText({ el: item.querySelector('.pa-usage-reset'), text: reset });
    });
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    render();
    // 用量變了接口會通知；保底只為了更新「幾分鐘後重置」的字
    window.__paOnUiChange({ task: render, pollMs: REFRESH_MS, idleMs: IDLE_MS });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
