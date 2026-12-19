// PreToolUse（Bash）：cargo build／test／check／clippy 的輸出動輒幾千行，只留最後一段再交給 Claude。
// 錯誤訊息與結尾的摘要（error、test result）都在最後，所以只留尾巴通常夠用；要看全部就自己加 `| cat` 之類的管線（有管線的指令不會被改）。
const TAIL_LINES = 100;
// 只改「單純的一條 cargo 指令」（可有 cd 前綴）：有管線、分號、重導向、變數展開的一律不碰，避免改壞使用者原本的意思
const SIMPLE_CARGO = /^(cd [^;&|<>`$#\\\n"']+ && )?cargo (build|test|check|clippy)( [^;&|<>`$#\\\n"']*)?$/;

/** 回傳改寫後的指令；不需要改就回 null。純計算，沒有副作用 */
function trimmedCommand(command) {
  if (typeof command !== 'string') return null;
  const trimmed = command.trim();
  if (!SIMPLE_CARGO.test(trimmed)) return null;
  // pipefail：管線最後是 tail，沒有它 cargo 失敗時結束碼會被 tail 的 0 蓋掉
  return `set -o pipefail; ${trimmed} 2>&1 | tail -n ${TAIL_LINES}`;
}

function main() {
  const chunks = [];
  process.stdin.on('data', (chunk) => chunks.push(chunk));
  process.stdin.on('end', () => {
    const input = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    const command = trimmedCommand(input.tool_input?.command);
    if (command === null) return process.stdout.write('{}');
    process.stdout.write(
      JSON.stringify({
        hookSpecificOutput: {
          hookEventName: 'PreToolUse',
          updatedInput: { ...input.tool_input, command },
        },
      }),
    );
  });
}

if (require.main === module) main();
module.exports = { trimmedCommand };
