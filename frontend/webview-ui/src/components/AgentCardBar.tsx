import type { ReactNode } from 'react';
import { useEffect } from 'react';

import { cardBadges, isExternalAgent } from '../cardBadges.js';
import { TERMINAL_SIDEBAR_WIDTH_PX } from '../constants.js';
import { cardLabel } from '../displayNames.js';
import { useCardBadges } from '../hooks/useCardBadges.js';
import { useDisplayNames } from '../hooks/useDisplayNames.js';
import { isWorkshop } from '../workshopHost.js';
import type { AgentAppearance, TabStatus } from './AgentCard.js';
import { AgentCardList } from './AgentCardList.js';
import { WorkshopCardBarButtons } from './WorkshopButtons.js';

interface AgentCardBarProps {
  /** Agents to show, top to bottom (the shared card order). */
  agentIds: number[];
  /** The agent whose terminal pane is showing (standalone). Its card gets the
   *  accent border. */
  activeAgentId?: number | null;
  /** The agent whose character is selected in the office. Its card gets the
   *  active background; `activeAgentId` wins when both name the same agent. */
  focusedAgentId?: number | null;
  /** Agents whose terminal opens here; null where there are no terminals
   *  (VS Code). The others run outside this app and their cards say so. */
  terminalAgentIds: readonly number[] | null;
  getAppearance: (agentId: number) => AgentAppearance;
  statusFor: (agentId: number) => TabStatus | null;
  onSelect: (agentId: number) => void;
  onClose: (agentId: number) => void;
  /** Persist a dragged order; absent in a read-only office. */
  onReorder?: (order: number[]) => void;
  /** Drawn right below the cards (the terminal's hide ribbon). */
  trailing?: ReactNode;
}

/** On <html> while the card bar shows the workshop's "+" (read by shell-terminal.js's styles). */
const WORKSHOP_CARD_BUTTONS_ATTRIBUTE = 'data-pa-avatar-add';

/**
 * The column of agent cards along the office's right edge — the desktop
 * wrapping of AgentCardList, shared by both desktop hosts. The phone shows
 * the same cards, in the same order, as a row (MobileAgentBar).
 *
 * Transparent and borderless, drawn on top of the office space: the negative
 * margin exactly cancels the column's width, so it takes no layout room and
 * overlays the office's right edge as a flex sibling of the office region.
 * Pointer events pass through the empty parts so the office stays clickable
 * underneath; only the cards are interactive. Drag a card to reorder.
 *
 * In standalone the cards double as the terminal panel's tabs (the panel
 * opens to the bar's right). In VS Code a card click raises that agent's
 * editor terminal via focusAgent.
 */
export function AgentCardBar({
  agentIds,
  activeAgentId = null,
  focusedAgentId = null,
  terminalAgentIds,
  getAppearance,
  statusFor,
  onSelect,
  onClose,
  onReorder,
  trailing,
}: AgentCardBarProps) {
  const names = useDisplayNames();
  const hostBadges = useCardBadges();
  const isExternal = (agentId: number) => isExternalAgent({ agentId, terminalAgentIds });
  // In the workshop the bar is always there, cards or not: its "+" is where agents are launched
  // from, and the workshop's styles fold the bottom toolbar's launch buttons away, keyed on this
  // attribute.
  const hasWorkshopButtons = isWorkshop;
  useEffect(() => {
    if (!hasWorkshopButtons) return;
    document.documentElement.setAttribute(WORKSHOP_CARD_BUTTONS_ATTRIBUTE, '');
    return () => document.documentElement.removeAttribute(WORKSHOP_CARD_BUTTONS_ATTRIBUTE);
  }, [hasWorkshopButtons]);
  return (
    <AgentCardList
      agentIds={agentIds}
      emptyContent={hasWorkshopButtons ? 'trailing' : 'nothing'}
      axis="y"
      className="pa-col-cards relative z-30 h-full shrink-0 flex flex-col items-center gap-4 pt-4 overflow-y-auto pointer-events-none"
      style={{ width: TERMINAL_SIDEBAR_WIDTH_PX, marginLeft: -TERMINAL_SIDEBAR_WIDTH_PX }}
      onReorder={onReorder}
      activeAgentId={activeAgentId}
      focusedAgentId={focusedAgentId}
      getAppearance={getAppearance}
      statusFor={statusFor}
      labelFor={(agentId) => cardLabel({ agentId, names })}
      badgesFor={(agentId) =>
        cardBadges({ badges: hostBadges[agentId], isExternal: isExternal(agentId), names })
      }
      isExternal={isExternal}
      onSelect={onSelect}
      onClose={onClose}
      trailing={
        hasWorkshopButtons ? (
          <>
            {trailing}
            <WorkshopCardBarButtons />
          </>
        ) : (
          trailing
        )
      }
    />
  );
}
