// 終端機頭像的表情與摸頭（avatar-mood.js）用的純計算與像素圖：一輪的結尾在哪一列、怎麼在畫面上認回同一個結尾。
// 不碰畫面，可以直接用 node 測：node --test src/avatar-mood-calc.test.js。掛在 window.__paAvatarMoodCalc。
(() => {
  // ---- 像素圖（描邊由 office-fun-calc.js 的 outlined 補，字元是 k）----
  const COLORS = { k: '#2a2438', O: '#2a2438', Y: '#ffd866', P: '#f48fa6', B: '#82c4ff', W: '#fff6e8', S: '#f2c9a0' };
  const SPRITES = {
    happy: ['..YYYYY..', '.YYYYYYY.', 'YYOYYYOYY', 'YYOYYYOYY', 'YPYYYYYPY', 'YYOYYYOYY', '.YYOOOYY.', '..YYYYY..'],
    sweat: ['..B...', '..BB..', '.BBB..', 'BBWBBB', 'BWWBBB', 'BWBBBB', 'BBBBBB', '.BBBB.'],
    hand: ['..S.S.S', '..S.S.S', 'S.S.S.S', 'S.SSSSS', 'SSSSSSS', '.SSSSSS', '..SSSSS', '...SSS.'],
    heart: ['.PP.PP.', 'PWPPPPP', 'PWPPPPP', 'PPPPPPP', '.PPPPP.', '..PPP..', '...P...'],
  };

  // ---- 認出一輪的結尾 ----
  // Claude Code 會自己重印畫面（全螢幕模式往回捲、一般模式改寬度），記第幾列沒有用。
  // 改記「結尾往前這麼多個字」：只留文字與數字，換行位置、框線、捲軸變了都不影響
  const KEY_LENGTH = 48;
  const compact = (text) => text.replace(/[^\p{L}\p{N}]/gu, '');
  // 輸入框：提示字元那一列，正上方是框線（跟前端 typing/inputBox.ts 同一套規則）
  const PROMPT_LINE = /^\s*(?:│\s*)?[❯>](?:\s|$)/;
  const BORDER_LINE = /^\s*[╭─]{3}/;
  const lastIndexWhere = ({ items, isMatch }) => items.reduce((found, item, index) => (isMatch(item, index) ? index : found), -1);
  // 這一輪最後有字的那一列（輸入框上面最近的一列）；認不出輸入框就是 -1，不猜
  const turnEndRow = (lines) => {
    const prompt = lastIndexWhere({ items: lines, isMatch: (line, index) => index > 0 && PROMPT_LINE.test(line) && BORDER_LINE.test(lines[index - 1]) });
    return prompt < 0 ? -1 : lastIndexWhere({ items: lines.slice(0, prompt - 1), isMatch: (line) => compact(line) !== '' });
  };
  // 每一列結尾的記號；前面的字不夠長、或這一列沒有字就是 null
  const keysOf = (lines) =>
    lines.reduce(
      ({ tail, keys }, line) => {
        const text = compact(line);
        const next = (tail + text).slice(-KEY_LENGTH);
        return { tail: next, keys: [...keys, text && next.length === KEY_LENGTH ? next : null] };
      },
      { tail: '', keys: [] },
    ).keys;
  const turnEndKey = (lines) => {
    const row = turnEndRow(lines);
    return row < 0 ? null : keysOf(lines)[row];
  };

  // 每個終端機最多記幾輪，舊的先忘
  const MAX_TURNS = 200;
  // 記下一輪的表情，回傳新的 Map。replacedKey：同一輪稍早記的（那時結尾還沒印完），換成新的。
  // 兩輪結尾一模一樣、表情卻不同：分不出哪個是哪個，兩個都不畫（記成 null）
  const rememberTurn = ({ turns, key, mood, replacedKey = null }) => {
    const kept = [...turns].filter(([known]) => known !== replacedKey);
    const known = new Map(kept);
    const isAmbiguous = known.has(key) && known.get(key) !== mood;
    return new Map([...kept.filter(([other]) => other !== key), [key, isAmbiguous ? null : mood]].slice(-MAX_TURNS));
  };
  // 畫面上哪幾列是記過的結尾
  const turnsOnScreen = ({ lines, turns }) => keysOf(lines).flatMap((key, row) => (key && turns.get(key) ? [{ row, mood: turns.get(key) }] : []));

  const calc = { COLORS, SPRITES, KEY_LENGTH, MAX_TURNS, turnEndRow, turnEndKey, rememberTurn, turnsOnScreen };
  if (typeof module === 'object' && module.exports) module.exports = calc;
  else window.__paAvatarMoodCalc = calc;
})();
