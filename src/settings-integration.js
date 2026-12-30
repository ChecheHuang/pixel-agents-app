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
    // 別的地方改了同一個設定時，呼叫端可以叫這一列重讀
    row.paRefresh = () =>
      Promise.resolve(read()).then((saved) => {
        state.isOn = Boolean(saved);
        show();
      });
    row.paRefresh();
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

  // 省額度模式：開著時新開的 agent 用 Sonnet、思考強度 medium；只影響之後新開的 agent
  const createAdvisorRow = (template) =>
    createCheckRow({
      template,
      attribute: 'data-pa-advisor-mode',
      label: '省額度模式',
      title: '勾：之後新開的 Claude 用 Sonnet，思考強度設 medium，並關掉閒置時的下一句建議與回顧，比較省額度。難的任務可以在那個 agent 一開始就打 /model opus。不勾：沿用你自己 ~/.claude 的模型設定。已經開著的 agent 不受影響',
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
      // Mac 版沒有螢幕角落的獨立小視窗，泡泡畫在工坊視窗裡
      label: IS_WINDOWS ? '螢幕右下角跳提醒泡泡' : '視窗右下角跳提醒泡泡',
      title: IS_WINDOWS ? '勾：工坊不在前面時，agent 問問題、等核准或做完了，螢幕右下角（工作列上方）跳一個小對話框，點了切過去，8 秒後自己收起來' : '勾：agent 問問題、等核准或做完了，工坊視窗右下角跳一個小對話框，點了切過去，8 秒後自己收起來',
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
  // 抓起來拖曳排序（drag-lift.js）
  const makeToolbarRowDraggable = ({ row, name }) =>
    window.__paLiftDrag?.attach({
      element: row,
      items: () => [...row.parentElement.querySelectorAll(`:scope > [${TOOLBAR_ROW_ATTRIBUTE}]`)],
      move: (target) => {
        window.__paToolbar.moveTo({ name, target: target.getAttribute(TOOLBAR_ROW_ATTRIBUTE) });
        arrangeToolbarRows(row.parentElement);
      },
      ignore: '[data-pa-toolbar-move]',
    });
  const createToolbarRows = (template) =>
    window.__paToolbar.buttons.map(({ name, label }) => {
      const row = createCheckRow({
        template,
        attribute: `data-pa-toolbar-${name}`,
        label,
        title: '工具列按鈕。勾：終端機右下角顯示這顆按鈕。不勾：隱藏，其他按鈕自動靠右補位。清單由上到下＝畫面由左到右，直接上下拖曳或用右邊的 ▲▼ 調順序',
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
      makeToolbarRowDraggable({ row, name });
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
      label.textContent = `按住說話鍵：${window.__paVoice?.label() ?? '右 Alt'}`;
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

  // 分區：面板一長串列太長，改成「左邊分類、右邊內容」：一次只顯示一類，搜尋時才跨分類全部列出（每類前面加標題）。
  // 列是 React 畫的，不搬動節點（重畫時會出錯）：面板改成兩欄的 grid，列一律放右欄、用 CSS order 排序，不在目前分類的用屬性＋CSS 藏；
  // 左欄的分類清單與標題是自己插進去的節點。
  // 每類 keys 的順序就是類內順序；key 是我們自己列的 data-pa-* 屬性，或原生列的文字；沒列進來的新列歸到「工具與整合」最後
  const GROUP_ATTRIBUTE = 'data-pa-group';
  const HEADING_ATTRIBUTE = 'data-pa-group-heading';
  const NAV_ATTRIBUTE = 'data-pa-settings-nav';
  const GROUP_ORDER_STEP = 100;
  const COLLAPSED_ATTRIBUTE = 'data-pa-collapsed';
  const TAB_KEY = 'pixel-agents-app:settings-tab';
  const GROUPS = [
    {
      title: '🎨 外觀',
      sections: [
        { title: '主題與版面', keys: ['data-pa-appearance', 'data-pa-toolbar-summary', 'data-pa-toolbar-row', 'data-pa-dock-bg-row', 'data-pa-combo-layout'] },
        { title: '辦公室顯示', keys: ['一律顯示名稱', '顯示區域', '音樂播放器'] },
        { title: '角色', keys: ['data-pa-character', '新增', 'data-pa-asset-directory'] },
        { title: '效能', keys: ['data-pa-smooth', 'data-pa-power-save'] },
      ],
    },
    {
      title: '🧸 辦公室互動',
      sections: [
        { title: '打字時', keys: ['data-pa-switch-hands', 'data-pa-switch-flames'] },
        { title: '小人', keys: ['data-pa-switch-chatter', 'data-pa-switch-motions', 'data-pa-switch-reactions', 'data-pa-switch-pretendbusy', 'data-pa-switch-peeking', 'data-pa-switch-lift', 'data-pa-switch-guide'] },
        { title: '辦公室裡', keys: ['data-pa-switch-actionpanel', 'data-pa-switch-festival', 'data-pa-switch-paperplane', 'data-pa-switch-catvisitor', 'data-pa-switch-snack', 'data-pa-switch-lightswitch', 'data-pa-switch-daytally'] },
        { title: '看終端機時', keys: ['data-pa-switch-avatarmood', 'data-pa-switch-petting', 'data-pa-switch-cardalive', 'data-pa-switch-officewindow'] },
        { title: '更多', keys: ['data-pa-office-fun'] },
      ],
    },
    {
      title: '🤖 Agent 與對話',
      sections: [
        { title: '資料夾與工作階段', keys: ['data-pa-project-roots', '顯示啟動目錄', '監看所有工作階段', '即時偵測 agent 狀態', '用量條'] },
        { title: '新開的 agent', keys: ['data-pa-advisor-mode', 'data-pa-coding-style', 'data-pa-html-proactive', 'data-pa-combo-template'] },
        { title: '語音輸入', keys: ['data-pa-voice-hotkey'] },
      ],
    },
    {
      title: '🔔 通知',
      sections: [
        { title: '在這台電腦', keys: ['音效通知', 'data-pa-attention-badge', 'data-pa-attention-bubble'] },
        { title: 'Claude Desktop', keys: ['data-pa-desktop-notify', 'data-pa-desktop-elicit'] },
      ],
    },
    {
      title: '📱 手機與整合',
      sections: [
        { title: '手機', keys: ['data-pa-line', 'data-pa-lan', 'data-pa-phone-push'] },
        { title: '其他程式', keys: ['data-pa-ide-bridge', 'data-pa-install-mcp', 'data-pa-node'] },
      ],
    },
    {
      title: '🧰 系統',
      sections: [
        { title: '一般', keys: ['data-pa-new-window', 'data-pa-shortcuts', 'data-pa-combo-record'] },
        { title: '維護', keys: ['data-pa-update', 'data-pa-settings-backup', 'data-pa-diagnostics'] },
      ],
    },
    // 會讓 Claude 不問就動手的開關獨立一類放最底下，避免夾在其他選項裡被誤點
    { title: '⚠️ 進階', sections: [{ title: '不再先問你', keys: ['略過權限確認', 'data-pa-desktop-send-toast'] }, { title: '除錯', keys: ['除錯檢視'] }] },
  ];
  // 類內的順序＝小節裡列出的順序
  const keysOf = ({ sections }) => sections.flatMap(({ keys }) => keys);
  // 沒列到的新列歸到「系統」最後
  const DEFAULT_GROUP_INDEX = 5;
  const SECTION_ATTRIBUTE = 'data-pa-section-heading';
  const readActiveTab = () => {
    const saved = Number(localStorage.getItem(TAB_KEY));
    return Number.isInteger(saved) && saved >= 0 && saved < GROUPS.length ? saved : 0;
  };
  const view = { tab: readActiveTab(), isToolbarOpen: false };
  // panel 是捲動的設定清單；搜尋框在它那一層外面，分類清單在左邊那一格
  const bodyOf = (panel) => panel.parentElement;
  const searchInputOf = (panel) => bodyOf(panel).parentElement.querySelector(`:scope > [${SEARCH_ATTRIBUTE}] input`);
  const navSlotOf = (panel) => bodyOf(panel).querySelector(':scope > [data-pa-settings-nav-slot]');
  const selectTab = ({ panel, group }) => {
    view.tab = group;
    try {
      localStorage.setItem(TAB_KEY, String(group));
    } catch {
      // 存不了就這次有效，下次回到第一類
    }
    // 搜尋中點分類：清掉搜尋，看那一類
    const input = searchInputOf(panel);
    if (input?.value) {
      input.value = '';
      applySearch({ panel, query: '' });
    }
    refreshVisibility(panel);
  };
  const isSearching = (panel) => Boolean(searchInputOf(panel)?.value.trim());
  // 不在目前分類的列藏起來；工具列按鈕的各列只在展開摘要列時出現；搜尋中一律全部列出（才找得到別類的設定），並顯示各類標題
  const refreshVisibility = (panel) => {
    const isFiltering = isSearching(panel);
    [...panel.children]
      .filter((row) => row.hasAttribute(GROUP_ATTRIBUTE))
      .forEach((row) => {
        const isOtherTab = Number(row.getAttribute(GROUP_ATTRIBUTE)) !== view.tab;
        const isFoldedToolbar = row.hasAttribute(TOOLBAR_ROW_ATTRIBUTE) && !view.isToolbarOpen;
        // 搜尋中小節標題收起來（列出來的是跨分類的結果，只留分類標題）
        const isHidden = isFiltering ? row.hasAttribute(SECTION_ATTRIBUTE) : isOtherTab || isFoldedToolbar;
        row.toggleAttribute(COLLAPSED_ATTRIBUTE, isHidden);
      });
    panel.querySelectorAll(`:scope > [${HEADING_ATTRIBUTE}]`).forEach((heading) => heading.toggleAttribute(COLLAPSED_ATTRIBUTE, !isFiltering));
    navSlotOf(panel).querySelectorAll('button').forEach((button, group) =>
      setIfChanged({ node: button, name: 'aria-selected', value: String(!isFiltering && group === view.tab) }),
    );
    panel.querySelector(`:scope > [${TOOLBAR_SUMMARY_ATTRIBUTE}]`)?.setAttribute('aria-expanded', String(view.isToolbarOpen || isFiltering));
  };
  const isChrome = (row) => row.hasAttribute(SEARCH_ATTRIBUTE) || row.hasAttribute(HEADING_ATTRIBUTE) || row.hasAttribute(SECTION_ATTRIBUTE) || row.tagName === 'INPUT';
  const nativeLabelOf = (row) => (row.firstElementChild?.textContent || row.textContent).trim().replace(/\s*[x✓]$/, '').trim();
  // 這一列在哪一類、類內第幾個
  const placeOf = (row) => {
    const keys = [...row.getAttributeNames().filter((name) => name.startsWith('data-pa-')), nativeLabelOf(row)];
    const found = GROUPS.flatMap((entry, group) => keysOf(entry).map((key, position) => ({ key, group, position }))).find(({ key }) => keys.includes(key));
    return found ?? { group: DEFAULT_GROUP_INDEX, position: keysOf(GROUPS[DEFAULT_GROUP_INDEX]).length };
  };
  const setIfChanged = ({ node, name, value }) => {
    if (node.getAttribute(name) !== value) node.setAttribute(name, value);
  };
  const setOrder = ({ node, order }) => {
    if (node.style.order !== String(order)) node.style.order = String(order);
  };
  // 搜尋時每類前面的標題（平常藏著，分類看左欄）
  const ensureHeading = ({ panel, group }) => {
    const existing = panel.querySelector(`:scope > [${HEADING_ATTRIBUTE}="${group}"]`);
    if (existing) return existing;
    const heading = Object.assign(document.createElement('div'), { textContent: GROUPS[group].title });
    heading.setAttribute(HEADING_ATTRIBUTE, String(group));
    panel.append(heading);
    return heading;
  };
  // 左欄的分類清單
  const ensureNav = (panel) => {
    if (navSlotOf(panel).firstElementChild) return;
    const nav = document.createElement('div');
    nav.setAttribute(NAV_ATTRIBUTE, 'true');
    nav.setAttribute('role', 'tablist');
    nav.setAttribute('aria-orientation', 'vertical');
    nav.append(
      ...GROUPS.map(({ title }, group) => {
        const button = Object.assign(document.createElement('button'), { type: 'button', textContent: title });
        button.setAttribute('role', 'tab');
        button.addEventListener('click', () => selectTab({ panel, group }));
        // 上下鍵換分類
        button.addEventListener('keydown', (event) => {
          const delta = { ArrowDown: 1, ArrowUp: -1 }[event.key];
          if (!delta) return;
          event.preventDefault();
          const next = (group + delta + GROUPS.length) % GROUPS.length;
          selectTab({ panel, group: next });
          nav.children[next].focus();
        });
        return button;
      }),
    );
    navSlotOf(panel).append(nav);
  };
  // 小節標題：那一節一列都沒有（平台不支援）就不放
  const applySections = ({ panel, group, sections }) => {
    const rows = [...panel.querySelectorAll(`:scope > [${GROUP_ATTRIBUTE}="${group}"]:not([${SECTION_ATTRIBUTE}])`)];
    const present = new Set(rows.map((row) => placeOf(row).position));
    sections.reduce((first, { title, keys }, index) => {
      const id = `${group}-${index}`;
      const existing = panel.querySelector(`:scope > [${SECTION_ATTRIBUTE}="${id}"]`);
      if (keys.every((_, offset) => !present.has(first + offset))) {
        existing?.remove();
        return first + keys.length;
      }
      const heading = existing ?? Object.assign(document.createElement('div'), { textContent: title });
      if (!existing) {
        heading.setAttribute(SECTION_ATTRIBUTE, id);
        heading.setAttribute(GROUP_ATTRIBUTE, String(group));
        panel.append(heading);
      }
      setOrder({ node: heading, order: (group + 1) * GROUP_ORDER_STEP + first * 2 - 1 });
      return first + keys.length;
    }, 0);
  };
  const applyGroups = (panel) => {
    setIfChanged({ node: panel, name: 'data-pa-grouped', value: 'true' });
    ensureNav(panel);
    [...panel.children].filter((row) => !isChrome(row)).forEach((row) => {
      const { group, position } = placeOf(row);
      setIfChanged({ node: row, name: GROUP_ATTRIBUTE, value: String(group) });
      setOrder({ node: row, order: (group + 1) * GROUP_ORDER_STEP + position * 2 });
    });
    GROUPS.forEach((entry, group) => {
      setOrder({ node: ensureHeading({ panel, group }), order: (group + 1) * GROUP_ORDER_STEP - 2 });
      applySections({ panel, group, sections: entry.sections });
    });
    refreshCombos(panel);
    refreshVisibility(panel);
  };
  // 搜尋把某一類的列全藏起來時，標題也藏起來
  const updateHeadings = (panel) =>
    panel.querySelectorAll(`:scope > [${HEADING_ATTRIBUTE}]`).forEach((heading) => {
      const group = heading.getAttribute(HEADING_ATTRIBUTE);
      const hasVisibleRow = [...panel.querySelectorAll(`:scope > [${GROUP_ATTRIBUTE}="${group}"]:not([${SECTION_ATTRIBUTE}])`)].some((row) => !row.hasAttribute(FILTERED_ATTRIBUTE) && !row.hasAttribute(MERGED_ATTRIBUTE));
      heading.toggleAttribute(FILTERED_ATTRIBUTE, !hasVisibleRow);
    });
  const applySearch = ({ panel, query }) => {
    [...panel.children]
      .filter((row) => !isChrome(row))
      .forEach((row) => row.toggleAttribute(FILTERED_ATTRIBUTE, !isRowMatch({ text: rowText(row), query })));
    updateHeadings(panel);
    refreshVisibility(panel);
  };
  const ensureSearch = (panel) => {
    if (searchInputOf(panel)) return;
    const box = document.createElement('div');
    box.setAttribute(SEARCH_ATTRIBUTE, 'true');
    const input = Object.assign(document.createElement('input'), { type: 'search', placeholder: '搜尋設定（例如：錄影、通知、省電）' });
    input.setAttribute('aria-label', '搜尋設定');
    input.addEventListener('input', () => applySearch({ panel, query: input.value }));
    box.append(input);
    bodyOf(panel).before(box);
  };

  // ---- 合併列：同一件事拆成好幾列的，合成一列 ----
  // 原本的列藏起來（React 畫的不能搬動），合併列裡的小按鈕轉去點原本那一列；勾選類的小按鈕照原本那一列的狀態顯示
  const MERGED_ATTRIBUTE = 'data-pa-merged';
  const COMBO_PART_ATTRIBUTE = 'data-pa-combo-part';
  const COMBO_REFRESH_DELAY_MS = 300;
  const isRowChecked = (row) => row.getAttribute('aria-checked') === 'true' || Boolean(row.querySelector('.bg-accent'));
  const isRowShown = (row) => row.style.display !== 'none';
  // parts：[{ text, find（從面板找出原本那一列）, isToggle }]
  const COMBOS = [
    {
      attribute: 'data-pa-combo-layout',
      label: '格局',
      parts: [
        { text: '匯出', find: (panel) => [...panel.children].find((row) => nativeLabelOf(row) === '匯出格局') },
        { text: '匯入', find: (panel) => [...panel.children].find((row) => nativeLabelOf(row) === '匯入格局') },
      ],
    },
    {
      attribute: 'data-pa-combo-template',
      label: 'HTML 模板',
      parts: [
        { text: '上傳…', find: (panel) => panel.querySelector(`:scope > [${TEMPLATE_ROW_ATTRIBUTE}]`) },
        { text: '清除', find: (panel) => panel.querySelector(`:scope > [${CLEAR_TEMPLATE_ROW_ATTRIBUTE}]`) },
      ],
    },
    {
      attribute: 'data-pa-combo-record',
      label: '錄影時一起錄',
      parts: [
        { text: '系統音效', isToggle: true, find: (panel) => panel.querySelector(':scope > [data-pa-record-system]') },
        { text: '麥克風', isToggle: true, find: (panel) => panel.querySelector(':scope > [data-pa-record-mic]') },
      ],
    },
  ];
  // 列右邊的小按鈕（Enter／空白鍵也能按）；整列的點擊不會被觸發
  const createRowPart = ({ text, isToggle = false, onActivate }) => {
    const part = Object.assign(document.createElement('span'), { textContent: text, tabIndex: 0 });
    part.setAttribute(COMBO_PART_ATTRIBUTE, isToggle ? 'toggle' : 'action');
    part.setAttribute('role', isToggle ? 'checkbox' : 'button');
    const activate = (event) => {
      event.stopPropagation();
      onActivate();
    };
    part.addEventListener('click', activate);
    part.addEventListener('keydown', (event) => (event.key === 'Enter' || event.key === ' ') && (event.preventDefault(), activate(event)));
    return part;
  };
  const rowWithParts = ({ template, attribute, label, parts }) => {
    const row = template.cloneNode(false);
    row.setAttribute(attribute, 'true');
    row.removeAttribute('role');
    const tail = document.createElement('span');
    tail.setAttribute('data-pa-combo-parts', 'true');
    tail.append(...parts);
    row.append(Object.assign(document.createElement('span'), { textContent: label }), tail);
    return row;
  };
  const createComboRow = ({ template, panel, combo }) => {
    const parts = combo.parts.map(({ text, isToggle, find }) =>
      createRowPart({
        text,
        isToggle,
        onActivate: () => {
          find(panel)?.click();
          // 原本那一列的狀態改完才看得到（例如清除模板後那一列會藏起來）
          setTimeout(() => refreshCombos(panel), COMBO_REFRESH_DELAY_MS);
        },
      }),
    );
    return rowWithParts({ template, attribute: combo.attribute, label: combo.label, parts });
  };
  // 原本的列藏起來；合併列的提示串起原本各列的說明（搜尋也搜得到）；勾選狀態、能不能按跟著原本那一列
  const refreshCombos = (panel) =>
    COMBOS.forEach((combo) => {
      const row = panel.querySelector(`:scope > [${combo.attribute}]`);
      if (!row) return;
      const sources = combo.parts.map(({ find }) => find(panel) ?? null);
      sources.filter(Boolean).forEach((source) => setIfChanged({ node: source, name: MERGED_ATTRIBUTE, value: 'true' }));
      const title = sources.filter(Boolean).map((source) => `${nativeLabelOf(source)}：${source.title || ''}`).join('\n');
      if (row.title !== title) row.title = title;
      row.querySelectorAll(`[${COMBO_PART_ATTRIBUTE}]`).forEach((part, index) => {
        const source = sources[index];
        part.toggleAttribute('hidden', !source || !isRowShown(source));
        if (part.getAttribute(COMBO_PART_ATTRIBUTE) === 'toggle') setIfChanged({ node: part, name: 'aria-checked', value: String(Boolean(source && isRowChecked(source))) });
      });
    });

  // 整份設定匯出／匯入（settings-backup.js）：跟合併列長得一樣（右邊兩顆小按鈕），但沒有被藏起來的原本那一列，直接呼叫
  const createBackupRow = (template) => {
    const runSafely = (run) => () => run().catch((error) => window.__paUi.notice({ title: '設定備份失敗', lines: [String(error?.message ?? error)] }));
    const row = rowWithParts({
      template,
      attribute: 'data-pa-settings-backup',
      label: '整份設定',
      parts: [
        createRowPart({ text: '匯出…', onActivate: runSafely(() => window.__paSettingsBackup.exportSettings()) }),
        createRowPart({ text: '匯入…', onActivate: runSafely(() => window.__paSettingsBackup.importSettings()) }),
      ],
    });
    row.title = '把各開關、工具列、主題、背景、自訂的資料夾與 agent 名字存成一個檔，換電腦或重灌時匯入。不含 LINE、手機通知等有金鑰的設定';
    return row;
  };

  // 辦公室互動（小手、打字特效、碎念、小劇場、摸頭…）的開關與台詞都在它自己的視窗，這裡只負責打開
  const createOfficeFunRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute('data-pa-office-fun', 'true');
    row.append(Object.assign(document.createElement('span'), { textContent: '台詞、時機、打字特效種類與預覽…' }));
    row.title = '角色台詞、多久講一次、打字特效種類，右邊可以預覽';
    row.addEventListener('click', () => window.__paOfficeFunEditor.open());
    return row;
  };

  // 辦公室互動的每個開關直接列在設定裡（點了馬上生效），台詞與預覽仍在另一個視窗
  const OFFICE_SWITCH_ATTRIBUTE = 'data-pa-office-switch';
  const createOfficeSwitchRows = (template) =>
    [...window.__paOfficeFunEditor.SWITCHES, { name: 'flames', title: '打字特效（火焰、小花、愛心、貓掌…）' }].map(({ name, title }) =>
      {
        const row = createCheckRow({
          template,
          attribute: OFFICE_SWITCH_ATTRIBUTE,
          label: title.split('（')[0],
          title,
          read: () => window.__paOfficeFun.isOn(name),
          write: async (isOn) => window.__paOfficeFun.setSwitch({ name, isOn }),
        });
        row.setAttribute(`data-pa-switch-${name.toLowerCase()}`, 'true');
        return row;
      });
  // 指令面板或互動視窗改了開關：開著的設定面板跟著更新
  window.addEventListener('pa-office-fun-changed', () => document.querySelectorAll(`[${OFFICE_SWITCH_ATTRIBUTE}]`).forEach((row) => row.paRefresh?.()));

  // 按了打開別的視窗的列
  const createActionRow = ({ template, attribute, label, title, run }) => {
    const row = template.cloneNode(false);
    row.setAttribute(attribute, 'true');
    row.append(Object.assign(document.createElement('span'), { textContent: label }));
    row.title = title;
    row.addEventListener('click', run);
    return row;
  };
  const createAppearanceRow = (template) =>
    createActionRow({ template, attribute: 'data-pa-appearance', label: '主題與背景…', title: '配色主題、辦公室與終端機的背景圖', run: () => document.querySelector('.pa-office-appearance')?.click() });
  const createShortcutsRow = (template) =>
    createActionRow({ template, attribute: 'data-pa-shortcuts', label: '快捷鍵一覽…', title: '所有快捷鍵', run: () => window.__paPalette?.showShortcuts() });

  const createCharacterRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute('data-pa-character', 'true');
    row.append(Object.assign(document.createElement('span'), { textContent: '🎭 角色名單（換角色、畫新角色）' }));
    row.title = '看全部角色、編輯、請 Claude 畫或從圖片轉';
    row.addEventListener('click', () => window.__pixelAgents.getActions()?.openCharacters());
    return row;
  };

  // 出問題時給開發者看的資料（app_log.rs）：版本、系統、claude 在哪裡、最近的 log
  const createDiagnosticsRow = (template) => {
    const row = template.cloneNode(false);
    row.setAttribute('data-pa-diagnostics', 'true');
    row.append(Object.assign(document.createElement('span'), { textContent: '複製診斷資訊' }));
    row.title = '出問題時用：把版本、系統、claude 的位置與最近的紀錄放進剪貼簿，貼給幫你查問題的人';
    row.addEventListener('click', async () => {
      try {
        await invoke('clipboard_set_text', { text: await invoke('diagnostics_report') });
        window.__paUi.notice({ title: '診斷資訊已複製', lines: ['貼給幫你查問題的人就可以。token 與家目錄已經遮掉，但紀錄裡可能有專案名稱，貼到公開的地方前先看一下。'] });
      } catch (error) {
        window.__paUi.notice({ title: '複製不了診斷資訊', lines: [window.__paUi.friendlyError(error)] });
      }
    });
    return row;
  };

  // ---- 工具列按鈕：五列收成一列摘要（顯示開著的按鈕圖示），點了展開各列調開關與順序 ----
  const TOOLBAR_SUMMARY_ATTRIBUTE = 'data-pa-toolbar-summary';
  const iconOf = (label) => label.split(' ')[0];
  const createToolbarSummaryRow = ({ template, panel }) => {
    const row = template.cloneNode(false);
    row.setAttribute(TOOLBAR_SUMMARY_ATTRIBUTE, 'true');
    row.title = '終端機右下角的按鈕：點一下展開，勾選要顯示哪些、用 ▲▼ 調順序';
    const icons = document.createElement('span');
    icons.setAttribute('data-pa-toolbar-icons', 'true');
    const showIcons = () => {
      const text = `${window.__paToolbar.buttons.filter(({ name }) => window.__paToolbar.isOn(name)).map(({ label }) => iconOf(label)).join(' ')}  ${view.isToolbarOpen ? '▾' : '›'}`;
      if (icons.textContent !== text) icons.textContent = text;
    };
    showIcons();
    row.append(Object.assign(document.createElement('span'), { textContent: '工具列按鈕' }), icons);
    row.addEventListener('click', () => {
      view.isToolbarOpen = !view.isToolbarOpen;
      showIcons();
      refreshVisibility(panel);
    });
    // 各列勾選或換順序後，摘要的圖示跟著變
    panel.addEventListener('click', (event) => event.target.closest?.(`[${TOOLBAR_ROW_ATTRIBUTE}]`) && setTimeout(showIcons));
    return row;
  };

  const ensureRow = () => {
    const template = anchorRow();
    if (template?.parentElement) ensureSearch(template.parentElement);
    if (template?.parentElement?.querySelector(`[${ROW_ATTRIBUTE}]`)) return applyGroups(template.parentElement);
    if (!template) return;
    // 放在面板所有列的最後面
    template.parentElement.append(createAppearanceRow(template), createShortcutsRow(template), createNewWindowRow(template), ...(window.__paOfficeFunEditor ? [...createOfficeSwitchRows(template), createOfficeFunRow(template)] : []), ...(window.__paCharacterMaker ? [createCharacterRow(template)] : []), createRow(template), ...(window.__paLine ? [window.__paLine.settingsRow(template)] : []), ...(window.__paLan ? [window.__paLan.settingsRow(template)] : []), ...(window.__paPhonePush ? [window.__paPhonePush.settingsRow(template)] : []), ...(window.__paUpdate ? [window.__paUpdate.settingsRow(template)] : []), ...(window.__paNode ? [window.__paNode.settingsRow(template)] : []), createHtmlRow(template), createAdvisorRow(template), createCodingStyleRow(template), createIdeBridgeRow(template), createTemplateRow(template), createClearTemplateRow(template), createVoiceKeyRow(template), ...(window.__paToolbar ? createToolbarRows(template) : []), createPowerRow(template), createSmoothRow(template), createDockBackgroundRow(template), createDesktopNotifyRow(template), createDesktopElicitRow(template), ...(IS_WINDOWS ? [createDesktopSendToastRow(template), createAttentionBadgeRow(template)] : []), createAttentionBubbleRow(template), ...(IS_WINDOWS ? [createRecordSystemRow(template), createRecordMicRow(template)] : []));
    const panel = template.parentElement;
    panel.append(...COMBOS.map((combo) => createComboRow({ template, panel, combo })), ...(window.__paToolbar ? [createToolbarSummaryRow({ template, panel })] : []), ...(window.__paSettingsBackup ? [createBackupRow(template)] : []), createDiagnosticsRow(template));
    if (window.__paToolbar) arrangeToolbarRows(panel);
    applyGroups(panel);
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
    [data-pa-grouped] > [data-pa-section-heading] {
      margin: 10px 8px 2px; padding-bottom: 3px; font-size: var(--pa-font-size-small); color: var(--color-accent-bright, #8b7bff);
      border-bottom: 1px solid var(--color-border, #4a4a6a);
    }
    [data-pa-grouped] > [data-pa-collapsed] { display: none !important; }
    [data-pa-collapsed], [data-pa-merged] { display: none !important; }
    /* 左邊分類、右邊內容：只有右邊清單捲動，列不能被壓扁 */
    [data-pa-grouped] > * { flex-shrink: 0; }
    [data-pa-settings-nav] {
      width: 196px; height: 100%; overflow-y: auto; box-sizing: border-box;
      display: flex; flex-direction: column; gap: 2px; padding: 4px 8px 4px 0; margin-right: 8px; border-right: 1px solid var(--color-border, #4a4a6a);
    }
    [data-pa-settings-nav] button {
      text-align: left; white-space: nowrap; padding: 8px 10px !important; cursor: pointer; border: 0; background: transparent; color: var(--color-text-muted, #ffffffb3);
      font-family: var(--pa-font) !important; font-size: var(--pa-font-size-title) !important;
    }
    [data-pa-settings-nav] button:hover { background: var(--color-panel-hover, #ffffff14); color: var(--color-text, #ffffffe6); }
    [data-pa-settings-nav] button[aria-selected="true"] { color: var(--color-text, #fff); background: var(--color-btn-bg, #2a2a3e); box-shadow: inset 3px 0 0 var(--color-accent-bright, #8b7bff); }
    [data-pa-settings-nav] button:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: -2px; }
    [data-pa-group-heading] {
      user-select: none; padding: 12px 10px 4px; font-family: var(--pa-font) !important; font-size: var(--pa-font-size-small) !important; letter-spacing: .04em;
      color: var(--color-text-muted, #ffffff99); border-bottom: 1px solid var(--color-border, #4a4a6a);
    }
    /* 合併列：右邊一排小按鈕；勾選類亮起來表示開著 */
    [data-pa-combo-parts], [data-pa-toolbar-icons] { display: flex; align-items: center; gap: 6px; }
    [data-pa-combo-part] {
      padding: 2px 10px; cursor: pointer; font-size: var(--pa-font-size-small) !important;
      border: 1px solid var(--color-border, #4a4a6a); background: var(--color-bg-dark, #00000040);
    }
    [data-pa-combo-part]:hover { background: var(--color-panel-hover, #3a3a52); }
    [data-pa-combo-part]:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    [data-pa-combo-part][aria-checked="true"] { background: var(--color-accent, #5b4bd5); border-color: var(--color-accent-bright, #8b7bff); color: #fff; }
    [data-pa-combo-part][aria-checked="true"]::before { content: '✓ '; }
    [data-pa-combo-part][hidden] { display: none; }
    /* 工具列按鈕展開後的各列：往右縮排，看得出是摘要列底下的 */
    [data-pa-grouped] > [data-pa-toolbar-row] { padding-left: 24px !important; }
    [data-pa-grouped] > [data-pa-toolbar-row] { cursor: grab; user-select: none; touch-action: none; }
    [data-pa-toolbar-controls] { display: flex; align-items: center; gap: 4px; }
    [data-pa-toolbar-move] { padding: 0 5px; cursor: pointer; font-size: 12px; line-height: 1; opacity: .75; }
    [data-pa-toolbar-move]:hover { opacity: 1; }
    [data-pa-toolbar-move][aria-disabled="true"] { opacity: .25; cursor: default; }
    [data-pa-settings-search] { flex: none; padding: 4px 10px 8px; }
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
    window.__paOnDomChange(ensureRow);
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
