/** 辦公室小窗上每個角色要寫什麼（畫在 OfficeWindowLabels.tsx）。 */
import { isExternalAgent } from '../cardBadges.js';
import { officeTag } from '../displayNames.js';
import type { useDisplayNames } from '../hooks/useDisplayNames.js';
import { activityTextOf, waitingKindOf } from '../office/agentActivity.js';
import type { OfficeState } from '../office/engine/officeState.js';
import type { ToolActivity } from '../office/types.js';

export interface WindowLabel {
  id: number;
  x: number;
  y: number;
  tag: string | null;
  isExternal: boolean;
  /** 'question' 在等回答、'permission' 在等核准、'done' 做完了還沒看（一直掛著） */
  bubble: 'question' | 'permission' | 'done' | null;
  activity: string | null;
}

/** 名字按得到的那些角色各要寫什麼；x、y 是佔畫面的百分比。 */
export function labelsOf({
  office,
  area,
  names,
  agentTools,
  terminalAgentIds,
  hoveredId,
  isUnseenDone,
}: {
  office: OfficeState;
  area: { left: number; top: number; width: number; height: number };
  names: ReturnType<typeof useDisplayNames>;
  agentTools: Record<number, ToolActivity[]>;
  terminalAgentIds: readonly number[] | null;
  hoveredId: number | null;
  isUnseenDone: (agentId: number) => boolean;
}): WindowLabel[] {
  return office
    .getCharacters()
    .filter((ch) => !ch.isSubagent)
    .map((ch) => {
      const isExternal = isExternalAgent({ agentId: ch.id, terminalAgentIds });
      const isLooked = ch.id === hoveredId || ch.id === office.selectedAgentId;
      return {
        id: ch.id,
        x: Math.round(((ch.x - area.left) / area.width) * 1000) / 10,
        y: Math.round(((ch.y - area.top) / area.height) * 1000) / 10,
        tag: officeTag({ names: names.agents[ch.id], isExternal }),
        isExternal,
        // 等使用者的兩種優先（跟主畫面同一套規則）
        bubble:
          waitingKindOf({ tools: agentTools[ch.id] ?? [], bubbleType: ch.bubbleType }) ??
          (isUnseenDone(ch.id) ? 'done' : null),
        activity: isLooked
          ? activityTextOf({
              tools: agentTools[ch.id] ?? [],
              bubbleType: ch.bubbleType,
              isActive: ch.isActive,
            })
          : null,
      };
    });
}
