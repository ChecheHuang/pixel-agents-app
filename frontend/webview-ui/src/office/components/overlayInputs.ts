import { BUBBLE_FADE_DURATION_SEC } from '../../constants.js';
import type { Character } from '../types.js';

/**
 * ToolOverlay 每一格從 React 以外讀的東西（角色的位置與狀態、鏡頭、容器大小），攤平成一列值。
 * 跟上一格逐一相同就代表畫出來的標籤、泡泡完全一樣，那一格不必重新 render。
 *
 * ToolOverlay 的 render 多讀了角色或辦公室的哪個欄位，這裡要跟著加，不然那個欄位變了畫面不會跟上。
 */
export function overlayInputs({
  characters,
  selectedAgentId,
  hoveredAgentId,
  layout,
  container,
  pan,
  dpr,
}: {
  characters: Iterable<Character>;
  selectedAgentId: number | null;
  hoveredAgentId: number | null;
  layout: { cols: number; rows: number };
  container: { width: number; height: number };
  pan: { x: number; y: number };
  dpr: number;
}): unknown[] {
  const inputs: unknown[] = [
    selectedAgentId,
    hoveredAgentId,
    layout.cols,
    layout.rows,
    container.width,
    container.height,
    pan.x,
    pan.y,
    dpr,
  ];
  for (const ch of characters) {
    // 泡泡只有在淡出的那一小段，透明度才跟著計時器變。
    const isFading = ch.bubbleType === 'waiting' && ch.bubbleTimer < BUBBLE_FADE_DURATION_SEC;
    inputs.push(
      ch.id,
      ch.x,
      ch.y,
      ch.state,
      ch.isSubagent,
      ch.isActive,
      ch.bubbleType,
      ch.waitingAwaitingInput,
      ch.usageLimit,
      isFading ? ch.bubbleTimer : null,
      ch.isTeamLead,
      ch.agentName,
      ch.directoryName,
      ch.contextReported,
      ch.contextTokens,
      ch.maxContextTokens,
    );
  }
  return inputs;
}

export function sameInputs(a: readonly unknown[], b: readonly unknown[]): boolean {
  return a.length === b.length && a.every((value, i) => value === b[i]);
}
