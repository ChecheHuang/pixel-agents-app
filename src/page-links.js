// 終端機裡的頁面路徑可以點：Claude 用 answer-me-with-html 產生頁面後，回覆最後會印出頁面的完整路徑，
// 點一下就在右上檢視開啟（見 git.js 的 openPage、page-view.js），不用自己去資料夾找。
// 做法：對每個 xterm 註冊一個 link provider，用正規表示式在每一行找 .../answer-me-with-html/pages/xxx.html。
// 另外 http／https 網址（例如 dev server 印的 http://localhost:5173/）按住 Ctrl 點，開在工坊的內建瀏覽器（share-panel.js 的 openInBrowser）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  // 路徑可能前面有磁碟代號（C:）、用 \ 或 /；後面接 markdown 連結或引號時要停下來。
  // 磁碟代號前面不能是字母，不然 file:///C:/… 會把 file: 的最後一個字母 e: 當成磁碟代號
  const PAGE_PATH = /(?<![A-Za-z])(?:[A-Za-z]:)?[\\/][^\s"'<>|()[\]]*?answer-me-with-html[\\/]pages[\\/][^\s"'<>|()[\]]+?\.html/g;
  const SCAN_MS = 1000;
  // 網址：遇到空白、引號、角括號或非 ASCII 字（例如 Vite 下一行開頭的 ➜、中文）停下；結尾的標點（句號、逗號、右括號…）不算網址的一部分
  const WEB_URL = /https?:\/\/[^\s"'<>`\u0080-\uffff]+/g;
  const URL_TRAILING = /[.,;:!?)\]}'"。，、；：！？）」』]+$/;

  // 一般檔案的完整路徑（Claude 回覆最後列的那種）：按住 Ctrl 點，開在「📁 檔案」面板（git.js 的 openInFiles）。
  // 要有副檔名、可以帶 :行號；遇到空白、引號、括號、冒號或中文標點停下（路徑有空白的認不到）
  const PATH_CHAR = String.raw`[^\s"'<>|()[\]\x60*:，。、；：！？（）「」『』]`;
  const FILE_PATH = new RegExp(
    String.raw`(?:(?<![A-Za-z0-9])[A-Za-z]:[\\/]|(?<![\w/.~-])(?:~|\/Users|\/home)\/)${PATH_CHAR}*?\.[A-Za-z0-9]{1,10}(?::\d+){0,2}(?!${PATH_CHAR})`,
    'g',
  );
  const LINE_SUFFIX = /(?::\d+){1,2}$/;

  // Claude 有時把路徑寫成 file:///C:/… 或 file:///Users/…：比對到的開頭會多出斜線，換成正常的路徑
  const normalizePath = (text) => (/^\/+[A-Za-z]:/.test(text) ? text.replace(/^\/+/, '') : text.replace(/^\/{2,}/, '/'));

  const app = () => window.__pixelAgentsApp;
  const registered = new WeakSet();

  // 這一列的文字（右邊空白切掉）
  const rowText = ({ buffer, row }) => buffer.getLine(row)?.translateToString(true) ?? '';

  // 下一列是不是上一列的接續：終端機自己的換行（isWrapped），或是 Claude 的畫面自己在固定位置斷行（沒有 isWrapped 標記）。
  // 後者只在「上一列已經寫到將近右邊緣、結尾是還沒寫完的路徑（有 / 或 ）、下一列開頭只縮排幾格就是路徑字元」時才算，免得把一般的句子接在一起
  const PATH_TAIL = /[^\s"'<>|()[\]]*[\\/][^\s"'<>|()[\]]*$/;
  const PATH_HEAD = /^ {0,4}[^\s"'<>|()[\]]+/;
  const HARD_WRAP_MIN_FILL = 0.6;
  const isContinuation = ({ terminal, row }) => {
    const buffer = terminal.buffer.active;
    if (buffer.getLine(row)?.isWrapped) return true;
    if (row === 0) return false;
    const previous = rowText({ buffer, row: row - 1 });
    return previous.length >= terminal.cols * HARD_WRAP_MIN_FILL && PATH_TAIL.test(previous) && PATH_HEAD.test(rowText({ buffer, row }));
  };

  // 這一行所屬的整段文字（一個長路徑會被切成好幾列，要接起來才找得到）。
  // 逐格讀，全形字（中文）佔兩格但只有一個字元，所以另外記下每個字元在哪一格；回傳 { text, cells: [{ x, y }, …] }（x、y 從 1 開始）。
  // 接續的列開頭的縮排空白不放進文字，路徑才會連得起來
  const logicalLineAt = ({ terminal, y }) => {
    const buffer = terminal.buffer.active;
    const first = (() => {
      let row = y - 1;
      while (row > 0 && isContinuation({ terminal, row })) row -= 1;
      return row;
    })();
    const text = [];
    const cells = [];
    for (let row = first; ; row += 1) {
      const line = buffer.getLine(row);
      if (!line || (row > first && !isContinuation({ terminal, row }))) break;
      // Claude 自己斷行的接續列：上一列後面補滿到右邊緣的空白格要拿掉，路徑才接得起來（終端機自己換行的列不用動）
      if (row > first && !line.isWrapped) {
        while (text.at(-1) === ' ') {
          text.pop();
          cells.pop();
        }
      }
      let isIndent = row > first;
      for (let x = 0; x < terminal.cols; x += 1) {
        const cell = line.getCell(x);
        if (!cell || cell.getWidth() === 0) continue;
        const chars = cell.getChars() || ' ';
        if (isIndent && chars === ' ') continue;
        isIndent = false;
        // 比對用的索引是 UTF-16 單位，所以一個字元有幾個單位就記幾筆位置
        for (let unit = 0; unit < chars.length; unit += 1) {
          text.push(chars[unit]);
          cells.push({ x: x + 1, y: row + 1 });
        }
      }
    }
    return { text: text.join(''), cells };
  };

  // 一段文字裡比對到的東西 → 這一行（y）碰得到的範圍；路徑、網址換行時範圍跨好幾列
  const spansOf = ({ text, cells, y, found }) =>
    found
      .map(({ index, value }) => ({ value, start: cells[index], end: cells[index + value.length - 1] }))
      .filter(({ start, end }) => start && end && start.y <= y && y <= end.y);

  const urlsIn = (text) =>
    [...text.matchAll(WEB_URL)].map((match) => ({ index: match.index, value: match[0].replace(URL_TRAILING, '') })).filter(({ value }) => value.length > 'http://'.length);

  // 網址只在按住 Ctrl（Mac 是 ⌘）時才打開，平常點一下是選字、不會誤開
  const openUrl = (event, url) => {
    if (!(event.ctrlKey || event.metaKey)) return;
    window.__paShare?.openInBrowser?.(url).catch((error) => console.error('內建瀏覽器開不了網址', url, error));
  };

  // 圖片路徑（agent 回報的截圖等）直接放大預覽：截圖存在小程式資料夾、不在專案裡，檔案面板看不到
  const IMAGE_FILE = /\.(?:png|jpe?g|gif|webp|bmp)$/i;
  // 開在圖片面板（image-gallery.js）。終端機最近出現過的圖片路徑一起放進同一批，面板裡用 ← → 就能看下一張；
  // 只在點的當下掃一次，不常駐
  const imagePathsIn = (terminal) => {
    const buffer = terminal.buffer.active;
    const last = buffer.length - 1;
    const found = [];
    for (let row = Math.max(0, last - SCAN_LINES); row <= last; row += 1) {
      if (isContinuation({ terminal, row })) continue;
      const { text } = logicalLineAt({ terminal, y: row + 1 });
      [...text.matchAll(FILE_PATH)].map((match) => match[0].replace(LINE_SUFFIX, '')).filter((path) => IMAGE_FILE.test(path)).forEach((path) => found.push(normalizePath(path)));
    }
    return [...new Set(found)];
  };
  const previewImage = ({ terminal, path }) => {
    const paths = imagePathsIn(terminal);
    const items = (paths.includes(path) ? paths : [...paths, path]).map((entry) => ({ path: entry }));
    window.__paGallery?.show({ items, index: items.findIndex((item) => item.path === path) });
  };

  // 檔案路徑跟網址一樣，按住 Ctrl（Mac 是 ⌘）才打開
  const openFile = ({ event, terminal, path }) => {
    if (!(event.ctrlKey || event.metaKey)) return;
    if (IMAGE_FILE.test(path)) return void previewImage({ terminal, path });
    app().openInFiles?.(path);
  };

  const linksOf = ({ terminal, y }) => {
    const { text, cells } = logicalLineAt({ terminal, y });
    const pages = spansOf({ text, cells, y, found: [...text.matchAll(PAGE_PATH)].map((match) => ({ index: match.index, value: match[0] })) }).map(({ value, start, end }) => ({
      range: { start, end },
      text: value,
      activate: () => app().openPage?.(normalizePath(value)),
    }));
    // file:/// 開頭的頁面路徑已經是頁面連結，網址那邊不再重複
    const urls = spansOf({ text, cells, y, found: urlsIn(text) }).map(({ value, start, end }) => ({
      range: { start, end },
      text: value,
      activate: (event) => openUrl(event, value),
    }));
    // 一般檔案路徑；頁面路徑已經有自己的連結，不重複
    const files = spansOf({ text, cells, y, found: [...text.matchAll(FILE_PATH)].map((match) => ({ index: match.index, value: match[0] })) })
      .filter(({ value }) => !value.match(PAGE_PATH))
      .map(({ value, start, end }) => ({
        range: { start, end },
        text: value,
        activate: (event) => openFile({ event, terminal, path: normalizePath(value.replace(LINE_SUFFIX, '')) }),
      }));
    return [...pages, ...urls, ...files];
  };

  // 掃整個終端機緩衝區（最近 SCAN_LINES 行）裡出現過的頁面路徑，依出現順序、去重；頁面面板靠它發現 Claude 剛產生的頁面
  const SCAN_LINES = 400;
  const pathsIn = (terminal) => {
    const buffer = terminal.buffer.active;
    const last = buffer.length - 1;
    const found = [];
    for (let row = Math.max(0, last - SCAN_LINES); row <= last; row += 1) {
      // 接續的列由前一列的整段文字一起處理，不重複掃
      if (isContinuation({ terminal, row })) continue;
      const { text } = logicalLineAt({ terminal, y: row + 1 });
      [...text.matchAll(PAGE_PATH)].forEach((match) => found.push(normalizePath(match[0])));
    }
    return [...new Set(found)];
  };
  window.__paPageLinks = { pathsIn, logicalLineAt, isContinuation };

  // Claude 的終端機原本就有一個網址連結（pixel-agents 自己註冊，點一下就用 window.open 開，在這個 app 裡沒有作用）。
  // xterm 遇到重疊的連結時用先註冊的那個，所以把這裡的排到最前面，網址才會照 Ctrl+點 開在內建瀏覽器
  const putFirst = ({ terminal, provider }) => {
    const providers = terminal._core?._linkProviderService?.linkProviders;
    if (!Array.isArray(providers)) return;
    const at = providers.indexOf(provider);
    if (at > 0) providers.unshift(...providers.splice(at, 1));
  };

  const register = (xtermEl) => {
    // shell-panel.js 的終端機不是 React 元件，實例掛在它的容器上
    const terminal = app().terminalOf?.(xtermEl) ?? xtermEl.closest('.pa-shell-host')?.__paTerminal;
    if (!terminal || registered.has(terminal)) return;
    registered.add(terminal);
    const provider = { provideLinks: (y, callback) => callback(linksOf({ terminal, y })) };
    terminal.registerLinkProvider(provider);
    putFirst({ terminal, provider });
  };

  const start = () => window.__paEvery(() => document.querySelectorAll('.xterm').forEach(register), SCAN_MS);

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
