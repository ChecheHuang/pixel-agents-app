// 辦公室小互動（office-fun.js、office-fun-editor.js、office-ball.js、office-decor.js）用的純計算與固定台詞：節日日期、設定的驗證、挑台詞、丟球。
// 不碰畫面、不讀現在時間、不連網也不呼叫任何模型，所以可以直接用 node 測：node --test src/office-fun-calc.test.js。掛在 window.__paOfficeFunCalc。
(() => {
  // ---- 節日 ----
  // 農曆節日的國曆日期用內建表，不用 Intl 的 chinese calendar：實測它算 2027 年春節會差一天（正確是 2/6）。
  // 表只到 2030 年，之後的農曆節日不會出現（國曆的照常），要延長就往下加
  const LUNAR_DATES = {
    lunarNewYear: { 2027: [2, 6], 2028: [1, 26], 2029: [2, 13], 2030: [2, 3] },
    dragonBoat: { 2027: [6, 9], 2028: [5, 28], 2029: [6, 16], 2030: [6, 5] },
    midAutumn: { 2027: [9, 15], 2028: [10, 3], 2029: [9, 22], 2030: [9, 12] },
  };
  // startOf：那一年節日第一天的 [月, 日]；offset：從那天往前或往後幾天開始算（過年從除夕算起）；days：節日本身幾天
  const FESTIVALS = [
    { id: 'newYear', title: '元旦', startOf: () => [1, 1], offset: 0, days: 1 },
    { id: 'lunarNewYear', title: '過年（除夕到初五）', startOf: (year) => LUNAR_DATES.lunarNewYear[year], offset: -1, days: 6 },
    { id: 'dragonBoat', title: '端午', startOf: (year) => LUNAR_DATES.dragonBoat[year], offset: 0, days: 1 },
    { id: 'midAutumn', title: '中秋', startOf: (year) => LUNAR_DATES.midAutumn[year], offset: 0, days: 1 },
    { id: 'christmas', title: '聖誕', startOf: () => [12, 24], offset: 0, days: 2 },
  ];
  const MS_PER_DAY = 86_400_000;
  // 用 UTC 算「第幾天」：只看年月日，日光節約時間不會讓一天變成 23 小時
  const dayNumber = ({ year, month, day }) => Math.round(Date.UTC(year, month - 1, day) / MS_PER_DAY);

  // 今天（電腦當地日期）是哪個節日的佈置期間；沒有就是 null。兩個節日的前後幾天重疊時取比較近的，一樣近取接下來的那個
  const festivalOn = ({ date, leadDays, trailDays }) => {
    const year = date.getFullYear();
    const today = dayNumber({ year, month: date.getMonth() + 1, day: date.getDate() });
    const near = FESTIVALS.flatMap((festival) =>
      [year - 1, year, year + 1].flatMap((candidateYear) => {
        const start = festival.startOf(candidateYear);
        if (!start) return [];
        const first = dayNumber({ year: candidateYear, month: start[0], day: start[1] }) + festival.offset;
        const last = first + festival.days - 1;
        const daysBefore = Math.max(0, first - today);
        const daysAfter = Math.max(0, today - last);
        return daysBefore <= leadDays && daysAfter <= trailDays ? [{ id: festival.id, distance: daysBefore + daysAfter, daysAfter }] : [];
      }),
    );
    return near.sort((a, b) => a.distance - b.distance || a.daysAfter - b.daysAfter)[0]?.id ?? null;
  };

  // ---- 台詞與時機 ----
  // 台詞不能像真的工作回報（「完成了」「測試過了」），不然會被當真
  const TRIGGERS = [
    {
      id: 'idle',
      title: '閒著的時候',
      lines: ['今天的雲好像棉花糖', '有人看到我的杯子嗎？', '窗外那隻鳥又來了', '肚子有點餓…', '這張椅子越坐越舒服', '等等要喝什麼好呢', '剛剛差點睡著', '地板是不是剛拖過？', '好想吃布丁', '發呆也是一種才華', '盆栽今天看起來心情不錯', '你有沒有聽到咕嚕聲？'],
    },
    { id: 'turnDone', title: '某個 agent 做完一輪', lines: ['呼～伸個懶腰', '去倒杯水', '換你囉', '腳麻了…', '來一首輕快的歌', '休息一下下'] },
    { id: 'lightsOn', title: '開燈上工', lines: ['早安！', '哇，好亮', '新的一天～', '再五分鐘…', '咖啡呢？'] },
    { id: 'lightsOff', title: '關燈下班前一刻', lines: ['明天見～', '晚安', '路上小心', '下班囉！', '記得吃晚餐'] },
    { id: 'petted', title: '被摸頭（點終端機裡的頭像）', lines: ['嘿嘿～', '再摸一下嘛', '頭髮亂掉了啦', '好舒服喔…', '呼嚕呼嚕', '（害羞）', '今天也請多關照', '摸摸充電中'] },
  ];
  const FESTIVAL_LINES = {
    newYear: ['新年快樂！', '今年也請多指教', '跨年煙火好漂亮', '日曆又換一本新的'],
    lunarNewYear: ['恭喜發財！', '紅包拿來～', '年糕要煎的還是炸的？', '新年快樂，萬事如意', '瓜子嗑到停不下來'],
    dragonBoat: ['端午安康', '你是南部粽派還是北部粽派？', '今天來立蛋', '粽葉好香', '好想看划龍舟'],
    midAutumn: ['中秋快樂', '月亮好圓', '柚子帽誰要戴？', '烤肉的味道…', '蛋黃酥還有嗎？'],
    christmas: ['聖誕快樂！', '叮叮噹～', '襪子掛好了嗎？', '好想堆雪人', '交換禮物抽到什麼？'],
  };
  const FESTIVAL_CATEGORIES = FESTIVALS.map(({ id, title }) => ({ id, title, lines: FESTIVAL_LINES[id] }));
  const CATEGORIES = [...TRIGGERS, ...FESTIVAL_CATEGORIES];

  // ---- 設定：讀進來與存下去都過同一套驗證 ----
  const MAX_LINE_LENGTH = 40;
  const MAX_LINES = 50;
  // 每個數字設定的上下限與預設。間隔的下限是為了不洗版
  const RANGES = {
    chatMinutes: { min: 3, max: 240, defaults: { from: 10, to: 25 } },
    motionMinutes: { min: 1, max: 120, defaults: { from: 2, to: 6 } },
  };
  const FESTIVAL_DAYS = { min: 0, max: 14, defaults: { lead: 3, trail: 1 } };

  const numberIn = ({ value, min, max, fallback }) => {
    const number = typeof value === 'string' && value.trim() === '' ? NaN : Number(value ?? NaN);
    return Number.isFinite(number) ? Math.min(max, Math.max(min, Math.round(number))) : fallback;
  };
  // 最短比最長還大就對調，不當成錯誤
  const rangeOf = ({ raw, range }) => {
    const [from, to] = ['from', 'to'].map((key) => numberIn({ value: raw?.[key], min: range.min, max: range.max, fallback: range.defaults[key] }));
    return { from: Math.min(from, to), to: Math.max(from, to) };
  };
  // 以字元（不是 UTF-16 單位）截短，表情符號才不會被切成兩半
  const cleanLine = (line) => [...line.replace(/\s+/g, ' ').trim()].slice(0, MAX_LINE_LENGTH).join('').trim();
  const cleanLines = (lines) => lines.map(cleanLine).filter(Boolean).slice(0, MAX_LINES);
  // 編輯框的文字（一行一句）→ 台詞；isCut：有句子太長被截短、或太多被丟掉，要告訴使用者
  const parseLines = (text) => {
    const written = text.split(/\r?\n/).map((line) => line.replace(/\s+/g, ' ').trim()).filter(Boolean);
    return { lines: cleanLines(written), isCut: written.length > MAX_LINES || written.some((line) => [...line].length > MAX_LINE_LENGTH) };
  };
  // 清空的類別（[]）代表這一類不講話，要跟「沒存過／壞掉」分開：壞掉才退回預設
  const categoryOf = ({ raw, category }) => ({
    isOn: typeof raw?.isOn === 'boolean' ? raw.isOn : true,
    lines: Array.isArray(raw?.lines) && raw.lines.every((line) => typeof line === 'string') ? cleanLines(raw.lines) : category.lines,
  });
  const settingsOf = (raw) => ({
    categories: Object.fromEntries(CATEGORIES.map((category) => [category.id, categoryOf({ raw: raw?.categories?.[category.id], category })])),
    chatMinutes: rangeOf({ raw: raw?.chatMinutes, range: RANGES.chatMinutes }),
    motionMinutes: rangeOf({ raw: raw?.motionMinutes, range: RANGES.motionMinutes }),
    festivalDays: Object.fromEntries(
      ['lead', 'trail'].map((key) => [key, numberIn({ value: raw?.festivalDays?.[key], min: FESTIVAL_DAYS.min, max: FESTIVAL_DAYS.max, fallback: FESTIVAL_DAYS.defaults[key] })]),
    ),
  });
  const defaultSettings = () => settingsOf(null);
  const parseSettings = (text) => {
    try {
      return settingsOf(JSON.parse(text ?? 'null'));
    } catch {
      return defaultSettings();
    }
  };

  // ---- 挑誰、挑哪一句 ----
  // roll：0～1 的亂數，由呼叫端給，這裡才測得到
  const pickOne = ({ items, roll }) => items[Math.min(items.length - 1, Math.floor(roll * items.length))] ?? null;
  // 不連講兩次同一句（只有一句時沒得挑）
  const pickLine = ({ lines, last, roll }) => {
    const fresh = lines.filter((line) => line !== last);
    return pickOne({ items: fresh.length ? fresh : lines, roll });
  };
  const linesOf = ({ settings, id }) => (id && settings.categories[id].isOn ? settings.categories[id].lines : []);
  const FESTIVAL_LINE_SHARE = 0.5;
  // 閒著時講哪一類：節日期間一半機會講節日的；其中一類關掉或清空就都講另一類
  const idleLines = ({ settings, festivalId, roll }) => {
    const festive = linesOf({ settings, id: festivalId });
    const usual = linesOf({ settings, id: 'idle' });
    if (!festive.length || !usual.length) return festive.length ? festive : usual;
    return roll < FESTIVAL_LINE_SHARE ? festive : usual;
  };
  const MS_PER_MINUTE = 60_000;
  const waitMsOf = ({ minutes, roll }) => Math.round((minutes.from + (minutes.to - minutes.from) * roll) * MS_PER_MINUTE);
  // 可以碎念的角色：手上沒事、頭上沒泡泡、沒在跟使用者示意
  const canChat = ({ character, waitingKind }) =>
    !character.isSubagent && !character.isActive && !character.bubbleType && !character.usageLimit && !character.matrixEffect && !character.gesture && !character.turnFailedSec && !waitingKind;

  // ---- 丟球：球飛出去彈幾下、寵物追（偶爾沒接好又滾走）、叼回主人身邊蹭一蹭；其他寵物跟著追 ----
  const FLIGHT_SEC = 0.9;
  const FLIGHT_LIFT = 36;
  // 落地後越彈越低
  const BOUNCES = [{ sec: 0.35, lift: 12 }, { sec: 0.26, lift: 6 }, { sec: 0.18, lift: 3 }];
  const ROLL_SEC = 0.6;
  const CHASE_SPEED = 95;
  const RETURN_SPEED = 60;
  const RIVAL_SPEED = 75;
  // 跟在後面的寵物彼此隔多開
  const RIVAL_GAP_PX = 10;
  const HOP_SEC = 0.3;
  const HOP_PX = 4;
  const NUZZLE_SEC = 0.4;
  const NUZZLE_PX = 3;
  const REACH_PX = 4;
  // 開心一下再結束
  const HAPPY_SEC = 1.6;
  // 保險：寵物一直追不到就收掉
  const GAME_MAX_SEC = 25;

  const bounceLift = (sinceLanded) => {
    let left = sinceLanded;
    for (const { sec, lift } of BOUNCES) {
      if (left < sec) return lift * Math.sin((Math.PI * left) / sec);
      left -= sec;
    }
    return 0;
  };
  const between = ({ from, to, ratio }) => ({ x: from.x + (to.x - from.x) * ratio, y: from.y + (to.y - from.y) * ratio });
  // 球現在的地面位置（x、y）與離地高度（lift）；rolledAt 有值代表沒接好、正從 from 滾到 to
  const ballAt = ({ from, to, elapsedSec, rolledAt = null }) => {
    if (rolledAt !== null) {
      const ratio = Math.min(1, (elapsedSec - rolledAt) / ROLL_SEC);
      return { ...between({ from, to, ratio: 1 - (1 - ratio) ** 2 }), lift: 0, isLanded: true };
    }
    const flight = Math.min(1, elapsedSec / FLIGHT_SEC);
    const lift = flight < 1 ? FLIGHT_LIFT * Math.sin(Math.PI * flight) : bounceLift(elapsedSec - FLIGHT_SEC);
    return { ...between({ from, to, ratio: flight }), lift, isLanded: flight === 1 };
  };
  const moveToward = ({ from, to, distance }) => {
    const gap = Math.hypot(to.x - from.x, to.y - from.y);
    if (gap <= distance) return { x: to.x, y: to.y };
    return { x: from.x + ((to.x - from.x) * distance) / gap, y: from.y + ((to.y - from.y) * distance) / gap };
  };
  const isNear = ({ a, b }) => Math.hypot(a.x - b.x, a.y - b.y) <= REACH_PX;
  const hopAt = (elapsedSec) => Math.round(Math.abs(Math.sin((Math.PI * elapsedSec) / HOP_SEC)) * HOP_PX);
  // slipTo：第一次沒接好時球滾去的地方；null 是一次就接到
  const startGame = ({ agentId, from, to, slipTo = null }) => ({ agentId, from, to, slipTo, rolledAt: null, phase: 'chase', elapsedSec: 0, chasedSec: 0, happySec: 0 });
  // 推進一格：回傳新的這一局與寵物該去的位置（lift 是跳起來多高）；結束了回 null。pet：寵物現在的位置，home：主人身邊
  const stepGame = ({ game, dt, pet, home }) => {
    const elapsedSec = game.elapsedSec + dt;
    // 只算寵物追的時間：球可能先在地上等了很久才有寵物有空
    const chasedSec = game.chasedSec + dt;
    if (!pet || !home || chasedSec > GAME_MAX_SEC) return null;
    const next = { ...game, elapsedSec, chasedSec };
    const hopping = (point) => ({ ...point, lift: hopAt(elapsedSec) });
    if (game.phase === 'chase') {
      const ball = ballAt(next);
      const target = hopping(moveToward({ from: pet, to: ball, distance: CHASE_SPEED * dt }));
      // isHeld：球還叼在辦公室的狗嘴裡，追到了也先搶不下來
      if (game.isHeld || !ball.isLanded || !isNear({ a: pet, b: ball })) return { ...next, target };
      if (!game.slipTo) return { ...next, phase: 'return', target };
      return { ...next, from: { x: ball.x, y: ball.y }, to: game.slipTo, slipTo: null, rolledAt: elapsedSec, target };
    }
    if (game.phase === 'return') {
      const phase = isNear({ a: pet, b: home }) ? 'happy' : 'return';
      return { ...next, phase, target: hopping(moveToward({ from: pet, to: home, distance: RETURN_SPEED * dt })) };
    }
    const happySec = game.happySec + dt;
    if (happySec > HAPPY_SEC) return null;
    // 在主人腳邊左右蹭
    const x = home.x + Math.round(Math.sin((2 * Math.PI * happySec) / NUZZLE_SEC) * NUZZLE_PX);
    return { ...next, happySec, target: { x, y: home.y, lift: 0 } };
  };
  // 沒搶到的寵物：排隊跟在叼球的（或正在追的）那隻後面
  const rivalStep = ({ rival, leader, place, elapsedSec, dt }) => {
    const side = rival.x < leader.x ? -1 : 1;
    const behind = { x: leader.x + side * RIVAL_GAP_PX * (place + 1), y: leader.y };
    const point = moveToward({ from: rival, to: behind, distance: RIVAL_SPEED * dt });
    return { ...point, lift: isNear({ a: rival, b: behind }) ? 0 : hopAt(elapsedSec + (place + 1) * (HOP_SEC / 3)) };
  };

  // ---- 節慶佈置：掛在牆上的一條裝飾 ----
  const TILE = 16;
  const WALL = 0;
  const VOID = 255;
  // 太短的牆（隔間的柱子）不掛
  const MIN_RUN_TILES = 3;
  // 每一列裡「牆的正面」（下面是地板的牆）連續的幾段
  const wallRuns = ({ tiles, cols, rows }) => {
    const isFront = ({ col, row }) => {
      const below = row + 1 < rows ? tiles[(row + 1) * cols + col] : VOID;
      return tiles[row * cols + col] === WALL && below !== WALL && below !== VOID;
    };
    return Array.from({ length: rows }, (_, row) =>
      Array.from({ length: cols + 1 }, (_, col) => col)
        .reduce(
          ({ runs, start }, col) => {
            const isOn = col < cols && isFront({ col, row });
            if (isOn) return { runs, start: start ?? col };
            return { runs: start === null ? runs : [...runs, { row, col: start, tiles: col - start }], start: null };
          },
          { runs: [], start: null },
        )
        .runs.filter((run) => run.tiles >= MIN_RUN_TILES),
    ).flat();
  };

  const DECOR_COLORS = {
    k: '#2a1c18', r: '#d8342e', R: '#ff7a66', y: '#ffd23f', Y: '#fff2a8', g: '#2f8f4e', G: '#79c96b', b: '#4a86e0', w: '#ffffff', p: '#ff9fc0', n: '#8a5a34', N: '#c08a52', s: '#7a7f8c',
  };
  // 掛飾（原創像素圖，一個字元一格）
  const LANTERN = ['...y...', '..yyy..', '.rrrrr.', 'rRrrrrr', 'rRryrrr', 'rRrrrrr', '.rrrrr.', '..yyy..', '...y...', '..y.y..'];
  const FORTUNE = ['....r....', '...ryr...', '..ryyyr..', '.ryryryr.', 'ryyyyyyyr', '.ryryryr.', '..ryyyr..', '...ryr...', '....r....'];
  const ZONGZI = ['....y....', '...yGy...', '...GgG...', '..GgGgG..', '..GyyyG..', '.GgGgGgG.', '.GGgGgGG.', '..kkkkk..'];
  const HERBS = ['..rrr..', '...r...', '..GgG..', '.G.g.G.', 'G.GgG.G', '.G.g.G.', 'G..g..G', '...g...'];
  const MOON = ['..yyyyy..', '.yYYYyyy.', 'yYYYyyyyy', 'yYYyyNyyy', 'yYyyyyyyy', 'yyyNyyyyy', 'yyyyyyNyy', '.yyyyyyy.', '..yyyyy..'];
  const RABBIT = ['.w...w.', '.wp.wp.', '.ww.ww.', '.wwwww.', 'wwkwkww', 'wwwpwww', '.wwwww.', 'wwwwwww', 'wwwwwww'];
  const WREATH = ['..gGggG..', '.gGrgGgg.', 'gGg...gGg', 'rg.....gr', 'Gg.....gG', 'gGg...gGg', '.gGrrrGg.', '..rrrrr..', '..r...r..'];
  const STOCKING = ['wwwww.', 'wwwww.', '.rRrr.', '.rRrr.', '.rRrr.', '.rRrrr', '.rrrrr', '..rrr.'];
  const STAR = ['....y....', '....y....', '.y.yYy.y.', '..yYYYy..', 'yyYYwYYyy', '..yYYYy..', '.y.yYy.y.', '....y....', '....y....'];
  const HAT = ['...y...', '..yyy..', '...b...', '..bwb..', '..bbb..', '.wbbbw.', '.bbwbb.', 'yyyyyyy'];
  // string：線的顏色；beads：線上小燈／小旗的顏色輪流；bead：形狀；hangings：輪流掛的東西
  const DECOR = {
    newYear: { string: 's', beads: ['r', 'y', 'b', 'G'], bead: 'flag', hangings: [STAR, HAT] },
    lunarNewYear: { string: 'y', beads: ['r', 'y'], bead: 'bulb', hangings: [LANTERN, FORTUNE] },
    dragonBoat: { string: 'g', beads: ['G', 'y'], bead: 'bulb', hangings: [ZONGZI, HERBS] },
    midAutumn: { string: 's', beads: ['Y', 'y'], bead: 'bulb', hangings: [MOON, RABBIT] },
    christmas: { string: 'g', beads: ['r', 'y', 'b', 'w'], bead: 'bulb', hangings: [WREATH, STOCKING] },
  };
  const BEADS = { bulb: ['##', '##'], flag: ['###', '###', '.#.'] };
  const SAG_PX = 3;
  const BEAD_EVERY_PX = 8;
  const HANGING_EVERY_PX = 64;
  const DECOR_HEIGHT = SAG_PX + 12;
  const sagAt = (x) => Math.round(SAG_PX * Math.abs(Math.sin((x * Math.PI) / (HANGING_EVERY_PX / 2))));
  // 掛飾描一圈深色：牆可能是白的，月亮與兔子才看得出來
  const outlined = (rows) => {
    const cellAt = ({ x, y }) => rows[y]?.[x] ?? '.';
    const isFilled = ({ x, y }) => cellAt({ x, y }) !== '.';
    return Array.from({ length: rows.length + 2 }, (_, gridY) =>
      Array.from({ length: rows[0].length + 2 }, (_unused, gridX) => {
        const [x, y] = [gridX - 1, gridY - 1];
        if (isFilled({ x, y })) return cellAt({ x, y });
        return [{ x: x - 1, y }, { x: x + 1, y }, { x, y: y - 1 }, { x, y: y + 1 }].some(isFilled) ? 'k' : '.';
      }).join(''),
    );
  };
  // 一條裝飾的每個像素（相對左上角）；tiles：這段牆幾格寬
  const decorPixels = ({ festivalId, tiles }) => {
    const { string, beads, bead, hangings } = DECOR[festivalId];
    const width = tiles * TILE;
    const stamp = ({ rows, left, top, colorOf }) =>
      rows.flatMap((row, y) => [...row].flatMap((cell, x) => (cell === '.' || left + x < 0 || left + x >= width ? [] : [{ x: left + x, y: top + y, color: DECOR_COLORS[colorOf(cell)] }])));
    const line = Array.from({ length: width }, (_, x) => ({ x, y: sagAt(x), color: DECOR_COLORS[string] }));
    const lights = Array.from({ length: Math.floor(width / BEAD_EVERY_PX) }, (_, index) => {
      const left = index * BEAD_EVERY_PX + BEAD_EVERY_PX / 2 - 1;
      return stamp({ rows: BEADS[bead], left, top: sagAt(left) + 1, colorOf: () => beads[index % beads.length] });
    }).flat();
    const hung = Array.from({ length: Math.ceil((width - HANGING_EVERY_PX / 2) / HANGING_EVERY_PX) }, (_, index) => {
      const rows = outlined(hangings[index % hangings.length]);
      const center = HANGING_EVERY_PX / 2 + index * HANGING_EVERY_PX;
      return stamp({ rows, left: center - Math.floor(rows[0].length / 2), top: 0, colorOf: (cell) => cell });
    }).flat();
    return [...line, ...lights, ...hung];
  };
  // 牆的圖比牆那一格高一格，最上面這幾像素是牆頂，裝飾掛在牆頂下緣
  const WALL_TOP_PX = 8;
  // 給前端 officeState.decor 的東西（跟家具同一種格式）：zY 比牆與牆上的畫大一點點，站在牆前的角色照樣擋住裝飾
  const decorInstances = ({ festivalId, layout }) =>
    wallRuns(layout).map(({ row, col, tiles }) => {
      const colors = new Map(decorPixels({ festivalId, tiles }).map(({ x, y, color }) => [`${x},${y}`, color]));
      const sprite = Array.from({ length: DECOR_HEIGHT }, (_, y) => Array.from({ length: tiles * TILE }, (_unused, x) => colors.get(`${x},${y}`) ?? ''));
      return { sprite, x: col * TILE, y: (row - 1) * TILE + WALL_TOP_PX, zY: (row + 1) * TILE + 0.5 };
    });

  // ---- 下班小結 ----
  const dayKeyOf = (date) => `${date.getFullYear()}-${date.getMonth() + 1}-${date.getDate()}`;

  // ---- 下午點心 ----
  const SNACK_HOURS = { from: 15, to: 16 };
  // 離下一次可以發點心還有多久：今天還沒發、正在點心時間內是 0；lastDay 是上次發的那天（dayKeyOf）
  const msUntilSnack = ({ now, lastDay }) => {
    const isServed = lastDay === dayKeyOf(now);
    if (!isServed && now.getHours() >= SNACK_HOURS.from && now.getHours() < SNACK_HOURS.to) return 0;
    const isStillAhead = !isServed && now.getHours() < SNACK_HOURS.from;
    const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (isStillAhead ? 0 : 1), SNACK_HOURS.from);
    return next - now;
  };
  // 記一輪做完；跨日就重新算起
  const addTurn = ({ tally, day, folder }) => {
    const folders = tally?.day === day ? tally.folders : {};
    return { day, folders: { ...folders, [folder]: (folders[folder] ?? 0) + 1 } };
  };
  const TOP_FOLDERS = 3;
  // 今天的戰績；今天還沒做完任何一輪就是 null
  const tallyOf = ({ tally, day }) => {
    if (tally?.day !== day) return null;
    const rows = Object.entries(tally.folders).map(([name, turns]) => ({ name, turns }));
    return { total: rows.reduce((sum, { turns }) => sum + turns, 0), busiest: rows.sort((a, b) => b.turns - a.turns).slice(0, TOP_FOLDERS) };
  };

  // ---- 小人嚮導 ----
  // needs：那個功能的開關名字，關掉了就不提
  const TIPS = [
    { id: 'look', line: '右鍵角色卡，可以幫我換造型' },
    { id: 'folderLook', line: '資料夾按右鍵，能固定誰上班' },
    { id: 'panel', needs: 'actionPanel', line: '右邊按鈕可以請我喝咖啡' },
    { id: 'petting', needs: 'petting', line: '點終端機的頭像可以摸摸我' },
    { id: 'terminal', line: '按 Ctrl+` 能收起終端機' },
    { id: 'settings', line: '嫌我們吵？左下角設定能關' },
  ];
  // 一天最多一句、講過的不再講
  const nextTip = ({ seen, lastDay, day, isOn }) =>
    lastDay === day ? null : (TIPS.find(({ id, needs }) => !seen.includes(id) && (!needs || isOn(needs))) ?? null);

  const calc = {
    dayKeyOf, msUntilSnack, addTurn, tallyOf, TIPS, nextTip,
    FESTIVALS, FESTIVAL_CATEGORIES, TRIGGERS, CATEGORIES, MAX_LINE_LENGTH, MAX_LINES, RANGES, FESTIVAL_DAYS, TILE, DECOR_HEIGHT,
    festivalOn, settingsOf, defaultSettings, parseSettings, parseLines, linesOf, idleLines, pickOne, pickLine, waitMsOf, canChat,
    ballAt, startGame, stepGame, rivalStep, wallRuns, outlined, decorPixels, decorInstances,
  };
  if (typeof module === 'object' && module.exports) module.exports = calc;
  else window.__paOfficeFunCalc = calc;
})();
