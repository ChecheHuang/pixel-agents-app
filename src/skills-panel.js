// 檔案面板「🧩 技能」頁籤的內容（掃描在 Rust 的 skills.rs；git.js 的 renderSkillsSidebar 呼叫 mount）：
// 列出這個 session 的資料夾能用的 skill，分組（最近用過、這個專案、個人、BMAD、外掛），可以搜尋。
// 點名稱＝把 /skill 送進這個 session 的終端機並按 Enter；✎＝先補一句要求或參數再送。
// 右鍵 skill：開啟 SKILL.md、在檔案總管顯示、刪除（只有專案與個人的，移到資源回收筒）。
// 最後一組是這個資料夾的 Claude 會載入的 MCP server（工具是給 Claude 用的，不能單獨執行）：點了問「要用它做什麼」，組成一句話送給 Claude。
// session 正在等你回答（權限確認、選項問答）時不送，免得送進去的字變成選了某個選項。
// 掛在 window.__paSkills：mount({ list, dir })、send(text)（把一行字送進正在看的 session，security-check.js 也用）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const ROOT_CLASS = 'pa-skills';
  const RECENT_KEY = 'pixel-agents-app:skills-recent';
  const MAX_RECENT = 6;
  // 同一個資料夾多久重掃一次（裝了新的 skill 時跟得上；掃一次只是幾十個小檔案）
  const RESCAN_MS = 30 * 1000;
  const SUMMARY_CHARS = 60;
  const SUBMIT_DELAY_MS = 150;
  const GROUPS = [
    { id: 'recent', label: '⭐ 最近用過' },
    { id: 'project', label: '📁 這個專案' },
    { id: 'personal', label: '👤 你個人的' },
    { id: 'bmad', label: '🎭 BMAD 角色與工具' },
    { id: 'plugin', label: '🧩 外掛' },
    { id: 'mcp', label: '🔌 MCP 工具（給 Claude 用）' },
  ];
  // 一開始收起來的組（數量多、不常用）
  const COLLAPSED_AT_START = ['bmad', 'plugin'];

  const app = () => window.__pixelAgentsApp;
  const visibleXterm = () => [...document.querySelectorAll('.xterm')].find((el) => el.offsetParent !== null) ?? null;

  const readRecent = () => {
    try {
      return JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]');
    } catch {
      return [];
    }
  };
  const rememberRecent = (command) => {
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify([command, ...readRecent().filter((other) => other !== command)].slice(0, MAX_RECENT)));
    } catch {
      // 存不進去就只是「最近用過」不會更新
    }
  };

  // 說明的第一句（純計算）：清單上只放一行，完整說明在滑鼠停留的提示裡
  const summaryOf = (text) => {
    const first = text.split(/(?<=[。！？!?])|(?<=\.)\s/)[0].trim();
    return first.length > SUMMARY_CHARS ? `${first.slice(0, SUMMARY_CHARS)}…` : first;
  };
  // 照搜尋字過濾、分組（純計算）；搜尋時不看「最近用過」，免得同一個出現兩次
  const sectionsOf = ({ skills, query, recent }) => {
    const words = query.trim().toLowerCase();
    const matches = (skill) => !words || `${skill.name} ${skill.description}`.toLowerCase().includes(words);
    const shown = skills.filter(matches);
    const recentSkills = words ? [] : recent.map((command) => skills.find((skill) => skill.command === command)).filter(Boolean);
    return GROUPS.map((group) => ({ ...group, skills: group.id === 'recent' ? recentSkills : shown.filter((skill) => skill.group === group.id) })).filter((section) => section.skills.length > 0);
  };

  const sendToShownSession = async (text) => {
    const shownId = app().terminalState().shownAgentId;
    const xterm = visibleXterm();
    const terminal = xterm ? app().terminalOf(xterm) : null;
    if (!terminal) return window.__paUi.notice({ title: '找不到目前的終端機' });
    // 權限確認、選項問答的畫面送字會變成選了某個選項
    if (app().waitingAgents?.().some((waiting) => waiting.agentId === shownId)) return window.__paUi.notice({ title: '這個 session 正在等你回答', lines: ['先處理完再試一次。'] });
    try {
      await app().ensureClaude(shownId);
    } catch (error) {
      return window.__paUi.notice({ title: '沒有送出', lines: [error.message] });
    }
    terminal.paste(text);
    setTimeout(() => terminal.input('\r'), SUBMIT_DELAY_MS);
    terminal.focus();
  };
  const run = ({ skill, extra = '' }) => {
    rememberRecent(skill.command);
    sendToShownSession(extra ? `${skill.command} ${extra}` : skill.command);
  };
  // MCP：一定要說要做什麼（MCP 本身不能單獨執行），組成一句話請 Claude 用它的工具
  const runMcp = async (server) => {
    const task = await window.__paUi.ask({ title: `請 Claude 用 ${server.name}`, lines: [`來源：${server.description}`, '要用它做什麼？'], placeholder: '例如：打開 localhost:3000 截圖看版面', okText: '送出' });
    if (!task) return;
    sendToShownSession(`請用 ${server.name} 這個 MCP 的工具：${task}`);
  };
  const runWithNote = async (skill) => {
    const extra = await window.__paUi.ask({ title: skill.command, lines: [summaryOf(skill.description), '補一句要求或參數（可以留空）：'], okText: '送出', isEmptyAllowed: true });
    if (extra === null) return;
    run({ skill, extra });
  };

  const make = ({ tag = 'div', className = '', text = '', attributes = {} }) => {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text) element.textContent = text;
    Object.entries(attributes).forEach(([key, value]) => element.setAttribute(key, value));
    return element;
  };

  // 資料夾 → { skills, at, error }；每個資料夾同時只掃一次
  const cache = new Map();
  const loading = new Set();
  const ui = { query: '', collapsed: new Set(COLLAPSED_AT_START) };

  const mcpRowOf = (server) => {
    const row = make({ className: 'pa-skills-row' });
    const main = make({ tag: 'button', className: 'pa-skills-main', attributes: { type: 'button', title: `${server.name}（${server.description}）\n點了說要用它做什麼，再送給 Claude` } });
    main.append(make({ tag: 'span', className: 'pa-skills-name', text: server.name }), make({ tag: 'span', className: 'pa-skills-desc', text: server.description }));
    main.addEventListener('click', () => runMcp(server));
    row.append(main);
    return row;
  };
  const showError = (title) => (error) => window.__paUi.notice({ title, lines: [String(error?.message ?? error)] });
  const deleteSkill = async ({ skill, root, dir }) => {
    const isSure = await window.__paUi.confirm({ title: `刪除 ${skill.command}？`, lines: ['整個 skill 資料夾會移到資源回收筒，需要時可以從那裡還原。', skill.path.replace(/[\\/]SKILL\.md$/, '')], okText: '刪除' });
    if (!isSure) return;
    try {
      await invoke('skill_delete', { dir, path: skill.path });
    } catch (error) {
      return showError('刪不掉這個 skill')(error);
    }
    load({ root, dir });
  };
  const showMenu = ({ event, skill, root, dir }) => {
    event.preventDefault();
    window.__paGitMenu?.show({
      x: event.clientX,
      y: event.clientY,
      items: [
        { label: '開啟 SKILL.md', onClick: () => invoke('skill_open', { path: skill.path }).catch(showError('打不開 SKILL.md')) },
        { label: '在檔案總管顯示', onClick: () => invoke('skill_reveal', { path: skill.path }).catch(showError('打不開資料夾')) },
        ...(skill.isDeletable ? ['separator', { label: '刪除（移到資源回收筒）…', onClick: () => deleteSkill({ skill, root, dir }) }] : []),
      ],
    });
  };

  const rowOf = ({ skill, root, dir }) => {
    if (skill.kind === 'mcp') return mcpRowOf(skill);
    const row = make({ className: 'pa-skills-row' });
    const main = make({ tag: 'button', className: 'pa-skills-main', attributes: { type: 'button', title: `${skill.command}\n\n${skill.description}` } });
    main.append(make({ tag: 'span', className: 'pa-skills-name', text: skill.name }), make({ tag: 'span', className: 'pa-skills-desc', text: summaryOf(skill.description) }));
    main.addEventListener('click', () => run({ skill }));
    const note = make({ tag: 'button', className: 'pa-skills-note', text: '✎', attributes: { type: 'button', title: '先補一句要求或參數再送出', 'aria-label': `${skill.name}：補一句再送出` } });
    note.addEventListener('click', () => runWithNote(skill));
    row.append(main, note);
    row.addEventListener('contextmenu', (event) => showMenu({ event, skill, root, dir }));
    return row;
  };

  const renderGroups = ({ root, dir }) => {
    const holder = root.querySelector('.pa-skills-groups');
    const entry = cache.get(dir);
    if (!entry) return holder.replaceChildren(make({ className: 'pa-git-empty', text: '讀取中…' }));
    if (entry.error) return holder.replaceChildren(make({ className: 'pa-git-error', text: entry.error }));
    const sections = sectionsOf({ skills: entry.skills, query: ui.query, recent: readRecent() });
    if (sections.length === 0) return holder.replaceChildren(make({ className: 'pa-git-empty', text: ui.query ? '找不到符合的 skill' : '這裡沒有可以用的 skill' }));
    const isSearching = Boolean(ui.query.trim());
    holder.replaceChildren(
      ...sections.flatMap((section) => {
        const isCollapsed = !isSearching && ui.collapsed.has(section.id);
        const header = make({ tag: 'button', className: 'pa-skills-group', text: `${isCollapsed ? '▸' : '▾'} ${section.label}（${section.skills.length}）`, attributes: { type: 'button', 'aria-expanded': String(!isCollapsed) } });
        header.addEventListener('click', () => {
          if (ui.collapsed.has(section.id)) ui.collapsed.delete(section.id);
          else ui.collapsed.add(section.id);
          renderGroups({ root, dir });
        });
        return [header, ...(isCollapsed ? [] : section.skills.map((skill) => rowOf({ skill, root, dir })))];
      }),
    );
  };

  const load = async ({ root, dir }) => {
    if (loading.has(dir)) return;
    loading.add(dir);
    try {
      const skills = await invoke('skills_list', { dir });
      cache.set(dir, { skills, at: Date.now(), error: null });
    } catch (error) {
      cache.set(dir, { skills: [], at: Date.now(), error: `讀不到 skill：${String(error?.message ?? error)}` });
    } finally {
      loading.delete(dir);
    }
    if (root.isConnected && root.dataset.dir === dir) renderGroups({ root, dir });
  };

  // git.js 每次重畫側欄都會呼叫：同一個資料夾就留著（搜尋框的字與焦點不動），太久沒掃就背景重掃
  const mount = ({ list, dir }) => {
    if (!dir) return list.replaceChildren(make({ className: 'pa-git-empty', text: '這個 session 沒有資料夾' }));
    const existing = list.querySelector(`:scope > .${ROOT_CLASS}`);
    if (existing && existing.dataset.dir === dir) {
      if (Date.now() - (cache.get(dir)?.at ?? 0) > RESCAN_MS) load({ root: existing, dir });
      return;
    }
    const root = make({ className: ROOT_CLASS });
    root.dataset.dir = dir;
    const search = make({ tag: 'input', className: 'pa-skills-search', attributes: { type: 'search', placeholder: '🔎 搜尋 skill 或 MCP（名稱或說明）', spellcheck: 'false' } });
    search.value = ui.query;
    search.addEventListener('input', () => {
      ui.query = search.value;
      renderGroups({ root, dir });
    });
    // 終端機的快捷鍵不要吃到這裡打的字
    search.addEventListener('keydown', (event) => event.stopPropagation());
    root.append(search, make({ className: 'pa-skills-groups' }));
    list.replaceChildren(root);
    renderGroups({ root, dir });
    if (!cache.has(dir) || Date.now() - cache.get(dir).at > RESCAN_MS) load({ root, dir });
  };

  const css = `
    .${ROOT_CLASS} { display: flex; flex-direction: column; }
    /* 全頁的像素字型會直接套到每個元素上：清單用好讀的系統字型（--pa-font 在 ui-kit.js） */
    .${ROOT_CLASS}, .${ROOT_CLASS} * { font-family: var(--pa-font) !important; }
    .${ROOT_CLASS} .pa-skills-search {
      position: sticky; top: 0; z-index: 1; margin: 8px 10px; padding: 5px 8px; font: inherit; color: inherit;
      background: var(--color-bg-dark, #181828); border: 1px solid var(--pa-git-line, #4a4a6a); outline: none;
    }
    .${ROOT_CLASS} .pa-skills-search:focus { border-color: var(--color-accent-bright, #8b7bff); }
    .${ROOT_CLASS} .pa-skills-group {
      display: block; width: 100%; padding: 8px 12px 4px; text-align: left; font: inherit; font-size: 12px; cursor: pointer;
      color: var(--color-text-muted, #ffffff80); background: none; border: 0;
    }
    .${ROOT_CLASS} .pa-skills-row { display: flex; align-items: stretch; }
    .${ROOT_CLASS} .pa-skills-row:hover { background: var(--color-panel-hover, #ffffff14); }
    .${ROOT_CLASS} .pa-skills-main {
      flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; padding: 4px 6px 4px 16px; text-align: left; cursor: pointer;
      font: inherit; color: inherit; background: none; border: 0;
    }
    .${ROOT_CLASS} .pa-skills-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .${ROOT_CLASS} .pa-skills-desc { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    .${ROOT_CLASS} .pa-skills-note { flex: none; width: 28px; padding: 0; cursor: pointer; font: inherit; color: inherit; background: none; border: 0; opacity: 0; }
    .${ROOT_CLASS} .pa-skills-row:hover .pa-skills-note, .${ROOT_CLASS} .pa-skills-note:focus-visible { opacity: .75; }
    .${ROOT_CLASS} .pa-skills-note:hover { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
  `;

  window.__paSkills = { mount, send: sendToShownSession };
  const start = () => document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
