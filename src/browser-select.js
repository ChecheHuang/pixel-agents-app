// 內建瀏覽器的「送給 Claude」：瀏覽器視窗（dist/browser-window.html）的對話列送出時，截圖已存成檔，
// 這裡組成訊息、切到選定的 Claude agent，貼進它的終端機並按 Enter。
// - 訊息：每個選取的來源網頁、範圍中心元素的 CSS 選擇器、標籤、文字、主要屬性、截圖路徑（@路徑），最後是使用者打的字
// - 送給誰：對話列「送給」選的；沒選（或那個 session 已經不在）就送給那一頁屬於的 session，再沒有就是最近看過的 Claude
// 掛在 window.__paBrowserSelect：deliver(id, payload)、claudeAgents()、defaultTarget()（browser.js 組「送給」選單用）、pasteToClaude({ agentId, message })（desktop-panel.js 也用）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const REPLY_SUBMIT_DELAY_MS = 150;
  const SWITCH_WAIT_MS = 6000;
  const POLL_MS = 150;
  const TRACK_MS = 400;
  const TOAST_MS = 2600;
  const MAX_DOM_HTML_FOR_MESSAGE = 1500;
  const KIND_LABEL = { region: '✂ 截圖', element: '▢ 元素' };
  // 自己的「終端機」「瀏覽器」角色不是 Claude
  const NON_CLAUDE_NAME = /^(終端機|瀏覽器)( \d+)?$/;

  const app = () => window.__pixelAgentsApp;
  const isClaudeAgent = (agentId) => agentId != null && (Boolean(app().sessionOf(agentId)) || !NON_CLAUDE_NAME.test(app().agentNameOf?.(agentId) ?? ''));
  const claudeAgents = () => app().terminalState().agentIds.filter(isClaudeAgent);
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;

  // 最近看過的 Claude agent：「送給」的預設
  const tracked = { lastClaude: null };
  const defaultTarget = () => (claudeAgents().includes(tracked.lastClaude) ? tracked.lastClaude : (claudeAgents()[0] ?? null));

  let toastTimer = null;
  const toast = (text) => {
    const el = document.getElementById('pa-browser-toast') ?? Object.assign(document.createElement('div'), { id: 'pa-browser-toast' });
    el.textContent = text;
    el.hidden = false;
    document.body.append(el);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (el.hidden = true), TOAST_MS);
  };

  // 組訊息（純計算）：每個選取的來源、元素資訊、截圖路徑，最後是你說的話
  const composeMessage = ({ attachments, imagePaths, text }) => {
    const first = attachments[0];
    const lines = [`關於網頁《${first?.title || '（沒有標題）'}》${first?.url ? `（${first.url}）` : ''}：`];
    attachments.forEach((attachment, index) => {
      lines.push(`【選取 ${index + 1}】${KIND_LABEL[attachment.kind].replace(/^\S+ /, '')}`);
      const { dom } = attachment;
      if (dom) {
        lines.push(`選擇器：${dom.selector}`, `標籤：<${dom.tag}>${dom.text ? `　文字：「${dom.text}」` : ''}`);
        const attributes = Object.entries(dom.attributes ?? {}).map(([name, value]) => `${name}="${value}"`).join(' ');
        if (attributes) lines.push(`屬性：${attributes}`);
        if (attachment.kind === 'element') lines.push(`HTML：${dom.html.slice(0, MAX_DOM_HTML_FOR_MESSAGE)}${dom.isHtmlTruncated ? '…（已截斷）' : ''}`);
      }
      if (imagePaths[index]) lines.push(`截圖：@${imagePaths[index]}`);
      if (attachment.note) lines.push(attachment.note);
    });
    if (text) lines.push(text);
    return lines.join('\n');
  };

  const waitForAgent = (agentId) =>
    new Promise((resolve, reject) => {
      const deadline = Date.now() + SWITCH_WAIT_MS;
      const poll = () => {
        if (app().terminalState().shownAgentId === agentId && visibleXterm()) return resolve(app().terminalOf(visibleXterm()));
        if (Date.now() > deadline) return reject(new Error('切不到那個 agent'));
        setTimeout(poll, POLL_MS);
      };
      poll();
    });

  // 切到選定的 Claude agent 再貼、送出
  const pasteToClaude = async ({ agentId, message }) => {
    if (app().terminalState().shownAgentId !== agentId) app().activateAgent?.(agentId);
    const terminal = await waitForAgent(agentId);
    await app().ensureClaude(agentId);
    terminal.paste(message);
    setTimeout(() => terminal.input('\r'), REPLY_SUBMIT_DELAY_MS);
  };

  // 瀏覽器視窗的對話列送出（browser.rs 的 browser_pop_send 轉來）：id 是那一頁所在的組
  const deliver = async (id, { attachments, imagePaths, text, agentId: chosen = null }) => {
    const agentId = claudeAgents().includes(chosen) ? chosen : (window.__paWorkspace?.ownerOf(id) ?? defaultTarget());
    if (agentId == null) return toast('找不到 Claude agent，先開一個 Claude 再送');
    try {
      await pasteToClaude({ agentId, message: composeMessage({ attachments, imagePaths, text }) });
      toast(`✓ 已送出給 ${app().agentNameOf?.(agentId) || 'Claude'}`);
    } catch (error) {
      toast(`送出失敗：${window.__paUi.friendlyError(error)}`);
    }
  };

  const css = `
    #pa-browser-toast {
      position: fixed; z-index: 1001; top: 16px; right: 16px; padding: 8px 16px; max-width: 70vw;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", sans-serif;
    }
    #pa-browser-toast[hidden] { display: none; }
  `;

  window.__paBrowserSelect = { deliver, claudeAgents, defaultTarget, pasteToClaude };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css;
    document.head.append(style);
    window.__paEvery(() => {
      const shown = app().terminalState().shownAgentId;
      if (isClaudeAgent(shown)) tracked.lastClaude = shown;
    }, TRACK_MS);
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
