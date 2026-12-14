# chrome-devtools MCP — autoConnect 附掛使用者的 Chrome

- [設定](#設定)
- [接不上時](#接不上時)
- [分頁與 storage](#分頁與-storage)
- [工具速查](#工具速查)
- [常見坑](#常見坑)

## 設定

Pixel Agents 小程式的 plugin 已經帶了 chrome-devtools MCP，參數是：

```json
["chrome-devtools-mcp@1.16.0", "--autoConnect"]
```

`--autoConnect` 直連使用者正在跑的 Chrome（需 144 以上），沿用登入狀態，不會另開瀏覽器。

## 接不上時

1. 使用者的 Chrome 要開著。
2. Chrome 裡打開 `chrome://inspect/#remote-debugging`，開啟遠端除錯。
3. `/mcp` 重連。

不要叫使用者用 `--remote-debugging-port` 重開 Chrome，也不要自己啟動瀏覽器。

## 分頁與 storage

- 只開一個測試分頁：`new_page(url, background: true)`，之後 `navigate_page` 重複用；操作都帶 `pageId`，不 `select_page`。
- 收工 `close_page` 關掉自己開的分頁，不碰使用者的其他分頁。
- 改 storage 的測試用獨立 context：`new_page(url, isolatedContext: "verify")`（同名 context 共用 storage，不同名完全隔離）。
- 不得不在使用者 context 改 storage 時，先備份再還原：

```js
// 讀
() => JSON.stringify(Object.fromEntries(Object.entries(localStorage)))
// 還原
(dump) => { localStorage.clear(); Object.entries(JSON.parse(dump)).forEach(([k,v]) => localStorage.setItem(k,v)) }
```

## 工具速查

先用 `ToolSearch("select:...")` 載 schema 才能呼叫。

| 工具 | 用途 |
|---|---|
| `list_pages` | 看有哪些分頁、取 `pageId` |
| `new_page` / `navigate_page` / `close_page` | 開（background）、導航（含 reload）、關 |
| `take_screenshot` | `fullPage` 拍整頁，`uid` 拍單一元素 |
| `take_snapshot` | 帶 uid 的結構化頁面內容，click／fill 的前置 |
| `evaluate_script` | 跑 JS，讀寫 storage、量測樣式 |
| `click` / `fill` / `hover` / `press_key` | 互動，需要 snapshot 的 uid |
| `list_console_messages` | 讀 console；只收接上之後的訊息 |
| `emulate` | 裝置模擬，測 RWD（取代 `resize_page`） |

## 常見坑

**`resize_page` 會動使用者的真實視窗**：不要用。RWD 用 `emulate`；真的要固定尺寸先問使用者。

**看到空白頁先懷疑路由**：HashRouter 缺 `#` 就是空白，不要立刻歸因成 CSS 壞了。

**`evaluate_script` 的回傳值必須 JSON-serializable**：回傳 DOM 元素的屬性，不要回傳元素本身。

**改完 localStorage 要 reload 才生效**：初始化時讀 storage 的套件，光改 storage 畫面不會變。

**動畫要等**：用 `wait_for` 等特定文字出現，或 `evaluate_script` 檢查狀態，不要盲目截。
