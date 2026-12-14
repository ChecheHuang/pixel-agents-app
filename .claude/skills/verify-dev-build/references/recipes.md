# 各項驗收的做法

先用 `node scripts/mcp.js list_agents` 取得測試 agent 的 id（下面用 A、B 表示）。

## 目錄
- 信封與來源辨識
- read_agent_reply 與交接
- 自己送自己的防呆
- 卡片徽章與「做完了」對話框
- browser_* 的 select、開關
- LINE 遙控狀態

## 信封與來源辨識
`mcp.js send_to_agent '{"agentId":A,"text":"請只回覆這一句話，不要使用任何工具：ALPHA"}'` → `mcp.js wait_for_agent` → `read_agent_output`。
期望：終端機有 `【來自：「名字」(agent N)】` 標頭（沒取名的 agent 寫成 `agent N`），來源是**呼叫這支腳本的這個 session**。對不到 agent 時是 `【來自：Claude Desktop】`。

## read_agent_reply 與交接
- `mcp.js read_agent_reply '{"agentId":A}'`：期望只有一句乾淨回覆。回整個畫面＝沒拿到 sessionId，走了退路。
- `mcp.js handoff_agent '{"fromAgentId":A,"toAgentId":B,"note":"請用一句話複述交接成果，不要使用工具"}'`，再讀 B 的畫面：期望只有「【交接】以下是…最後的成果」＋成果＋「【交代】」，沒有狀態列、輸入框框線。
- 幫 A 取名測有名字的抬頭：`cdp.js eval "window.__paDesktop.nameAgent({ agentId: A, name: '前端' })"`。

## 自己送自己的防呆
`NOAUTO=1 node scripts/mcp.js send_to_agent '{"agentId":<這個 session 的 agent id>,"text":"x"}'` → 期望 `不能對自己送字`。這個 session 的 id 看信封標頭的 `agent N`。

## 卡片徽章與「做完了」對話框
- 交接或送字後：`cdp.js eval "JSON.stringify([...document.querySelectorAll('.pa-card-badges')].map(b => b.parentElement.dataset.paAgentId + ': ' + [...b.children].map(s => s.textContent).join(' | ')))"`，期望有 `←來源`、`→去向`（10 分鐘內）。`window.__paLinks.of(id)` 看原始資料。
- 「做完了」對話框只在「這次開程式後看過它跑、跑完時它不是正在看的那個 agent」才出現。要測：讓畫面停在 B，叫 A 做一輪，再查 `document.querySelectorAll('.pa-callout')`（`dataset.kind === 'done'`、`.pa-callout-act` 不是 hidden）。
- 點「🤝 交給…」：`cdp.js eval "document.querySelector('.pa-callout-act').click()"`，再查 `#pa-agent-menu` 的按鈕。Esc 關掉。
- 一定要 `cdp.js shot` 截圖用 Read 看：左邊卡片只有約 75px 寬，文字擠不擠要看圖。

## browser_* 的 select、開關
起測試頁伺服器：`node -e "require('http').createServer((q,s)=>{s.setHeader('content-type','text/html; charset=utf-8');s.end(require('fs').readFileSync('assets/test-page.html'))}).listen(8765,'127.0.0.1')"`（背景執行）。
`mcp.js browser_open '{"url":"http://127.0.0.1:8765/"}'` → `browser_read '{"mode":"elements"}'` 看編號。
- select：`browser_type` 用顯示文字、value、部分文字各一次；再給不存在的文字，期望錯誤並列出可選項、值沒被改。
- 開關：`browser_click` 點 `[switch]` 與藏起來的 checkbox；`browser_read` 看（開）／（關）；`browser_extract '{"selector":"body"}'` 結尾有「開關狀態」。
- 用 `browser_extract '{"selector":"#out"}'` 讀頁面自己記的狀態確認真的改到。

## LINE 遙控狀態
`cdp.js eval "(async () => JSON.stringify(await window.__TAURI_INTERNALS__.invoke('line_status')))()"`：看 `isRunning`、`webhookUrl`、`isWebhookActive`、`isBound`、`error`。開機自動恢復、webhook 狀態判斷都從這裡看。綁定碼防猜、通道誤建、開機重試靠單元測試，實機要真的收訊息或斷網才能驗。
