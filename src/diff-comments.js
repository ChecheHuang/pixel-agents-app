// diff 逐行留言與選取回報的畫面部分，掛在 git.js 的並排 diff 上（純計算在 diff-review.js）。
// - 滑鼠移到行號出現 💬，點了在那行下面開輸入框；攢好之後從 diff 標題列一次貼進 Claude 的輸入列，由使用者自己按 Enter。貼出去就清空
// - 在 diff 裡選取文字，會跟檔案檢視一樣回報給這個 agent 的 Claude（Rust 的 ide_selection）
// 掛在 window.__paDiffComments。
(() => {
  const review = window.__paDiffReview;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!review || !invoke) return;

  const SIDE_LABELS = { left: '舊版', right: '新版' };
  const SELECTION_REPORT_MS = 250;
  // 離開輸入框後補畫被擋下的重畫：晚一點，讓造成離開的那一下點擊先完成
  const HELD_RENDER_MS = 400;
  // 普通終端機與瀏覽器角色不是 Claude：貼進去會被當成指令
  const NON_CLAUDE_NAME = /^(終端機|瀏覽器)( \d+)?$/;

  // element、iconButton、showToast：git.js 的共用元件；requestRender：請 Git 面板重畫
  const create = ({ app, element, iconButton, showToast, requestRender }) => {
    // agentId → { comments, draft }；draft：正在寫的那一則 { ...留言欄位, wantsFocus }，沒有就是 null
    const byAgent = new Map();
    const stateOf = (agentId) => byAgent.get(agentId) ?? { comments: [], draft: null };
    const update = ({ agentId, change }) => byAgent.set(agentId, { ...stateOf(agentId), ...change });
    // 畫出來的 diff（格線元素）→ 它是哪個檔案的哪個版本，選取回報用
    const contexts = new WeakMap();
    const held = { isWaiting: false };

    const isClaude = (agentId) => Boolean(app().sessionOf(agentId)) || !NON_CLAUDE_NAME.test(app().agentNameOf?.(agentId) ?? '');

    // 那一行的原文（blame 的字是後來加在行尾的，不算）
    const codeNodesOf = (cell) => [...(cell.querySelector('.pa-git-code')?.childNodes ?? [])].filter((node) => !node.classList?.contains('pa-git-blame'));
    const lineTextOf = (cell) => codeNodesOf(cell).map((node) => node.textContent).join('');
    const cellAt = ({ grid, side, no }) => grid.querySelector(`.pa-git-cell[data-side="${side}"][data-no="${no}"]`);

    // ---- 留言 ----

    // 正在寫的存成留言（空白的等於不要了）
    const commitDraft = (agentId) => {
      const { comments, draft } = stateOf(agentId);
      if (!draft) return;
      const { wantsFocus, ...comment } = draft;
      update({ agentId, change: { comments: review.withComment({ comments, comment }), draft: null } });
    };

    const textButton = ({ text, title, onClick }) => {
      const button = element({ tag: 'button', className: 'pa-diff-comment-button', text, attributes: { type: 'button', title } });
      // 按鈕不搶焦點：輸入框一失去焦點就可能重畫，這一下點擊會落空
      button.addEventListener('mousedown', (event) => event.preventDefault());
      button.addEventListener('click', (event) => {
        event.stopPropagation();
        onClick();
      });
      return button;
    };

    const blockOf = ({ side, no, className }) => {
      const block = element({ tag: 'div', className: `pa-diff-comment ${className}` });
      block.append(element({ tag: 'span', className: 'pa-diff-comment-where', text: `💬 ${SIDE_LABELS[side]}第 ${no} 行` }));
      return block;
    };

    const editorBlock = ({ context, draft }) => {
      const { agentId } = context;
      const block = blockOf({ ...draft, className: 'is-editing' });
      const input = element({ tag: 'textarea', className: 'pa-diff-comment-input', attributes: { rows: '2', placeholder: '要跟 Claude 說什麼？Enter 存起來、Shift+Enter 換行、Esc 取消', 'aria-label': '這一行的留言' } });
      input.value = draft.text;
      const save = () => {
        commitDraft(agentId);
        requestRender();
      };
      const cancel = () => {
        update({ agentId, change: { draft: null } });
        requestRender();
      };
      input.addEventListener('input', () => update({ agentId, change: { draft: { ...stateOf(agentId).draft, text: input.value } } }));
      input.addEventListener('keydown', (event) => {
        // 按鍵不要傳給底下的終端機或快捷鍵；輸入法選字中的 Enter、Esc 是給輸入法的
        event.stopPropagation();
        if (event.isComposing) return;
        if (event.key === 'Enter' && !event.shiftKey) {
          event.preventDefault();
          save();
        }
        if (event.key === 'Escape') cancel();
      });
      input.addEventListener('blur', () => {
        if (!held.isWaiting) return;
        held.isWaiting = false;
        setTimeout(requestRender, HELD_RENDER_MS);
      });
      block.append(input, textButton({ text: '存起來', title: '存起來，之後一次送出（Enter）', onClick: save }), textButton({ text: '取消', title: '不留這則（Esc）', onClick: cancel }));
      return { block, input };
    };

    const commentBlock = ({ context, comment, isMoved }) => {
      const { agentId } = context;
      const block = blockOf({ ...comment, className: '' });
      const edit = () => {
        commitDraft(agentId);
        update({ agentId, change: { draft: { ...comment, wantsFocus: true } } });
        requestRender();
      };
      const remove = () => {
        update({ agentId, change: { comments: review.withoutComment({ comments: stateOf(agentId).comments, target: comment }) } });
        requestRender();
      };
      block.append(element({ tag: 'span', className: 'pa-diff-comment-text', text: comment.text }));
      if (isMoved) block.append(element({ tag: 'span', className: 'pa-diff-comment-moved', text: '這行後來變了', attributes: { title: `留言時這行是：${comment.line}` } }));
      block.append(textButton({ text: '改', title: '改這則留言', onClick: edit }), textButton({ text: '刪', title: '刪掉這則留言', onClick: remove }));
      return block;
    };

    const drawBlocks = ({ grid, context }) => {
      grid.querySelectorAll('.pa-diff-comment').forEach((block) => block.remove());
      const { comments, draft } = stateOf(context.agentId);
      const isHere = (entry) => entry.scope === context.scope;
      comments.filter((comment) => isHere(comment) && !(draft && review.commentAt({ comments: [draft], target: comment }))).forEach((comment) => {
        const cell = cellAt({ grid, ...comment });
        cell?.parentElement.after(commentBlock({ context, comment, isMoved: lineTextOf(cell) !== comment.line }));
      });
      if (!draft || !isHere(draft)) return;
      const row = cellAt({ grid, ...draft })?.parentElement;
      if (!row) return;
      const { block, input } = editorBlock({ context, draft });
      row.after(block);
      if (!draft.wantsFocus) return;
      update({ agentId: context.agentId, change: { draft: { ...draft, wantsFocus: false } } });
      // 這時格線還沒接回頁面，等這次重畫做完再給焦點。不用 requestAnimationFrame：畫面更新慢的時候，先打的幾個字會漏掉
      queueMicrotask(() => {
        if (!input.isConnected) return;
        input.focus();
        input.setSelectionRange(input.value.length, input.value.length);
        block.scrollIntoView({ block: 'nearest' });
      });
    };

    // git.js 每次畫好一個 diff 時呼叫。context：{ agentId, dir, scope, path, absolutePath, version, isWorktree }
    // version 是給 Claude 看的版本說明；isWorktree＝右邊就是目前的檔案內容
    const attach = ({ grid, context }) => {
      contexts.set(grid, context);
      grid.addEventListener('click', (event) => {
        const cell = event.target.closest('.pa-git-no')?.closest('.pa-git-cell[data-no]');
        if (!cell) return;
        // 點行號是留言，不要再觸發「點一行看 blame」
        event.stopImmediatePropagation();
        const { agentId, scope, path, version } = context;
        const target = { scope, side: cell.dataset.side, no: Number(cell.dataset.no) };
        commitDraft(agentId);
        const existing = review.commentAt({ comments: stateOf(agentId).comments, target });
        update({ agentId, change: { draft: { ...target, path, version, line: lineTextOf(cell), text: existing?.text ?? '', wantsFocus: true } } });
        requestRender();
      });
      drawBlocks({ grid, context });
    };

    // 正在這個 diff 的輸入框打字時先不要重畫：換掉輸入框會打斷輸入法選字。離開輸入框後再補畫
    const holdsRender = ({ diffEl, agentId, scope }) => {
      const input = document.activeElement;
      const context = contexts.get(input?.closest?.('.pa-git-sbs'));
      const { draft } = stateOf(agentId);
      const isHeld = Boolean(draft && input) && !draft.wantsFocus && input.matches('.pa-diff-comment-input') && diffEl.contains(input) && context?.agentId === agentId && context.scope === scope;
      if (isHeld) held.isWaiting = true;
      return isHeld;
    };

    const send = (agentId) => {
      if (!isClaude(agentId)) return showToast('目前看的不是 Claude，沒有貼出去');
      const terminal = window.__pixelAgents?.getTerminal(agentId);
      if (!terminal) return showToast('找不到終端機，沒有貼出去');
      commitDraft(agentId);
      terminal.paste(review.composeMessage(stateOf(agentId).comments));
      byAgent.delete(agentId);
      requestRender();
      terminal.focus();
      showToast('已貼到 Claude 的輸入列，按 Enter 送出');
    };

    // diff 標題列的送出鈕；這個 agent 沒有留言就是 null（數的是所有檔案的，不只目前這個）
    const sendButton = (agentId) => {
      const count = stateOf(agentId).comments.length;
      if (count === 0) return null;
      const button = iconButton({ text: `💬 送出 ${count} 則留言`, title: '把所有檔案的留言貼進 Claude 的輸入列（還要自己按 Enter）', onClick: () => send(agentId) });
      button.classList.add('pa-diff-comment-send');
      return button;
    };

    // ---- 選取回報 ----

    const reported = { timer: null, key: null };

    // 選取的端點在這一格裡時，是那行的第幾個字；不在就是 null（選取從別行跨過來）
    const characterIn = ({ cell, node, offset }) => {
      const code = cell.querySelector('.pa-git-code');
      if (!code?.contains(node)) return null;
      const range = document.createRange();
      range.setStart(code, 0);
      range.setEnd(node, offset);
      // 行尾的 blame 不是程式碼
      return Math.min(range.toString().length, lineTextOf(cell).length);
    };

    // 左右兩側在 DOM 裡是交錯的，跨行選取會兩側都選到：只取開始拖曳的那一側
    const selectionIn = ({ grid, selection }) => {
      const elementOf = (node) => (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement);
      const side = elementOf(selection.anchorNode)?.closest('.pa-git-cell')?.dataset.side;
      const range = selection.getRangeAt(0);
      const cells = side ? [...grid.querySelectorAll(`.pa-git-cell[data-side="${side}"][data-no]`)].filter((cell) => range.intersectsNode(cell)) : [];
      if (cells.length === 0) return null;
      const [first, last] = [cells[0], cells[cells.length - 1]];
      const startCharacter = characterIn({ cell: first, node: range.startContainer, offset: range.startOffset }) ?? 0;
      const endCharacter = characterIn({ cell: last, node: range.endContainer, offset: range.endOffset }) ?? lineTextOf(last).length;
      const text = cells
        .map((cell) => lineTextOf(cell).slice(cell === first ? startCharacter : 0, cell === last ? endCharacter : undefined))
        .join('\n');
      return { side, text, startLine: Number(first.dataset.no) - 1, startCharacter, endLine: Number(last.dataset.no) - 1, endCharacter };
    };

    const reportSelection = () => {
      const selection = document.getSelection();
      if (!selection?.rangeCount) return;
      const node = selection.anchorNode;
      const grid = (node?.nodeType === Node.ELEMENT_NODE ? node : node?.parentElement)?.closest('.pa-git-sbs');
      const context = grid && contexts.get(grid);
      if (!context) return;
      const picked = selectionIn({ grid, selection });
      if (!picked) return;
      // 單純點一下不回報；但之前回報過選取的話要告訴 Claude 已經取消，不然它一直以為還選著
      if (!picked.text && !reported.key) return;
      const { side, text, ...range } = picked;
      const session = app().sessionOf(context.agentId) ?? null;
      const key = text ? JSON.stringify([session, context.scope, side, range]) : null;
      if (key === reported.key) return;
      reported.key = key;
      // 選取的格式只有檔案與行號：不是目前檔案內容的（舊版、commit、暫存區）把版本寫在內容前面，免得 Claude 拿行號去對現在的檔案
      const isCurrent = context.isWorktree && side === 'right';
      const note = text && !isCurrent ? `（diff 的${SIDE_LABELS[side]}，${context.version}；行號是那個版本的）\n` : '';
      invoke('ide_selection', { session, dir: context.dir, selection: { filePath: context.absolutePath, text: `${note}${text}`, ...range } }).catch(() => {});
    };
    // selectionchange 拖曳時一直觸發：停下來才回報。選取不在 diff 裡就不用排
    document.addEventListener('selectionchange', () => {
      const node = document.getSelection()?.anchorNode;
      if (!(node?.nodeType === Node.ELEMENT_NODE ? node : node?.parentElement)?.closest('.pa-git-sbs')) return;
      clearTimeout(reported.timer);
      reported.timer = setTimeout(reportSelection, SELECTION_REPORT_MS);
    });

    // 這個 agent 的留言與草稿；沒有就是 null。每次改動都換一個新物件，所以「同一個物件」就是沒變（git.js 用來判斷 diff 要不要重畫）
    const snapshotOf = (agentId) => byAgent.get(agentId) ?? null;

    return { attach, holdsRender, sendButton, snapshotOf };
  };

  window.__paDiffComments = { create };
})();
