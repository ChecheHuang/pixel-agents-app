// 產生合成測試串流：每支專門壓一個高風險區（寬字在行尾、emoji、合併字元、改大小重排、替代畫面…）。
// 輸出到 ../streams/sNN-*.json。資料會切成隨機大小的區塊（固定種子），
// 故意讓 UTF-8 字元與跳脫序列被切在兩個區塊中間，測解析器的狀態延續。
//
// 用法：node gen-synthetic.mjs

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'streams');
fs.mkdirSync(OUT, { recursive: true });

const E = '\x1b';
const CSI = `${E}[`;
const OSC = `${E}]`;
const ST = `${E}\\`;
const BEL = '\x07';

/** 固定種子的亂數（mulberry32），讓每次產生的串流一樣 */
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** 串流建構器：write 累積文字、resize 插入改大小事件；輸出時把文字切成隨機大小的位元組區塊 */
function stream(name, cols, rows, seed = 1) {
  const events = [];
  let pending = '';
  const rand = rng(seed);
  const flush = () => {
    if (!pending) return;
    const bytes = Buffer.from(pending, 'utf8');
    pending = '';
    for (let i = 0; i < bytes.length; ) {
      const n = 1 + Math.floor(rand() * 300);
      events.push({ t: 'd', b64: bytes.subarray(i, i + n).toString('base64') });
      i += n;
    }
  };
  const api = {
    w(s) {
      pending += s;
      return api;
    },
    resize(c, r) {
      flush();
      events.push({ t: 'r', cols: c, rows: r });
      return api;
    },
    save() {
      flush();
      fs.writeFileSync(path.join(OUT, `${name}.json`), JSON.stringify({ name, cols, rows, events }));
      console.log(`${name}: ${events.length} events`);
    },
  };
  return api;
}

const CJK = '中文字測試終端機畫面還原寬字元換行處理繁體字';
const ascii = (n, seed = 0) =>
  Array.from({ length: n }, (_, i) => String.fromCharCode(97 + ((i + seed) % 26))).join('');

// ── s01：CJK 寬字剛好落在最後一欄（要被推到下一行） ──
{
  const s = stream('s01-cjk-line-end', 80, 24);
  for (let off = 0; off < 6; off++) {
    s.w(ascii(off + 1) + CJK + CJK + '\r\n'); // 奇數偏移時寬字會卡在第 80 欄
    s.w(`${CSI}44m` + ascii(off) + CJK.repeat(3) + `${CSI}0m\r\n`); // 有底色的寬字換行
  }
  s.w(CJK.repeat(2).slice(0, 40) + '\r\n'); // 剛好 80 欄
  s.w(CJK.repeat(2).slice(0, 40) + 'X\r\n'); // 80 欄＋1
  s.w('a' + CJK.slice(0, 39) + '尾'); // 停在第 80 欄之後（待換行）
  s.save();
}

// ── s02：emoji（ZWJ、變體選擇符、國旗、膚色、keycap、行尾 emoji） ──
{
  const s = stream('s02-emoji', 80, 24, 2);
  const lines = [
    'plain 😀 grin 🎉 party 🚀 rocket',
    'check ✅ cross ❌ warn ⚠️ info ℹ️ heart ❤️ star ⭐',
    'zwj family 👨‍👩‍👧‍👦 | couple 👩‍❤️‍👨 | technologist 🧑‍💻',
    'flags 🇹🇼 🇯🇵 🇺🇸 | skin 👍🏽 👋🏻 | keycap 1️⃣ #️⃣',
    'claude ⏺ Read(file) ⎿ done ✻ Thinking… ✳ ✶ ✢ · ✽',
    'text-vs-emoji ☺ ☺️ ✔ ✔️ ☑ ⌚ ⌛ ⏰',
  ];
  for (const l of lines) s.w(l + '\r\n');
  for (let off = 70; off < 80; off++) s.w(' '.repeat(off) + '😀👨‍👩‍👧z\r\n'); // emoji 在行尾
  s.w(`${CSI}31m` + '🔥'.repeat(45) + `${CSI}0m\r\n`); // 一整串 emoji 換行
  s.save();
}

// ── s03：合併字元 ──
{
  const s = stream('s03-combining', 80, 24, 3);
  s.w('e\u0301 a\u0308\u0304 o\u0302\u0323 | Tiếng Việt (NFD: Tie\u0302\u0301ng Vie\u0323\u0302t)\r\n');
  s.w('thai สวัสดีครับ | hindi नमस्ते दुनिया | arabic مرحبا\r\n');
  s.w('hangul jamo \u1100\u1161\u11A8\u1102\u1165\u11AB | precomposed 한국어\r\n');
  s.w('zwsp a\u200Bb zwj a\u200Db wj a\u2060b bom \uFEFF.\r\n');
  s.w('wide+combining 中\u0301文\u0308 | emoji+mark 😀\u0301\r\n');
  s.w(' '.repeat(79) + 'e\u0301\u0302next-line-start\r\n'); // 合併字元在行尾換行前
  s.w('x'.repeat(80) + '\u0301after-wrap\r\n'); // 待換行狀態收到合併字元
  s.w('\r\u0301 combining at col 0\r\n');
  s.save();
}

// ── s04：框線（Claude 輸入框）、DEC 線條字集、方塊與點字 ──
{
  const s = stream('s04-box-drawing', 80, 24, 4);
  const grey = `${CSI}38;2;136;136;136m`;
  s.w(grey + '╭' + '─'.repeat(78) + '╮' + `${CSI}0m\r\n`);
  s.w(grey + '│' + `${CSI}0m > 請輸入指令 type here` + ' '.repeat(54) + grey + '│' + `${CSI}0m\r\n`);
  s.w(grey + '╰' + '─'.repeat(78) + '╯' + `${CSI}0m\r\n`);
  s.w('┌──┬──┐ ╔══╦══╗ ┏━━┳━━┓\r\n│  │  │ ║  ║  ║ ┃  ┃  ┃\r\n└──┴──┘ ╚══╩══╝ ┗━━┻━━┛\r\n');
  s.w(`${E}(0lqqqk\r\nx   x\r\nmqqqj${E}(B back to ascii\r\n`);
  s.w(`${E})0${'\x0e'}lqk${'\x0f'} SO/SI G1\r\n`);
  s.w('blocks ▀▄█▌▐░▒▓ ▁▂▃▄▅▆▇█ braille ⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏\r\n');
  s.save();
}

// ── s05：長行自動換行之後改大小（重排） ──
{
  const s = stream('s05-wrap-resize', 80, 24, 5);
  for (let i = 0; i < 60; i++) {
    const body = i % 3 === 0 ? CJK.repeat(1 + (i % 7)) : ascii(100 + ((i * 37) % 200), i);
    s.w(`${CSI}3${i % 8}m${i}:${CSI}0m ${body}\r\n`);
  }
  s.resize(60, 20);
  for (let i = 0; i < 10; i++) s.w(`after-shrink ${i} ${ascii(90, i)} ${CJK}\r\n`);
  s.resize(120, 30);
  for (let i = 0; i < 5; i++) s.w(`after-grow ${i} ${CJK.repeat(3)}\r\n`);
  s.resize(70, 24);
  s.w('final ' + CJK.repeat(2) + ' no newline');
  s.save();
}

/** 替代畫面上畫一個全螢幕介面 */
function fullscreenApp(s, cols, rows) {
  s.w(`${CSI}?1049h${CSI}H${CSI}2J`);
  s.w(`${CSI}1;1H${CSI}44;97m` + ' TUI 標題列 Title'.padEnd(cols - 4, ' ') + `${CSI}0m`);
  for (let r = 2; r < rows; r++) {
    s.w(`${CSI}${r};1H${CSI}38;5;${(r * 13) % 256}m│ row ${r} 第${r}列 ${ascii(20, r)}${CSI}0m`);
  }
  s.w(`${CSI}${rows};1H${CSI}7m status: 正常 ✓ ${CSI}0m`);
  s.w(`${CSI}5;10H`); // 游標停在畫面中間
}

// ── s06：替代畫面進入後沒離開（全螢幕 TUI 進行中） ──
{
  const s = stream('s06-alt-screen-active', 80, 24, 6);
  for (let i = 0; i < 50; i++) s.w(`normal line ${i} 一般畫面\r\n`);
  s.w(`${CSI}?1000h${CSI}?1006h${CSI}?25l`);
  fullscreenApp(s, 80, 24);
  s.save();
}

// ── s07：替代畫面進入又離開 ──
{
  const s = stream('s07-alt-screen-leave', 80, 24, 7);
  for (let i = 0; i < 30; i++) s.w(`before ${i}\r\n`);
  s.w('prompt> ');
  fullscreenApp(s, 80, 24);
  s.w(`${CSI}?1049l`);
  s.w('back on the normal screen 回到主畫面\r\n');
  s.save();
}

// ── s08：捲動區（DECSTBM）、RI、IL／DL ──
{
  const s = stream('s08-scroll-region', 80, 24, 8);
  s.w(`${CSI}1;1H${CSI}7m header 固定標題 ${CSI}0m`);
  s.w(`${CSI}24;1H${CSI}7m footer 固定頁尾 ${CSI}0m`);
  s.w(`${CSI}3;20r${CSI}3;1H`);
  for (let i = 0; i < 60; i++) s.w(`scrolling ${i} ${CJK.slice(0, i % 10)}\r\n`);
  s.w(`${CSI}3;1H${E}M${E}M reverse-indexed`);
  s.w(`${CSI}10;1H${CSI}2L inserted-2${CSI}15;1H${CSI}1M`);
  s.w(`${CSI}12;5H`); // 捲動區保持設定、游標在區內
  s.save();
}

// ── s09：SGR 各種屬性、全彩、256 色、底線樣式、BCE ──
{
  const s = stream('s09-sgr', 80, 24, 9);
  const attrs = [
    [1, 'bold'], [2, 'dim'], [3, 'italic'], [4, 'underline'], [5, 'blink'], [7, 'inverse'],
    [8, 'invisible'], [9, 'strike'], [53, 'overline'], ['4:3', 'curly'], ['4:2', 'double'],
    ['58;2;255;0;0;4', 'ul-color'], ['1;3;4;9', 'combo'],
  ];
  for (const [n, name] of attrs) s.w(`${CSI}${n}m${name} 屬性${CSI}0m `);
  s.w('\r\n');
  for (let i = 0; i < 64; i++) s.w(`${CSI}48;2;${i * 4};${255 - i * 4};128m `);
  s.w(`${CSI}0m\r\n`);
  for (let i = 0; i < 256; i++) s.w(`${CSI}38;5;${i}m${i % 10}`);
  s.w(`${CSI}0m\r\n`);
  for (let i = 0; i < 16; i++) s.w(`${CSI}38;5;${i}m▇${CSI}${i < 8 ? 30 + i : 82 + i}m▇`);
  s.w(`${CSI}0m\r\n`);
  s.w(`${CSI}44m bce erase line${CSI}K${CSI}0m\r\n`);
  s.w(`left${CSI}42m${CSI}10X${CSI}0m right\r\n`);
  s.w(`${CSI}41m${CSI}2K${CSI}0m\r\n`); // 整行紅底
  s.w(`${CSI}38;2;255;128;0;1;3m屬性留著沒關 attrs left on`);
  s.save();
}

// ── s10：游標儲存／還原、隱藏、樣式、待換行 ──
{
  const s = stream('s10-cursor', 80, 24, 10);
  s.w('line one\r\n');
  s.w(`${CSI}5;5H${E}7saved-by-DECSC${CSI}10;10H${E}8 restored`);
  s.w(`${CSI}7;7H${CSI}s csi-s ${CSI}20;1H${CSI}u csi-u`);
  s.w(`${CSI}5 q`); // 閃爍直線游標
  s.w(`${CSI}12;30H${E}7`); // 留一個跟目前游標不同的儲存位置
  s.w(`${CSI}24;1H` + 'z'.repeat(80)); // 最後一行寫滿、停在待換行
  s.w(`${CSI}?25l`);
  s.save();
}

// ── s11：各種模式；同步輸出 ?2026 一段完整、最後一段沒結束 ──
{
  const s = stream('s11-modes', 80, 24, 11);
  s.w(`${CSI}?1h${E}=${CSI}?2004h${CSI}?1004h${CSI}?1002h${CSI}?1006h`);
  s.w(`${CSI}?7l` + 'no-wrap '.repeat(15) + `${CSI}?7h\r\n`);
  s.w(`insert here: ABC${CSI}3D${CSI}4hXYZ${CSI}4l\r\n`);
  for (let f = 0; f < 5; f++) s.w(`${CSI}?2026h${CSI}10;1H${CSI}2Kframe ${f} 畫面${CSI}?2026l`);
  s.w(`${CSI}?2026h${CSI}12;1H${CSI}2Kpartial frame 半個畫面`); // 同步區塊沒結束
  s.save();
}

// ── s12：OSC 8 超連結、標題、剪貼簿、cwd、通知、DCS ──
{
  const s = stream('s12-osc', 80, 24, 12);
  s.w(`${OSC}0;視窗標題 Title${BEL}${OSC}2;second title${ST}`);
  s.w(`see ${OSC}8;;https://example.com/a${ST}example link 連結${OSC}8;;${ST} done\r\n`);
  s.w(`${OSC}8;id=x;file:///C:/work/a.txt${BEL}C:\\work\\a.txt${OSC}8;;${BEL}\r\n`);
  s.w(`${OSC}52;c;aGVsbG8=${BEL}${OSC}7;file://host/C:/work${BEL}${OSC}9;notify${BEL}`);
  s.w(`${OSC}133;A${BEL}$ ${OSC}133;B${BEL}ls${OSC}133;C${BEL}\r\n`);
  s.w(`${E}P+q544e${ST}${E}_apc payload${ST}after dcs/apc\r\n`);
  s.save();
}

// ── s13：模擬 Claude Code（Ink）的畫法：上移＋清行重畫動態區、同步輸出、/clear、改大小 ──
{
  const s = stream('s13-claude-like', 100, 30, 13);
  const grey = `${CSI}38;2;153;153;153m`;
  const orange = `${CSI}38;2;215;119;87m`;
  const R = `${CSI}0m`;
  s.w(`${CSI}?2004h${CSI}?1004h${CSI}?25l`);
  const header = () => {
    s.w(`${orange}╭${'─'.repeat(50)}╮${R}\r\n`);
    s.w(`${orange}│${R} ✻ Welcome to Claude Code!${' '.repeat(23)}${orange}│${R}\r\n`);
    s.w(`${orange}╰${'─'.repeat(50)}╯${R}\r\n\r\n`);
  };
  header();
  let dynLines = 0;
  const drawDynamic = (cols, frame, typed) => {
    // Ink：把上一幀的行數往上擦掉再畫新的
    let out = `${CSI}?2026h`;
    for (let i = 0; i < dynLines; i++) out += `${CSI}2K${CSI}1A`;
    if (dynLines) out += `${CSI}2K${CSI}G`;
    const spin = '✢✳✶✻✽'[frame % 5];
    const lines = [
      `${orange}${spin} Thinking…${R} ${grey}(${frame}s · esc to interrupt)${R}`,
      '',
      `${grey}╭${'─'.repeat(cols - 2)}╮${R}`,
      `${grey}│${R} > ${typed}${' '.repeat(Math.max(0, cols - 5 - [...typed].reduce((n, ch) => n + (ch.charCodeAt(0) > 0x2e80 ? 2 : 1), 0)))}${grey}│${R}`,
      `${grey}╰${'─'.repeat(cols - 2)}╯${R}`,
      `  ${grey}⏵⏵ accept edits on (shift+tab to cycle)${R}`,
    ];
    out += lines.join('\r\n');
    dynLines = lines.length - 1;
    s.w(out + `${CSI}?2026l`);
  };
  let cols = 100;
  const typedText = '幫我把終端機還原改成 Rust 版本，注意寬字元';
  for (let f = 0; f < 120; f++) {
    if (f % 15 === 7) {
      // 有新的靜態輸出：擦掉動態區、印出訊息（會進捲動區），再畫動態區
      let out = `${CSI}?2026h`;
      for (let i = 0; i < dynLines; i++) out += `${CSI}2K${CSI}1A`;
      out += `${CSI}2K${CSI}G`;
      out += `⏺ Read(src/terminal/ptySessionManager.ts) 讀了 ${f} 行\r\n  ⎿  ${ascii(cols + 30, f)} 長行會自動換行\r\n\r\n`;
      s.w(out + `${CSI}?2026l`);
      dynLines = 0;
    }
    if (f === 60) {
      // /clear：清畫面＋清捲動區
      s.w(`${CSI}2J${CSI}3J${CSI}H`);
      dynLines = 0;
      header();
    }
    if (f === 90) {
      cols = 72;
      s.resize(72, 26);
      // Ink 在改大小後整個重畫（清畫面＋捲動區再畫）
      s.w(`${CSI}2J${CSI}3J${CSI}H`);
      dynLines = 0;
      header();
    }
    drawDynamic(cols, f, typedText.slice(0, Math.min(typedText.length, Math.floor(f / 4))));
  }
  s.save();
}

// ── s14：超過捲動區上限（5000 行） ──
{
  const s = stream('s14-scrollback-overflow', 80, 24, 14);
  for (let i = 0; i < 6000; i++) s.w(`${CSI}3${i % 8}m${String(i).padStart(5, '0')}${CSI}0m ${i % 50 === 0 ? CJK : ascii(40, i)}\r\n`);
  s.save();
}

// ── s15：Tab 停駐點、ICH／DCH／ECH、REP、DECALN、RIS ──
{
  const s = stream('s15-misc', 80, 24, 15);
  s.w('before RIS — should vanish\r\n');
  s.w(`${E}c`);
  s.w('a\tb\tc\td\r\n');
  s.w(`${CSI}3g${CSI}1;5H${E}H${CSI}1;13H${E}H${CSI}2;1H`);
  s.w('x\ty\tz\r\n'); // 自訂 tab 停駐點
  s.w(`ABCDEFGH${CSI}5D${CSI}2@${CSI}1P${CSI}2X\r\n`);
  s.w(`R${CSI}10b\r\n`);
  s.w(`${CSI}8;1H${E}#8`); // DECALN：整個畫面填 E
  s.w(`${CSI}9;1H${CSI}2Kafter decaln\r\n`);
  s.save();
}

// ── s16：寬度有爭議的字（ambiguous、私用區、CJK 擴充 B、U+303F、半形片假名） ──
{
  const s = stream('s16-ambiguous-width', 80, 24, 16);
  s.w('ambiguous … ① ± × ÷ § ¶ α β γ А Б В ─ │ ○ ● ◆ ★ ※\r\n');
  s.w('private-use nerd \uE0A0 \uF113 \uF07B \uE7A8\r\n');
  s.w('ext-B 𠀀𠀁𪚥 | U+303F 〿 | halfwidth ｶﾀｶﾅ | fullwidth ＡＢＣ１２３\r\n');
  s.w('mahjong 🀄 | watch ⌚ hourglass ⌛ | misc ☕ ♿ ⚡\r\n');
  for (let off = 74; off < 80; off++) s.w(' '.repeat(off) + '⌚𠀀☕z\r\n');
  s.save();
}

// ── s17：Ink 式重畫 ＋ emoji：同一行在不同字寬表下「有沒有換行」不一樣，
//         上移 N 行再清除時就會清到不同的行（字寬不一致時最典型的畫面殘影） ──
{
  const s = stream('s17-emoji-redraw', 80, 24, 17);
  s.w('static output line\r\n');
  let prev = 0;
  for (let f = 0; f < 40; f++) {
    let out = `${CSI}?2026h`;
    for (let i = 0; i < prev; i++) out += `${CSI}2K${CSI}1A`;
    if (prev) out += `${CSI}2K${CSI}G`;
    // 45 個 ✅：xterm.js（Unicode 6）是 45 格不換行；unicode-width 是 90 格、會換行
    const lines = [`⏺ 任務 ${f}`, '✅'.repeat(45), `🚀 進度 ${f}/40 ${'🔥'.repeat(f % 7)}`, '> 輸入框'];
    out += lines.join('\r\n');
    prev = lines.length - 1; // 程式以為自己畫了幾行（Claude 的 string-width 也把 emoji 當 2 格，這裡模擬「應用程式跟 xterm 想法不同」）
    s.w(out + `${CSI}?2026l`);
  }
  s.save();
}
