// 在 pixel-agents 的「設定」面板最下面加兩列：「安裝到 Claude Desktop」（原本在選單列的「整合」選單，現在選單列拿掉了）、
// 「用 HTML 回答」開關（answer-me-with-html skill 要不要在有圖比較好懂時主動產生頁面，預設只在使用者要求時才用）。
// 面板是 React 畫的，開啟時才存在：用 MutationObserver 等它出現，複製面板裡既有列（「匯出格局」）的樣式，點了呼叫 Rust 的 install_claude_desktop_mcp。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const ROW_ATTRIBUTE = 'data-pa-install-mcp';
  const ANCHOR_TEXT = '匯出格局';
  const LABEL = '連到 Claude Desktop';
  // 狀態放列尾，動作說明放滑鼠提示
  const STATE_TAILS = { ok: '已連線', stale: '路徑過期', 'not-installed': '尚未連線', 'no-desktop': '沒找到 Claude Desktop' };
  const STATE_HINTS = {
    ok: '點一下重新安裝。',
    stale: '路徑過期了：點一下更新，之後要重開 Claude Desktop。',
    'not-installed': '點一下安裝。',
    'no-desktop': '這台電腦沒找到 Claude Desktop。',
  };
  const HTML_ROW_ATTRIBUTE = 'data-pa-html-proactive';
  const VOICE_ROW_ATTRIBUTE = 'data-pa-voice-hotkey';
  const TEMPLATE_ROW_ATTRIBUTE = 'data-pa-html-template';
  const CLEAR_TEMPLATE_ROW_ATTRIBUTE = 'data-pa-html-template-clear';
  // 模板轉成的自訂主題名稱：固定一個，重新上傳就覆蓋（跟 main.rs 的 TEMPLATE_THEME 一致）
  const TEMPLATE_THEME = 'my-template';

  // 面板裡既有的一列（按鈕，裡面一個 span 放文字）：拿來當樣式範本與插入位置的參考
  const anchorRow = () =>
    [...document.querySelectorAll('button')].find((button) => button.children.length === 1 && button.firstElementChild?.textContent.trim() === ANCHOR_TEXT) ?? null;

  const createRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute(ROW_ATTRIBUTE, 'true');
    const label = document.createElement('span');
    label.textContent = LABEL;
    row.append(label);
    const baseTitle = '把這個小程式的 MCP server 登記到 Claude Desktop，讓 Claude Desktop 也能操作工坊。';
    row.title = baseTitle;
    const showStatus = (status) => {
      window.__paUi.setRowTail({ row, status });
    };
    const refresh = () =>
      invoke('claude_desktop_status').then(
        (status) => {
          showStatus(STATE_TAILS[status.state] ?? '');
          row.title = `${baseTitle}${STATE_HINTS[status.state] ?? ''}`;
        },
        () => {},
      );
    refresh();
    row.addEventListener('click', async () => {
      showStatus('安裝中…');
      const message = await invoke('install_claude_desktop_mcp').catch((error) => `安裝失敗：${window.__paUi.friendlyError(error)}`);
      await refresh();
      window.__paUi.notice({ title: 'Claude Desktop 連線', lines: [message] });
    });
    return row;
  };

  // 勾選列：跟面板原生的「音效通知」那種一樣（文字＋右邊方塊，勾起來是 accent 底加勾勾），樣式直接沿用它的 class
  const CHECK_BOX_CLASS = 'w-14 h-14 border-2 border-white/50 rounded-none shrink-0 flex items-center justify-center text-2xs pl-1.5 pb-4 leading-none text-white';
  // read：讀目前狀態（可以是 Promise）；write：存新狀態，失敗就 throw
  const createCheckRow = ({ template, attribute, label, title, read, write }) => {
    const row = template.cloneNode(false);
    row.setAttribute(attribute, 'true');
    row.setAttribute('role', 'checkbox');
    row.title = title;
    const text = document.createElement('span');
    text.textContent = label;
    const box = document.createElement('span');
    const state = { isOn: false };
    const show = () => {
      box.className = `${CHECK_BOX_CLASS} ${state.isOn ? 'bg-accent' : 'bg-transparent'}`;
      box.textContent = state.isOn ? '✓' : '';
      row.setAttribute('aria-checked', String(state.isOn));
    };
    row.append(text, box);
    show();
    Promise.resolve(read()).then((saved) => {
      state.isOn = Boolean(saved);
      show();
    });
    row.addEventListener('click', async () => {
      const next = !state.isOn;
      try {
        await write(next);
        state.isOn = next;
        show();
      } catch (error) {
        window.__paUi.notice({ title: '切換失敗', lines: [String(error?.message ?? error)] });
      }
    });
    return row;
  };

  // 用 HTML 回答：勾＝複雜問題主動產生頁面，不勾＝要求時才用；只影響之後新開的 agent
  const createHtmlRow = (template) =>
    createCheckRow({
      template,
      attribute: HTML_ROW_ATTRIBUTE,
      label: '用 HTML 回答：複雜問題主動使用',
      title: '勾：Claude 覺得有圖比較好懂就會主動產生頁面。不勾：只有你說「用 HTML 回答」「畫個圖」才產生。只影響之後新開的 agent',
      read: () => invoke('html_proactive'),
      write: (enabled) => invoke('set_html_proactive', { enabled }),
    });

  // 省額度模式：開著時新開的 agent 用 Sonnet 做事、卡住才請教 Opus（Claude Code 的 advisor）；只影響之後新開的 agent
  const createAdvisorRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-advisor-mode',
      label: '省額度模式',
      title: '勾：之後新開的 Claude 用 Sonnet 做事，遇到難題才請教 Opus（顧問），思考強度設 medium，並關掉閒置時的下一句建議與回顧，比較省額度（需要 Claude Code v2.1.260 以上）。不勾：沿用你自己 ~/.claude 的模型設定。已經開著的 agent 不受影響',
      read: () => invoke('advisor_mode'),
      write: (enabled) => invoke('set_advisor_mode', { enabled }),
    });

  // 寫程式風格：coding-style skill（函數式思維、具名參數、改完列完整路徑…）；只影響之後新開的 agent
  const createCodingStyleRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-coding-style',
      label: '套用寫程式風格規則',
      title: '勾：Claude 寫或改程式碼前會先讀內建的寫程式風格（函數式思維、不可變性、具名參數、簡單優先、改完列出完整路徑）。專案自己的規範優先。只影響之後新開的 agent',
      read: () => invoke('coding_style'),
      write: (enabled) => invoke('set_coding_style', { enabled }),
    });

  // IDE 連線（ide.rs）：「📁 檔案」檢視選的程式碼讓下面的 Claude 知道；只影響之後新開的 agent
  const createIdeBridgeRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-ide-bridge',
      label: '檢視選取的程式碼讓 Claude 知道',
      title: '勾：工坊當作 Claude 的 IDE，在「📁 檔案」檢視選幾行，下面的 Claude 輸入框就會顯示「已選 N 行」，問它就知道你在說哪裡（取代 VS Code 的連線，想換回 VS Code 在 Claude 裡打 /ide）。不勾：Claude 照舊連 VS Code。只影響之後新開的 agent',
      read: () => invoke('ide_bridge_enabled'),
      write: (enabled) => invoke('set_ide_bridge', { enabled }),
    });

  // 「上傳 HTML 模板」列：選一個 .html，開一個新的 Claude 照它的外觀做成自訂主題、設成預設，並做一頁示範給你預覽
  const TEMPLATE_AGENT_NAME = 'HTML 模板';
  const TEMPLATE_REQUEST =
    `/pixel-agents-app:answer-me-with-html 請用我上傳的 HTML 模板做一個我專屬的自訂主題：先讀這個資料夾裡的 template.html，再執行 am help theme 看自訂主題的格式，照模板的配色、字型、圓角、陰影等外觀把主題存成 AM_HOME/themes/${TEMPLATE_THEME}.json（已經有就覆蓋），用 am theme check ${TEMPLATE_THEME} 修到沒有錯誤，用 am config set theme ${TEMPLATE_THEME} 設成預設，再用這個主題做一頁示範頁面（開在終端機右邊）讓我預覽。`;
  const createTemplateRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute(TEMPLATE_ROW_ATTRIBUTE, 'true');
    const label = document.createElement('span');
    label.textContent = '上傳 HTML 模板…';
    row.append(label);
    row.title = '選一個 HTML 檔當模板，會開一個新的 Claude 照它的配色、字型做成你的專屬主題並設成預設（版面結構維持不變）';
    row.addEventListener('click', async () => {
      const app = window.__pixelAgentsApp;
      try {
        const path = await invoke('pick_html_template', { chatName: app.chatFolderName() });
        if (!path) return;
        await app.launchChatWith({ path, name: app.reserveAgentName?.(TEMPLATE_AGENT_NAME) ?? TEMPLATE_AGENT_NAME, message: TEMPLATE_REQUEST });
      } catch (error) {
        window.__paUi.notice({ title: '上傳模板失敗', lines: [String(error?.message ?? error)] });
      }
    });
    return row;
  };

  // 「清除 HTML 模板」列：有套用模板時才出現；刪掉模板做成的主題，頁面改回預設主題
  const createClearTemplateRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute(CLEAR_TEMPLATE_ROW_ATTRIBUTE, 'true');
    row.style.display = 'none';
    const label = document.createElement('span');
    label.textContent = '清除 HTML 模板';
    row.append(label);
    row.title = '刪掉上傳模板做成的主題，之後的 HTML 頁面改回預設主題（已經做好的頁面不受影響）';
    invoke('html_template_applied').then((isApplied) => {
      row.style.display = isApplied ? '' : 'none';
    });
    row.addEventListener('click', async () => {
      if (!(await window.__paUi.confirm({ title: '要清除 HTML 模板嗎？', lines: ['之後的頁面會改回預設主題。'], okText: '清除' }))) return;
      try {
        await invoke('clear_html_template');
        row.style.display = 'none';
      } catch (error) {
        window.__paUi.notice({ title: '清除失敗', lines: [String(error?.message ?? error)] });
      }
    });
    return row;
  };

  // 省電模式：關掉天氣動畫與辦公室小怪獸（筆電用電池時用），立刻生效
  const createPowerRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-power-save',
      label: '省電模式（關掉天氣與小怪獸動畫）',
      title: '勾：停掉天氣（雨、雪、櫻花…）與辦公室小怪獸的動畫，降低閒置時的 CPU 與耗電',
      read: () => window.__paPowerSave?.isOn() ?? false,
      write: (enabled) => window.__paPowerSave?.set(enabled),
    });

  // 幀率：預設整頁 30 fps（沒焦點或省電模式 15 fps）；勾了才回到 60 fps。ticker.js 每一格都重新讀，立刻生效
  const createSmoothRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-smooth',
      label: '流暢動畫（60 fps，較耗電）',
      title: '勾：辦公室與整個畫面用 60 fps 重繪，動作最滑，閒置 CPU 約多 0.1～0.2 核。不勾：30 fps（視窗沒在前面或省電模式時 15 fps），像素風看不出差別',
      read: () => window.__paSmooth?.isOn() ?? false,
      write: (enabled) => window.__paSmooth?.set(enabled),
    });

  // Claude Desktop 的確認要出現在哪裡：預設只在工坊；兩個勾選各自加一個地方，任一邊答了就算
  const saveDesktopConfirm = async (change) => {
    const current = await invoke('desktop_confirm_settings');
    await invoke('set_desktop_confirm_settings', { ...current, ...change });
  };
  const createDesktopNotifyRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-desktop-notify',
      label: 'Claude Desktop 要確認時，也發桌面通知',
      title: '勾：工坊不在前面時，Claude Desktop 想送字或開 agent 會跳系統通知；Windows 可以直接在通知上按「允許／拒絕」，Mac 只提醒你回來按',
      read: async () => (await invoke('desktop_confirm_settings')).notify,
      write: (enabled) => saveDesktopConfirm({ notify: enabled }),
    });
  const createDesktopElicitRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-desktop-elicit',
      label: '直接在 Claude Desktop 對話裡回答確認',
      title: '勾：先在 Claude Desktop 的對話裡跳確認表單（要勾「允許」並送出），不用切回工坊。Claude Desktop 不支援或 60 秒沒顯示時，自動改回在工坊確認。注意：這樣核准就由 Claude Desktop 的畫面負責',
      read: async () => (await invoke('desktop_confirm_settings')).inDesktop,
      write: (enabled) => saveDesktopConfirm({ inDesktop: enabled }),
    });

  // agent 之間送字、交接：預設每次先問；勾了改成右上角 toast，5 秒內沒按「拒絕」就送（桌面工具一律是 toast，不受這個影響）
  const createDesktopSendToastRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-desktop-send-toast',
      label: '對其他 agent 送字、交接改用右上角提醒',
      title: '勾：agent 用 send_to_agent、send_to_agents、handoff_agent 把話打進別的 agent 的終端機時，不先跳確認視窗，改在右上角跳提醒並倒數 5 秒，沒按「拒絕」就送出。不勾：每次都先問，按「允許」才送',
      read: async () => (await invoke('desktop_confirm_settings')).sendToast,
      write: (enabled) => saveDesktopConfirm({ sendToast: enabled }),
    });

  // 檔案／Git 面板透出背景：勾＝半透明，看得到 session 的背景圖與天氣；不勾＝實心底色
  const createDockBackgroundRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-dock-bg-row',
      label: '檔案／Git 面板透出背景',
      title: '勾：檔案、Git 與下方終端機面板是半透明的，看得到背景圖與天氣效果。不勾：實心底色，字最清楚',
      read: () => window.__paDockBackground?.isOn() ?? false,
      write: (enabled) => window.__paDockBackground?.set(enabled),
    });

  // 工作列提醒（card-callout.js 的 __paAttention）：agent 問問題、等核准、做完了時，工作列圖示掛徽章、右下角跳泡泡
  const createAttentionBadgeRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-attention-badge',
      label: '工作列圖示掛提醒徽章',
      title: '勾：有 agent 在等核准（!）、問問題（?）或做完了（✓）時，工作列上的工坊圖示掛一個小徽章，看過就拿掉',
      read: () => window.__paAttention?.isBadgeOn() ?? true,
      write: (enabled) => window.__paAttention?.setBadge(enabled),
    });
  const createAttentionBubbleRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-attention-bubble',
      label: '螢幕右下角跳提醒泡泡',
      title: '勾：工坊不在前面時，agent 問問題、等核准或做完了，螢幕右下角（工作列上方）跳一個小對話框，點了切過去，8 秒後自己收起來',
      read: () => window.__paAttention?.isBubbleOn() ?? true,
      write: (enabled) => window.__paAttention?.setBubble(enabled),
    });

  // 終端機右下角的工具列按鈕（voice-input.js 的 __paToolbar）：每顆一個勾選，不勾就不出現，剩下的自動靠右補位；
  // 右邊的 ▲▼ 調順序：清單由上到下＝畫面由左到右
  const TOOLBAR_ROW_ATTRIBUTE = 'data-pa-toolbar-row';
  const TOOLBAR_MOVES = [
    { text: '▲', delta: -1, title: '往上移（畫面上排得更左邊）' },
    { text: '▼', delta: 1, title: '往下移（畫面上排得更右邊）' },
  ];
  // 把這幾列依目前的順序排好（排在原本第一列的位置），並讓頭尾列不能再往外移
  const arrangeToolbarRows = (panel) => {
    const rows = [...panel.querySelectorAll(`:scope > [${TOOLBAR_ROW_ATTRIBUTE}]`)];
    const anchor = rows[0]?.previousElementSibling;
    if (!anchor) return;
    const ordered = window.__paToolbar.buttons.map(({ name }) => rows.find((row) => row.getAttribute(TOOLBAR_ROW_ATTRIBUTE) === name)).filter(Boolean);
    ordered.reduce((cursor, row) => (cursor.after(row), row), anchor);
    ordered.forEach((row, index) => {
      const isEdge = { '-1': index === 0, 1: index === ordered.length - 1 };
      row.querySelectorAll('[data-pa-toolbar-move]').forEach((arrow) => arrow.setAttribute('aria-disabled', String(isEdge[arrow.getAttribute('data-pa-toolbar-move')])));
    });
  };
  const createToolbarRows = (template) =>
    window.__paToolbar.buttons.map(({ name, label }) => {
      const row = createCheckRow({
        template,
        attribute: `data-pa-toolbar-${name}`,
        label: `工具列按鈕：${label}`,
        title: '勾：終端機右下角顯示這顆按鈕。不勾：隱藏，其他按鈕自動靠右補位。清單由上到下＝畫面由左到右，用右邊的 ▲▼ 調順序',
        read: () => window.__paToolbar.isOn(name),
        write: (isOn) => window.__paToolbar.set({ name, isOn }),
      });
      row.setAttribute(TOOLBAR_ROW_ATTRIBUTE, name);
      const controls = document.createElement('span');
      controls.setAttribute('data-pa-toolbar-controls', 'true');
      const arrows = TOOLBAR_MOVES.map(({ text, delta, title }) => {
        const arrow = Object.assign(document.createElement('span'), { textContent: text, title });
        arrow.setAttribute('role', 'button');
        arrow.setAttribute('aria-label', title);
        arrow.setAttribute('data-pa-toolbar-move', String(delta));
        // 整列點一下是勾選，箭頭只調順序
        arrow.addEventListener('click', (event) => {
          event.stopPropagation();
          if (arrow.getAttribute('aria-disabled') === 'true') return;
          window.__paToolbar.move({ name, delta });
          arrangeToolbarRows(row.parentElement);
        });
        return arrow;
      });
      // 勾選方塊（createCheckRow 放在最後一個）移進右邊這組，跟箭頭排在一起
      controls.append(...arrows, row.lastElementChild);
      row.append(controls);
      return row;
    });

  // 錄影的聲音（內建瀏覽器的 ⏺，Windows）：系統音效與麥克風各一個勾選，預設都錄
  const saveRecordingAudio = async (change) => {
    const current = await invoke('recording_audio_settings');
    await invoke('set_recording_audio_settings', { ...current, ...change });
  };
  const createRecordSystemRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-record-system',
      label: '錄影時錄系統音效（網頁的聲音）',
      title: '勾：內建瀏覽器錄影時一起錄電腦播出的聲音（網頁影片、提示音）。注意：其他程式的聲音也會錄進去',
      read: async () => (await invoke('recording_audio_settings')).system,
      write: (enabled) => saveRecordingAudio({ system: enabled }),
    });
  const createRecordMicRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-record-mic',
      label: '錄影時錄麥克風（旁白）',
      title: '勾：內建瀏覽器錄影時一起錄預設麥克風，可以邊操作邊講解',
      read: async () => (await invoke('recording_audio_settings')).mic,
      write: (enabled) => saveRecordingAudio({ mic: enabled }),
    });

  // 開新視窗：同一支程式再開一個（共用同一批 agent），可以一個視窗放一個螢幕
  const openNewWindow = () => invoke('open_new_window').catch((error) => window.__paUi.notice({ title: '開不了新視窗', lines: [String(error)] }));
  const IS_MAC = /Mac/.test(navigator.platform);
  // 錄影目前只有 Windows 版
  const IS_WINDOWS = /Win/.test(navigator.platform);
  const NEW_WINDOW_KEY = IS_MAC ? 'Cmd+Shift+N' : 'Ctrl+Shift+N';
  const createNewWindowRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute('data-pa-new-window', 'true');
    row.title = '再開一個工坊視窗：兩個視窗看到的是同一批 agent，可以各看各的終端機、瀏覽器，一個放一個螢幕';
    row.append(Object.assign(document.createElement('span'), { textContent: `開新視窗（${NEW_WINDOW_KEY}）` }));
    row.addEventListener('click', openNewWindow);
    return row;
  };
  // 捕獲階段：終端機有焦點時也接得到
  window.addEventListener(
    'keydown',
    (event) => {
      const isModifier = IS_MAC ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (!isModifier || !event.shiftKey || event.altKey || event.code !== 'KeyN' || event.repeat) return;
      event.preventDefault();
      event.stopPropagation();
      openNewWindow();
    },
    true,
  );

  // 「略過權限確認」會讓 Claude 做事前不再問：打開（關→開）前先跳確認；關掉不用確認。
  // 捕獲階段攔在 React 之前；使用者確認後自己補一次點擊（用旗標放行，免得又被攔下來）
  const BYPASS_LABEL = '略過權限確認';
  const bypass = { isConfirmed: false };
  document.addEventListener(
    'click',
    (event) => {
      const row = event.target.closest?.('button');
      if (bypass.isConfirmed || !row || nativeLabelOf(row) !== BYPASS_LABEL || row.querySelector('.bg-accent')) return;
      event.preventDefault();
      event.stopPropagation();
      window.__paUi
        .confirm({
          title: '要略過權限確認嗎？',
          lines: ['打開後，Claude 執行指令、改檔案前不會再問你。'],
          warning: '它做的事不能事後反悔，只在你信任的資料夾使用。',
          okText: '打開',
          cancelText: '不要',
        })
        .then((isOk) => {
          if (!isOk) return;
          bypass.isConfirmed = true;
          row.click();
          bypass.isConfirmed = false;
        });
    },
    true,
  );

  // 按住說話鍵列：點一下進入「等你按新的鍵」，按下去就存起來（Esc 取消、Backspace 清掉）
  const createVoiceKeyRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute(VOICE_ROW_ATTRIBUTE, 'true');
    const label = document.createElement('span');
    const show = () => {
      label.textContent = `按住說話鍵：${window.__paVoice?.label() ?? '右 Ctrl'}`;
    };
    show();
    row.append(label);
    row.title = '按住這個鍵說話、放開就結束。點一下，再按下想要的鍵（只能用右側的 Ctrl／Alt／Shift／Win，或 F1～F24）；Esc 取消、Backspace 不設';
    row.addEventListener('click', async () => {
      if (!window.__paVoice) return;
      label.textContent = '請按下想用的鍵…（Esc 取消、Backspace 清除）';
      const { note } = await window.__paVoice.record();
      show();
      if (note) label.textContent += `（${note}）`;
    });
    return row;
  };

  // 設定搜尋：面板越來越長，在標題下面放一個搜尋框，打字只留下文字（或滑鼠提示）有這些字的列。
  // 列是 React 畫的，不改它的 style（重畫時會被蓋掉），用自己的屬性＋CSS 藏
  const SEARCH_ATTRIBUTE = 'data-pa-settings-search';
  const FILTERED_ATTRIBUTE = 'data-pa-filtered-out';
  const rowText = (row) => [row.textContent, row.title, ...[...row.querySelectorAll('input')].map((input) => input.placeholder)].join(' ').toLowerCase();
  const isRowMatch = ({ text, query }) => query.trim().toLowerCase().split(/\s+/).filter(Boolean).every((word) => text.includes(word));

  // 分區：面板一長串列太長，依用途分成幾區加標題。列是 React 畫的，不搬動節點（重畫時會出錯），
  // 改成把面板變成直向 flex，用 CSS order 排序；標題是自己插進去的節點。
  // 每區 keys 的順序就是區內順序；key 是我們自己列的 data-pa-* 屬性，或原生列的文字；沒列進來的新列歸到「工具與整合」最後
  const GROUP_ATTRIBUTE = 'data-pa-group';
  const HEADING_ATTRIBUTE = 'data-pa-group-heading';
  const GROUP_ORDER_STEP = 100;
  const COLLAPSED_ATTRIBUTE = 'data-pa-collapsed';
  const COLLAPSED_KEY = 'pixel-agents-app:settings-collapsed';
  // 預設只展開常用的兩區（外觀與版面、通知與連線）；展開／收合記在 localStorage
  const DEFAULT_COLLAPSED_GROUPS = [2, 3, 4];
  const GROUPS = [
    {
      title: '外觀與版面',
      keys: ['匯出格局', '匯入格局', '新增', '一律顯示名稱', '顯示區域', '顯示啟動目錄', '音樂播放器', 'data-pa-toolbar-row', 'data-pa-power-save', 'data-pa-smooth', 'data-pa-dock-bg-row'],
    },
    {
      title: '通知與連線',
      keys: ['音效通知', 'data-pa-line', 'data-pa-lan', 'data-pa-phone-push', 'data-pa-attention-badge', 'data-pa-attention-bubble', 'data-pa-desktop-notify', 'data-pa-desktop-elicit'],
    },
    {
      title: 'Agent 與對話',
      keys: ['監看所有工作階段', '即時偵測 agent 狀態', '用量條', 'data-pa-advisor-mode', 'data-pa-coding-style', 'data-pa-html-proactive', 'data-pa-html-template', 'data-pa-html-template-clear', 'data-pa-voice-hotkey'],
    },
    { title: '工具與整合', keys: ['data-pa-new-window', 'data-pa-ide-bridge', 'data-pa-install-mcp', 'data-pa-record-system', 'data-pa-record-mic', 'data-pa-update'] },
    // 會讓 Claude 不問就動手的開關放最底下，避免夾在外觀選項裡被誤點
    { title: '進階', keys: ['除錯檢視', '略過權限確認', 'data-pa-desktop-send-toast'] },
  ];
  const DEFAULT_GROUP_INDEX = 3;
  const readCollapsedGroups = () => {
    try {
      const saved = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? 'null');
      return new Set(Array.isArray(saved) ? saved : DEFAULT_COLLAPSED_GROUPS);
    } catch {
      return new Set(DEFAULT_COLLAPSED_GROUPS);
    }
  };
  const collapsed = { groups: readCollapsedGroups() };
  const toggleGroup = ({ panel, group }) => {
    const next = new Set(collapsed.groups);
    if (!next.delete(group)) next.add(group);
    collapsed.groups = next;
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]));
    } catch {
      // 存不了就這次有效，下次開回預設
    }
    refreshCollapse(panel);
  };
  const isSearching = (panel) => Boolean(panel.querySelector(`:scope > [${SEARCH_ATTRIBUTE}] input`)?.value.trim());
  // 收合的區把列藏起來；搜尋中一律展開，才找得到收起來的設定
  const refreshCollapse = (panel) => {
    const isFiltering = isSearching(panel);
    [...panel.children].filter((row) => row.hasAttribute(GROUP_ATTRIBUTE)).forEach((row) => row.toggleAttribute(COLLAPSED_ATTRIBUTE, !isFiltering && collapsed.groups.has(Number(row.getAttribute(GROUP_ATTRIBUTE)))));
    panel.querySelectorAll(`:scope > [${HEADING_ATTRIBUTE}]`).forEach((heading) => {
      const group = Number(heading.getAttribute(HEADING_ATTRIBUTE));
      const text = `${collapsed.groups.has(group) && !isFiltering ? '▸' : '▾'} ${GROUPS[group].title}`;
      if (heading.textContent !== text) heading.textContent = text;
      setIfChanged({ node: heading, name: 'aria-expanded', value: String(!collapsed.groups.has(group) || isFiltering) });
    });
  };
  const isChrome = (row) => row.hasAttribute(SEARCH_ATTRIBUTE) || row.hasAttribute(HEADING_ATTRIBUTE) || row.classList.contains('sticky') || row.tagName === 'INPUT';
  const nativeLabelOf = (row) => (row.firstElementChild?.textContent || row.textContent).trim().replace(/\s*[x✓]$/, '').trim();
  // 這一列在哪一區、區內第幾個
  const placeOf = (row) => {
    const keys = [...row.getAttributeNames().filter((name) => name.startsWith('data-pa-')), nativeLabelOf(row)];
    const found = GROUPS.flatMap(({ keys: groupKeys }, group) => groupKeys.map((key, position) => ({ key, group, position }))).find(({ key }) => keys.includes(key));
    return found ?? { group: DEFAULT_GROUP_INDEX, position: GROUPS[DEFAULT_GROUP_INDEX].keys.length };
  };
  const setIfChanged = ({ node, name, value }) => {
    if (node.getAttribute(name) !== value) node.setAttribute(name, value);
  };
  const setOrder = ({ node, order }) => {
    if (node.style.order !== String(order)) node.style.order = String(order);
  };
  const ensureHeading = ({ panel, group }) => {
    const existing = panel.querySelector(`:scope > [${HEADING_ATTRIBUTE}="${group}"]`);
    if (existing) return existing;
    const heading = Object.assign(document.createElement('div'), { textContent: GROUPS[group].title, tabIndex: 0 });
    heading.setAttribute(HEADING_ATTRIBUTE, String(group));
    heading.setAttribute('role', 'button');
    heading.addEventListener('click', () => toggleGroup({ panel, group }));
    heading.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' && event.key !== ' ') return;
      event.preventDefault();
      toggleGroup({ panel, group });
    });
    panel.append(heading);
    return heading;
  };
  const applyGroups = (panel) => {
    setIfChanged({ node: panel, name: 'data-pa-grouped', value: 'true' });
    [...panel.children].filter((row) => !isChrome(row)).forEach((row) => {
      const { group, position } = placeOf(row);
      setIfChanged({ node: row, name: GROUP_ATTRIBUTE, value: String(group) });
      setOrder({ node: row, order: (group + 1) * GROUP_ORDER_STEP + position });
    });
    GROUPS.forEach((_, group) => setOrder({ node: ensureHeading({ panel, group }), order: (group + 1) * GROUP_ORDER_STEP - 1 }));
    refreshCollapse(panel);
  };
  // 搜尋把某一區的列全藏起來時，標題也藏起來
  const updateHeadings = (panel) =>
    panel.querySelectorAll(`:scope > [${HEADING_ATTRIBUTE}]`).forEach((heading) => {
      const group = heading.getAttribute(HEADING_ATTRIBUTE);
      const hasVisibleRow = [...panel.querySelectorAll(`:scope > [${GROUP_ATTRIBUTE}="${group}"]`)].some((row) => !row.hasAttribute(FILTERED_ATTRIBUTE));
      heading.toggleAttribute(FILTERED_ATTRIBUTE, !hasVisibleRow);
    });
  const applySearch = ({ panel, query }) => {
    [...panel.children]
      .filter((row) => !isChrome(row))
      .forEach((row) => row.toggleAttribute(FILTERED_ATTRIBUTE, !isRowMatch({ text: rowText(row), query })));
    updateHeadings(panel);
    refreshCollapse(panel);
  };
  const ensureSearch = (panel) => {
    if (panel.querySelector(`:scope > [${SEARCH_ATTRIBUTE}]`)) return;
    const header = panel.querySelector(':scope > .sticky');
    const box = document.createElement('div');
    box.setAttribute(SEARCH_ATTRIBUTE, 'true');
    // 標題列是 sticky，搜尋框黏在它正下方，捲動時一直看得到。
    // sticky 的位置從面板內距（padding）內側算起，標題列要往上貼齊面板邊緣（見 CHECK_STYLE），所以搜尋框也要少算一個內距
    box.style.top = `${(header?.offsetHeight ?? 0) - parseFloat(getComputedStyle(panel).paddingTop)}px`;
    const input = Object.assign(document.createElement('input'), { type: 'search', placeholder: '搜尋設定（例如：錄影、通知、省電）' });
    input.setAttribute('aria-label', '搜尋設定');
    input.addEventListener('input', () => applySearch({ panel, query: input.value }));
    box.append(input);
    (header ?? panel.firstElementChild)?.after(box);
  };

  const ensureRow = () => {
    const template = anchorRow();
    if (template?.parentElement) ensureSearch(template.parentElement);
    if (template?.parentElement?.querySelector(`[${ROW_ATTRIBUTE}]`)) return applyGroups(template.parentElement);
    if (!template) return;
    // 放在面板所有列的最後面
    template.parentElement.append(createNewWindowRow(template), createRow(template), ...(window.__paLine ? [window.__paLine.settingsRow(template)] : []), ...(window.__paLan ? [window.__paLan.settingsRow(template)] : []), ...(window.__paPhonePush ? [window.__paPhonePush.settingsRow(template)] : []), ...(window.__paUpdate ? [window.__paUpdate.settingsRow(template)] : []), createHtmlRow(template), createAdvisorRow(template), createCodingStyleRow(template), createIdeBridgeRow(template), createTemplateRow(template), createClearTemplateRow(template), createVoiceKeyRow(template), ...(window.__paToolbar ? createToolbarRows(template) : []), createPowerRow(template), createSmoothRow(template), createDockBackgroundRow(template), createDesktopNotifyRow(template), createDesktopElicitRow(template), ...(IS_WINDOWS ? [createDesktopSendToastRow(template), createAttentionBadgeRow(template)] : []), createAttentionBubbleRow(template), ...(IS_WINDOWS ? [createRecordSystemRow(template), createRecordMicRow(template)] : []));
    if (window.__paToolbar) arrangeToolbarRows(template.parentElement);
    applyGroups(template.parentElement);
  };

  // 原生勾選方塊打勾時寫的是「x」（pixel-agents 畫的，改不到它的程式）：把字藏起來，改用 ::after 畫勾勾；自己加的勾選列用同一組 class，一起套
  const CHECK_STYLE = `
    .w-14.h-14.border-2.bg-accent { font-size: 0 !important; padding: 0 !important; }
    .w-14.h-14.border-2.bg-accent::after { content: '✓'; font-size: 11px; line-height: 1; font-weight: 700; color: #fff; }
    [data-pa-filtered-out] { display: none !important; }
    [data-pa-grouped] { display: flex; flex-direction: column; }
    /* 設定列的字：pixel-agents 的像素字型只有英文字，中文退回系統字，同一行「Claude Desktop」就比中文小一截、對不齊。
       整列改用系統字型（中英同一套），字級取跟像素字看起來差不多大的 */
    [data-pa-grouped] > button, [data-pa-grouped] > label, [data-pa-grouped] > div > button,
    [data-pa-grouped] > button *, [data-pa-grouped] > label *, [data-pa-grouped] > div > button * {
      font-family: var(--pa-font) !important;
    }
    [data-pa-grouped] > button, [data-pa-grouped] > label, [data-pa-grouped] > div > button { font-size: var(--pa-font-size-title) !important; }
    /* 標題列黏住時貼齊面板上緣：不然面板上內距（p-4＝4px）那一條縫會看到往上捲的字 */
    [data-pa-grouped] > .sticky { top: -4px; }
    [data-pa-collapsed] { display: none !important; }
    [data-pa-group-heading]:hover { color: var(--color-text, #ffffffe6); }
    [data-pa-group-heading]:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: -2px; }
    [data-pa-group-heading] {
      cursor: pointer; user-select: none; padding: 12px 10px 4px; font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small) !important; letter-spacing: .04em;
      color: var(--color-text-muted, #ffffff99); border-bottom: 1px solid var(--color-border, #4a4a6a);
    }
    [data-pa-toolbar-controls] { display: flex; align-items: center; gap: 4px; }
    [data-pa-toolbar-move] { padding: 0 5px; cursor: pointer; font-size: 12px; line-height: 1; opacity: .75; }
    [data-pa-toolbar-move]:hover { opacity: 1; }
    [data-pa-toolbar-move][aria-disabled="true"] { opacity: .25; cursor: default; }
    [data-pa-settings-search] { position: sticky; z-index: 9; padding: 4px 10px 8px; background: var(--color-bg, #1e1e2e); }
    [data-pa-settings-search] input {
      width: 100%; box-sizing: border-box; min-height: 28px; padding: 4px 8px; font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small) !important;
      color: var(--color-text, #ffffffe6); background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    [data-pa-settings-search] input:focus { border-color: var(--color-accent-bright, #8b7bff); }
  `;

  // 左下角的設定鈕：側邊抽屜收起來（終端機滿版）時，原生的「設定」按鈕在畫面外，點不到。
  // 這顆直接按它（抽屜收著也能開面板）；辦公室畫面左下角是下方工具列，不放，免得蓋住
  const OPEN_BUTTON_ID = 'pa-open-settings';
  const OPEN_BUTTON_CSS = `
    #${OPEN_BUTTON_ID} {
      /* 49：在跳出視窗的遮罩（z-index 50）底下，設定等視窗打開時不會浮在上面 */
      position: fixed; left: 8px; bottom: 8px; z-index: 49; display: none; align-items: center; justify-content: center; width: 32px; height: 32px; padding: 0;
      cursor: pointer; font-size: 16px; color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${OPEN_BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${OPEN_BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
  `;
  const nativeSettingsButton = () => [...document.querySelectorAll('button')].find((button) => button.textContent.trim() === '設定') ?? null;
  const isTerminalShown = () => [...document.querySelectorAll('.xterm')].some((node) => node.offsetParent !== null);
  const createOpenButton = () => {
    const button = Object.assign(document.createElement('button'), { id: OPEN_BUTTON_ID, type: 'button', textContent: '⚙', title: '設定' });
    button.setAttribute('aria-label', '設定');
    button.addEventListener('click', () => nativeSettingsButton()?.click());
    return button;
  };

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: CHECK_STYLE + OPEN_BUTTON_CSS }));
    const openButton = createOpenButton();
    document.body.append(openButton);
    window.__paEvery(() => {
      const wanted = isTerminalShown() ? 'flex' : 'none';
      if (openButton.style.display !== wanted) openButton.style.display = wanted;
    }, 1000);
    let isScheduled = false;
    new MutationObserver(() => {
      if (isScheduled) return;
      isScheduled = true;
      requestAnimationFrame(() => {
        isScheduled = false;
        ensureRow();
      });
    }).observe(document.body, { subtree: true, childList: true });
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
