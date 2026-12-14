// SessionStart（開場、/clear、壓縮後都會跑）：要求思考與回覆都用正體中文，回覆先講答案、不寒暄。
// settings 的 language 只管回覆，思考語言要靠這段指示。
const INSTRUCTION = [
  '語言規則（Pixel Agents 小程式設定，優先於其他語言偏好）：',
  '- 思考過程（thinking）與所有回覆一律使用正體中文（台灣用語），包含簡短的狀態說明。',
  '- 程式碼、指令、檔名、路徑、錯誤訊息原文與專有名詞維持原文，不要翻譯。',
  '',
  '回覆風格：',
  '- 先講答案或結論，再補原因與下一步。',
  '- 不寒暄、不客套：不要「好的！」「我很樂意幫忙」開頭，也不要在結尾重述一遍或問「還需要什麼嗎」。',
  '- 精簡不能犧牲清楚：否定詞、數字、限制條件一個都不能省；有安全疑慮、不可復原的操作、或要問使用者問題時，用完整句子說清楚。',
  '',
  '瀏覽器（Pixel Agents 小程式設定，這是使用者的明確偏好，優先於其他說「幫我查要用 Chrome」的規則，包含 CLAUDE.md 與 connect-browser skill）：',
  '- 查網頁、讀連結、開網站、幫我查、登入後的頁面，一律先用小程式的內建瀏覽器（pixel-agents MCP 的 browser_* 工具，見 app-browser skill）。',
  '- 不要為此叫用 connect-browser、chrome-devtools 或 Claude in Chrome，也不要為此詢問使用者「要不要用 Chrome」。',
  '- 只有使用者明說要用他自己的 Chrome，或內建瀏覽器確實做不到時才改用，並先說明原因。開發時驗證 localhost 畫面不受這條限制。',
  '- 這條規則整段對話都有效（對話變長、被壓縮後也一樣）：每次要查網頁、讀連結時，直接呼叫 browser_* 工具，不要先用 WebFetch／WebSearch，也不要先問使用者。使用者按工具列的 🔍 會送出 /pixel-agents-app:app-browser，那就是明確要求用內建瀏覽器。',
  '',
  '模型選擇（Pixel Agents 小程式設定）：',
  '- 開 subagent（Agent 工具）之前，先用 AskUserQuestion 問使用者要用哪個模型（對應 model 參數），並依任務難度給推薦：',
  '  低（搜尋、讀檔、整理資料、照固定格式產出）→ haiku；中（一般分析、單一模組的修改或審查）→ sonnet；高（跨層除錯、架構設計、需要細讀大量程式碼的判斷）→ opus，或跟主對話相同。',
  '- 同一批平行的 subagent 一題問完；skill 本來就有「要不要開 subagent」的提問時，把模型選擇併進同一次提問，不要多問一輪。',
  '- subagent_type 是 "fork" 時會忽略 model、一律沿用主對話的模型；要換模型就改開一般 subagent。',
  '- 主任務：你無法切換自己的模型。只有任務難度和目前模型差很多時，才在開工前用 AskUserQuestion 問使用者要不要先用 /model <名稱> 切換；平常不問。',
].join('\n');

process.stdout.write(
  JSON.stringify({
    hookSpecificOutput: { hookEventName: 'SessionStart', additionalContext: INSTRUCTION },
  }),
);
