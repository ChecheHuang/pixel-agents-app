import type { ToolActivity } from './types.js';

/** What one agent is doing, as the office knows it. */
export interface AgentActivityInputs {
  tools: readonly ToolActivity[];
  bubbleType: 'permission' | 'waiting' | null;
  /** The turn is still going, whether or not a tool is running. */
  isActive: boolean;
}

/** 問使用者問題的工具（狀態文字，見 server 的 format_tool_status）→ 標籤上寫什麼 */
const QUESTION_LABELS: Readonly<Record<string, string>> = {
  等你回答: '等你回答',
  '使用 ExitPlanMode': '等你核准計畫',
};
const PERMISSION_LABEL = '等待核准';
const THINKING_LABEL = '思考中';
const IDLE_LABEL = '閒置';

/**
 * 在等使用者什麼。規則跟 `src/agent-status.js` 的 `statusOf` 一樣（頭上的泡泡、手機頁用那一份），兩邊要一起改：
 * 問問題時也會有權限通知，所以問題優先；工具都結束了還掛著的權限泡泡是過期的，不算。
 */
export function waitingKindOf({
  tools,
  bubbleType,
}: Pick<AgentActivityInputs, 'tools' | 'bubbleType'>): 'question' | 'permission' | null {
  const unfinished = tools.filter((tool) => !tool.done);
  if (unfinished.some((tool) => tool.status in QUESTION_LABELS)) return 'question';
  if (unfinished.some((tool) => tool.permissionWait)) return 'permission';
  const isStaleBubble = tools.length > 0 && unfinished.length === 0;
  return bubbleType === 'permission' && !isStaleBubble ? 'permission' : null;
}

const MS_PER_SEC = 1000;

/** 「等額度重置 15:45」；不是今天就帶日期。跟 `src/agent-status.js` 沒有共用：那邊只顯示狀態，不顯示時間。 */
export function usageLimitText({ resetsAt, now }: { resetsAt?: number; now: Date }): string {
  if (resetsAt === undefined) return '等額度重置';
  const at = new Date(resetsAt * MS_PER_SEC);
  const time = `${String(at.getHours()).padStart(2, '0')}:${String(at.getMinutes()).padStart(2, '0')}`;
  const isToday = at.toDateString() === now.toDateString();
  return `等額度重置 ${isToday ? '' : `${at.getMonth() + 1}/${at.getDate()} `}${time}`;
}

/** The label over an agent's head. */
export function activityTextOf({ tools, bubbleType, isActive }: AgentActivityInputs): string {
  const latestFirst = [...tools].reverse();
  const waiting = waitingKindOf({ tools, bubbleType });
  if (waiting === 'permission') return PERMISSION_LABEL;
  if (waiting === 'question') {
    const asking = latestFirst.find((tool) => !tool.done && tool.status in QUESTION_LABELS);
    return asking ? QUESTION_LABELS[asking.status] : THINKING_LABEL;
  }
  const running = latestFirst.find((tool) => !tool.done);
  if (running) return running.status;
  if (!isActive) return IDLE_LABEL;
  // 兩個工具之間沿用上一個工具的文字，標籤才不會一直閃；回答過的問題除外，留著會像還在等
  const last = latestFirst[0];
  return last && !(last.status in QUESTION_LABELS) ? last.status : THINKING_LABEL;
}
