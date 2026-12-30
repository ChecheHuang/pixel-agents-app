// 「編輯角色台詞」視窗（指令面板開）：每個時機各有開關與台詞（一行一句），加上間隔、節日前後天數與小動作的頻率。
// 按「儲存」才寫進去、立刻生效；「還原預設」只是把預設填回畫面，還沒儲存前都能取消。驗證在 office-fun-calc.js（讀與寫同一套）
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const calc = window.__paOfficeFunCalc;
  const SCREEN_ID = 'pa-office-screen';
  const ROOT_ID = 'pa-office-lines';
  const fun = () => window.__paOfficeFun;
  const ui = () => window.__paUi;

  // 比 __paUi 的彈窗（2000）低一層：「不存就關掉？」要蓋在上面
  const css = `
    #${ROOT_ID} { position: fixed; inset: 0; z-index: 1999; display: flex; align-items: center; justify-content: center; background: #0006; }
    #${ROOT_ID}, #${ROOT_ID} * { font-family: var(--pa-font) !important; font-size: var(--pa-font-size); box-sizing: border-box; }
    #${ROOT_ID} .pa-ol-box {
      width: min(1000px, calc(100vw - 32px)); max-height: 86vh; display: flex; flex-direction: column; gap: 10px; padding: 14px 16px;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
    }
    #${ROOT_ID} h3 { margin: 0; font-size: var(--pa-font-size-title) !important; }
    #${ROOT_ID} h4 { margin: 8px 0 0; font-weight: 600; }
    #${ROOT_ID} .pa-ol-hint { font-size: var(--pa-font-size-small) !important; opacity: .7; line-height: 1.5; }
    #${ROOT_ID} .pa-ol-body { display: flex; flex-direction: column; gap: 10px; overflow: auto; padding-right: 6px; }
    #${ROOT_ID} label { display: flex; align-items: center; gap: 8px; min-height: 28px; }
    #${ROOT_ID} .pa-ol-numbers { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; }
    #${ROOT_ID} input[type="checkbox"] { width: 16px; height: 16px; margin: 0; flex: none; accent-color: var(--color-accent, #5b4bd5); }
    #${ROOT_ID} input[type="number"], #${ROOT_ID} textarea { color: inherit; background: var(--color-bg-dark, #00000040); border: 1px solid var(--color-border, #4a4a6a); padding: 4px 8px; }
    #${ROOT_ID} input[type="number"] { width: 72px; min-height: 28px; }
    #${ROOT_ID} select { min-height: 28px; color: inherit; background: var(--color-bg, #1e1e2e); border: 1px solid var(--color-border, #4a4a6a); padding: 2px 8px; }
    #${ROOT_ID} textarea { width: 100%; min-height: 96px; line-height: 1.5; resize: vertical; }
    #${ROOT_ID} :is(input, textarea):focus { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: -1px; }
    #${ROOT_ID} .pa-ol-split { display: flex; gap: 14px; min-height: 0; flex: 1; }
    #${ROOT_ID} .pa-ol-split > .pa-ol-body { flex: 1; min-width: 0; }
    #${ROOT_ID} .pa-ol-side { display: flex; flex-direction: column; gap: 8px; width: 320px; flex: none; text-align: center; }
    #${ROOT_ID} #${SCREEN_ID} { position: relative; display: flex; flex-direction: column; align-items: center; justify-content: flex-start; width: 320px; height: 240px; overflow: hidden; background: #14141f; border: 1px solid #3a3a55; border-radius: 8px; }
    @media (max-width: 800px) { #${ROOT_ID} .pa-ol-side { display: none; } }
    #${ROOT_ID} .pa-ol-item { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    #${ROOT_ID} .pa-ol-buttons { display: flex; gap: 8px; }
    #${ROOT_ID} .pa-ol-buttons > :first-child { margin-right: auto; }
  `;
  const make = (tag, props = {}, children = []) => {
    const node = Object.assign(document.createElement(tag), props);
    node.append(...children);
    return node;
  };
  // 分三段顯示，每段裡的順序照 SWITCHES
  const SECTIONS = [
    { title: '打字時', names: ['hands'] },
    { title: '辦公室裡', names: ['reactions', 'lightSwitch', 'chatter', 'motions', 'pretendBusy', 'peeking', 'paperPlane', 'catVisitor', 'lift', 'snack', 'festival', 'actionPanel', 'guide', 'dayTally'] },
    { title: '對話區（終端機）', names: ['avatarMood', 'petting'] },
    { title: '看終端機／檔案時', names: ['cardAlive'] },
  ];

  // 在右側小舞台演一段
  const preview = (name, effect) => {
    const root = document.getElementById(ROOT_ID);
    const screen = root?.querySelector(`#${SCREEN_ID}`);
    if (!screen) return;
    root.querySelector('.pa-ol-caption').textContent = window.__paOfficeFunPreview.play({ name, screen, effect });
  };
  const previewButton = (name) => ui().button({ text: '▶ 看一下', title: '在右邊演一次給你看', onClick: () => preview(name) });
  const withPreview = (row, name) => make('div', { className: 'pa-ol-item' }, ['actionPanel', 'cardAlive', 'dayTally', 'guide', 'paperPlane', 'catVisitor', 'lift', 'snack'].includes(name) ? [row] : [row, previewButton(name)]);

  const checkbox = (text) => {
    const input = make('input', { type: 'checkbox' });
    return { input, row: make('label', {}, [input, make('span', { textContent: text })]) };
  };
  const numberInput = ({ name, min, max }) => {
    const input = make('input', { type: 'number', min: String(min), max: String(max), step: '1' });
    input.setAttribute('aria-label', name);
    return input;
  };
  const numbersRow = (parts) => make('div', { className: 'pa-ol-numbers' }, parts.map((part) => (typeof part === 'string' ? make('span', { textContent: part }) : part)));

  const SWITCHES = [
    { name: 'hands', title: '跟著敲（打字時角色卡上的小手）' },
    { name: 'reactions', title: '舉手／抱頭反應' },
    { name: 'lightSwitch', title: '辦公室裡燈的開關按鈕（指令面板一直可以關燈下班）' },
    { name: 'avatarMood', title: '頭像表情（終端機裡的笑臉、汗、舉手）' },
    { name: 'petting', title: '摸頭（點終端機裡的頭像，冒愛心、回一句話）' },
    { name: 'chatter', title: '角色碎念（總開關）' },
    { name: 'motions', title: '角色小動作（伸懶腰、喝咖啡、做完一輪跳一下…）' },
    { name: 'pretendBusy', title: '裝忙（兩個閒著的角色湊到同一張桌子，被你發現就散開）' },
    { name: 'peeking', title: '偷看（閒著的角色躡手躡腳去看正在忙的角色）' },
    { name: 'paperPlane', title: '紙飛機（agent 交接或傳話時丟給對方）' },
    { name: 'catVisitor', title: '貓咪訪客（偶爾來趴在鍵盤上，點一下才走）' },
    { name: 'lift', title: '拎起小人（按住拖曳，放下會暈一下）' },
    { name: 'snack', title: '下午點心（三點閒著的聚在一起吃布丁）' },
    { name: 'cardAlive', title: '角色卡小人的表情（舉手、抱頭、打瞌睡）' },
    { name: 'actionPanel', title: '辦公室右側的動作面板（按一下叫小人跳一下、集合、丟球…）' },
    { name: 'festival', title: '節慶佈置與節日台詞' },
    { name: 'guide', title: '小人嚮導（一天最多一句小提示，講過的不再講）' },
    { name: 'dayTally', title: '下班小結（關燈清單列出今天各專案做完幾輪）' },
  ];
  // 每組兩個數字欄位：設定裡的欄位名、上下限、前後的說明字
  const NUMBER_GROUPS = [
    { key: 'chatMinutes', fields: ['from', 'to'], range: calc.RANGES.chatMinutes, name: '碎念間隔', words: ['閒著時每隔', '到', '分鐘講一句'] },
    { key: 'motionMinutes', fields: ['from', 'to'], range: calc.RANGES.motionMinutes, name: '小動作間隔', words: ['小動作每隔', '到', '分鐘一次'] },
    { key: 'festivalDays', fields: ['lead', 'trail'], range: calc.FESTIVAL_DAYS, name: '節日前後天數', words: ['節日提前', '天開始、延後', '天結束'] },
  ];

  const EFFECT_OFF = 'off';
  const close = () => {
    window.__paOfficeFunPreview?.stop();
    document.getElementById(ROOT_ID)?.remove();
  };

  const buildForm = () => {
    const switches = SWITCHES.map(({ name, title }) => ({ name, ...checkbox(title) }));
    const numbers = NUMBER_GROUPS.map((group) => ({ ...group, inputs: group.fields.map((_, index) => numberInput({ name: `${group.name}（${index + 1}）`, min: group.range.min, max: group.range.max })) }));
    const effect = make('select', {}, [...fun().EFFECT_KINDS, { id: EFFECT_OFF, title: '🚫 關閉' }].map(({ id, title }) => make('option', { value: id, textContent: title })));
    effect.setAttribute('aria-label', '打字特效的樣式');
    // 還沒儲存的樣式也能先看
    const previewEffect = ui().button({ text: '▶ 看一下', title: '在右邊演一次給你看', onClick: () => effect.value !== EFFECT_OFF && preview('flames', effect.value) });
    const categories = calc.CATEGORIES.map(({ id, title }) => {
      const textarea = make('textarea', { spellcheck: false, placeholder: '一行一句；清空就不講話' });
      textarea.setAttribute('aria-label', `${title}的台詞`);
      return { id, title, textarea, ...checkbox(title) };
    });
    const fill = (settings) => {
      numbers.forEach(({ key, fields, inputs }) => inputs.forEach((input, index) => (input.value = String(settings[key][fields[index]]))));
      categories.forEach(({ id, input, textarea }) => {
        input.checked = settings.categories[id].isOn;
        textarea.value = settings.categories[id].lines.join('\n');
      });
    };
    const read = () => ({
      ...Object.fromEntries(numbers.map(({ key, fields, inputs }) => [key, Object.fromEntries(inputs.map((input, index) => [fields[index], input.value]))])),
      categories: Object.fromEntries(categories.map(({ id, input, textarea }) => [id, { isOn: input.checked, lines: calc.parseLines(textarea.value).lines }])),
    });
    const cutTitles = () => categories.filter(({ textarea }) => calc.parseLines(textarea.value).isCut).map(({ title }) => title);
    const isFestival = ({ id }) => calc.FESTIVAL_CATEGORIES.some((festival) => festival.id === id);
    const blockOf = ({ row, textarea }) => make('div', {}, [row, textarea]);
    const body = make('div', { className: 'pa-ol-body' }, [
      ...SECTIONS.flatMap(({ title, names }) => [
        make('h4', { textContent: title }),
        ...names.map((name) => withPreview(switches.find((item) => item.name === name).row, name)),
        ...(title === '打字時' ? [make('div', { className: 'pa-ol-item' }, [numbersRow(['打字特效', effect]), previewEffect])] : []),
      ]),
      make('h4', { textContent: '多久一次' }),
      ...numbers.map(({ inputs, words }) => numbersRow([words[0], inputs[0], words[1], inputs[1], words[2]])),
      make('h4', { textContent: '什麼時候講、講什麼' }),
      ...categories.filter((category) => !isFestival(category)).map(blockOf),
      make('h4', { textContent: '節日期間，閒著時會穿插這些' }),
      ...categories.filter(isFestival).map(blockOf),
    ]);
    const readSwitches = () => Object.fromEntries(switches.map(({ name, input }) => [name, input.checked]));
    const fillSwitches = (isOnOf) => switches.forEach(({ name, input }) => (input.checked = isOnOf(name)));
    return { body, fill, read, cutTitles, readSwitches, fillSwitches, effect };
  };

  const save = async (form) => {
    const cut = form.cutTitles();
    try {
      fun().saveSettings(form.read());
      const isEffectOff = form.effect.value === EFFECT_OFF;
      if (!isEffectOff) fun().setEffectKind(form.effect.value);
      if (fun().isOn('flames') === isEffectOff) fun().setSwitch({ name: 'flames', isOn: !isEffectOff });
      Object.entries(form.readSwitches()).filter(([name, isOn]) => fun().isOn(name) !== isOn).forEach(([name, isOn]) => fun().setSwitch({ name, isOn }));
    } catch (error) {
      // 視窗留著：打好的字不能不見
      return ui().notice({ title: '台詞沒有存起來', lines: [String(error?.message ?? error)] });
    }
    close();
    if (cut.length) await ui().notice({ title: '有些台詞被截短了', lines: [`每句最多 ${calc.MAX_LINE_LENGTH} 個字、每一類最多 ${calc.MAX_LINES} 句，超過的沒有存：${cut.join('、')}`] });
  };

  const open = () => {
    close();
    const form = buildForm();
    form.fill(fun().settings());
    form.fillSwitches(fun().isOn);
    form.effect.value = fun().isOn('flames') ? fun().effectKind() : EFFECT_OFF;
    const snapshot = () => JSON.stringify([form.read(), form.readSwitches(), form.effect.value]);
    const opened = snapshot();
    const cancel = async () => {
      if (snapshot() !== opened && !(await ui().confirm({ title: '不儲存就關掉？', lines: ['剛剛改的台詞與設定不會留下來。'], okText: '不儲存', cancelText: '繼續編輯' }))) return;
      close();
    };
    const restore = () => {
      form.fill(calc.defaultSettings());
      form.fillSwitches(() => true);
      form.effect.value = fun().EFFECT_KINDS[0].id;
    };
    const box = make('div', { className: 'pa-ol-box' }, [
      make('h3', { textContent: '辦公室互動設定' }),
      make('div', { className: 'pa-ol-hint', textContent: `一行一句，每句最多 ${calc.MAX_LINE_LENGTH} 個字、每類最多 ${calc.MAX_LINES} 句。清空某一類就代表那一類不講話。只存在這台電腦。` }),
      make('div', { className: 'pa-ol-split' }, [
        form.body,
        make('div', { className: 'pa-ol-side' }, [
          make('div', { id: SCREEN_ID }),
          make('div', { className: 'pa-ol-caption', textContent: '按左邊的「▶ 看一下」，在這裡演給你看。' }),
        ]),
      ]),
      make('div', { className: 'pa-ol-buttons' }, [
        ui().button({ text: '還原預設', title: '把預設的台詞與設定填回來（按儲存才生效）', onClick: restore }),
        ui().button({ text: '取消', onClick: cancel }),
        ui().button({ text: '儲存', isPrimary: true, onClick: () => save(form) }),
      ]),
    ]);
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    box.setAttribute('aria-label', '辦公室互動設定');
    const style = make('style', { textContent: css });
    const root = make('div', { id: ROOT_ID }, [style, box]);
    // 打字不能漏到底下的辦公室快捷鍵（方向鍵會讓選到的人物走動）；選字中的 Esc 是取消選字，不關視窗
    root.addEventListener('keydown', (event) => {
      event.stopPropagation();
      if (event.key === 'Escape' && !event.isComposing) cancel();
    });
    document.body.append(root);
    form.body.querySelector('input')?.focus();
  };

  window.__paOfficeFunEditor = Object.freeze({ open, SWITCHES });
})();
