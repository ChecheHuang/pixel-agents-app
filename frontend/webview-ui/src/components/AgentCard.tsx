import { useLayoutEffect, useRef, useState } from 'react';

import type { CardBadge } from '../cardBadges.js';
import {
  CARD_BADGES_GAP_PX,
  CARD_CONTEXT_BAR_HEIGHT_PX,
  CARD_LABEL_FOLDER_HEIGHT_PX,
  CARD_LABEL_GAP_PX,
  CARD_LABEL_NAME_HEIGHT_PX,
  CARD_MUGSHOT_CROP_TOP_ROW,
} from '../constants.js';
import type { CardLabel } from '../displayNames.js';
import { cardTooltip } from '../displayNames.js';
import { ContextBar } from '../office/ContextBar.js';
import {
  agentContextReading,
  contextLeft,
  contextTooltip,
  useAgentContextUsed,
} from '../office/contextGauge.js';
import { isWorkshop } from '../workshopHost.js';
import type { CardVariant, CloseMode } from './cardBar.js';
import { CharacterMugShot } from './CharacterMugShot.js';
import { STATUS_DOT } from './statusDot.js';
import { TypingHands } from './TypingHands.js';
import { Button } from './ui/Button.js';
import { PixelIcon } from './ui/PixelIcon.js';
import { CARD_MOOD_ICON, useCardMood } from './useCardMood.js';

/** How a given agent's character looks, for the tab mug shot. */
export interface AgentAppearance {
  palette: number;
  repeat: number;
}

/** Agent activity reflected by the tab's status dot. */
export type AgentActivity = 'idle' | 'working' | 'attention';

/** Activity plus the drawer-owned "connection broken" state. */
export type TabStatus = AgentActivity | 'disconnected';

const CARD_VARIANT: Record<CardVariant, string> = {
  default: 'bg-btn-bg border-transparent hover:bg-btn-hover',
  focused: 'bg-active-bg border-transparent',
  active: 'bg-active-bg border-accent',
};

// `hover` fades with opacity rather than visibility, so the × stays a
// hit target (a pointer over it hovers the card anyway).
const CLOSE_MODE: Record<CloseMode, string> = {
  shown: '',
  hover: 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100 transition-opacity',
  hidden: 'invisible',
};

/** Added to an external agent's tooltip: a press does not open a terminal here. */
const EXTERNAL_CARD_HINT = '\n在工坊外面開的 Claude：點一下會切到它所在的視窗';

interface AgentCardProps {
  agentId: number;
  variant: CardVariant;
  appearance: AgentAppearance;
  status: TabStatus | null;
  /** How the × shows. It is never removed (the card keeps its width so the
   *  bar doesn't reflow): `hover` (desktop) shows it while the card is
   *  hovered or the × has keyboard focus; `hidden` keeps it invisible — the
   *  phone shows it only on the active terminal tab, so a stray tap can't
   *  close an agent. */
  close?: CloseMode;
  /** The agent's name (and folder) shown under the card (desktop); none on the phone. */
  label?: CardLabel;
  /** Tags in the card's top-right corner (cardBadges.ts; desktop). */
  badges?: readonly CardBadge[];
  /** An agent running outside this app: dashed frame, faded mug shot, so it
   *  reads apart from the cards whose terminal opens here (desktop). */
  external?: boolean;
  onSelect: (agentId: number) => void;
  onClose: (agentId: number) => void;
}

/** One agent's card in the terminal sidebar — mug shot beside a
 *  close-button/status-dot column. The cards double as the terminal panel's
 *  tabs: clicking one selects that agent's pane. */
export function AgentCard({
  agentId,
  variant,
  appearance,
  status,
  close = 'shown',
  label,
  badges = [],
  external = false,
  onSelect,
  onClose,
}: AgentCardProps) {
  const contextUsed = useAgentContextUsed(agentId);
  const mood = useCardMood({ agentId, status });
  // Read while rendering: the card re-renders when its agent's share moves.
  const contextReading = contextUsed === null ? null : agentContextReading(agentId);
  const contextLine = contextReading ? `\n${contextTooltip(contextReading)}` : '';
  // The label hangs below the card (outside its border): the card keeps the
  // room for it, so the next card doesn't slide under it.
  const labelRoom = label
    ? CARD_LABEL_GAP_PX +
      CARD_LABEL_NAME_HEIGHT_PX +
      (label.folder ? CARD_LABEL_FOLDER_HEIGHT_PX : 0)
    : undefined;
  // The tags hang below the card too, above the name, on as many rows as
  // they need: how tall that is only the layout knows, so it is measured when
  // the tags change and the name and the next card move down by that much.
  const badgesRef = useRef<HTMLDivElement>(null);
  const [badgesHeight, setBadgesHeight] = useState(0);
  const badgesKey = badges.map((badge) => `${badge.tone}:${badge.text}`).join('|');
  useLayoutEffect(() => {
    setBadgesHeight(badgesRef.current?.offsetHeight ?? 0);
  }, [badgesKey]);
  const badgesRoom = badgesHeight > 0 ? badgesHeight + CARD_BADGES_GAP_PX : 0;
  const roomBelow = (labelRoom ?? 0) + badgesRoom;
  return (
    <div
      className={`group relative pointer-events-auto flex items-stretch gap-1 p-1 cursor-pointer border-2 shrink-0 ${CARD_VARIANT[variant]}${label ? ' agent-card-labelled' : ''}${external ? ' agent-card-external' : ''}`}
      onClick={() => onSelect(agentId)}
      title={`${label ? cardTooltip(label) : `Agent ${agentId}`}${contextLine}${external ? EXTERNAL_CARD_HINT : ''}`}
      // The host page finds an agent's card by it (badges, drag and drop).
      data-pa-agent-id={agentId}
      data-pa-mood={mood ?? undefined}
      style={roomBelow === 0 ? undefined : { marginBottom: roomBelow }}
    >
      <CharacterMugShot
        palette={appearance.palette}
        repeat={appearance.repeat}
        cropTop={CARD_MUGSHOT_CROP_TOP_ROW}
      />
      {mood && (
        <span className="pa-card-mood" aria-hidden="true">
          {CARD_MOOD_ICON[mood]}
        </span>
      )}
      {/* 放在大頭照後面：工坊的腳本把卡片裡第一個 canvas 當成大頭照。 */}
      {isWorkshop && variant === 'active' && <TypingHands agentId={agentId} />}
      {/* Close on top, status dot at the bottom, both centred over the
          same column beside the mug shot. */}
      <div className="flex flex-col items-center justify-between shrink-0">
        <Button
          variant="ghost"
          size="icon"
          onClick={(e) => {
            // Don't also select the tab we're about to remove.
            e.stopPropagation();
            onClose(agentId);
          }}
          title="關閉 agent"
          className={CLOSE_MODE[close]}
        >
          {/* The × is drawn a pixel left of its grid's centre: nudged right,
              its centre lines up with the status dot's. */}
          <PixelIcon name="close" className="translate-x-1" />
        </Button>
        {/* Lifted clear of the context bar along the card's foot; with no
            status it keeps its place, invisible. */}
        <span
          className={`flex shrink-0 ${status ? STATUS_DOT[status] : 'invisible'}`}
          style={{ marginBottom: CARD_CONTEXT_BAR_HEIGHT_PX + 3 }}
        >
          <PixelIcon name="dot" scale={1} />
        </span>
      </div>
      {/* The agent's context left, along the card's whole foot (the same
          gauge as over its character); none before its first turn. */}
      {contextUsed !== null && (
        <ContextBar
          used={contextUsed}
          height={CARD_CONTEXT_BAR_HEIGHT_PX}
          className="absolute left-0 right-0 bottom-0 pointer-events-none"
          title={`context 剩 ${Math.round(contextLeft(contextUsed) * 100)}%`}
          testId="card-context-bar"
        />
      )}
      {badges.length > 0 && (
        <div ref={badgesRef} className="agent-card-badges" data-testid="agent-card-badges">
          {badges.map((badge) => (
            <span
              key={`${badge.tone}:${badge.text}`}
              className={`agent-card-badge agent-card-badge-${badge.tone}`}
              title={badge.title}
              data-kind={badge.kind}
            >
              {badge.text}
            </span>
          ))}
        </div>
      )}
      {label && (
        <div
          className="agent-card-label"
          data-testid="agent-card-label"
          style={badgesRoom === 0 ? undefined : { top: `calc(100% + ${badgesRoom}px)` }}
        >
          <div className="agent-card-label-name">{label.name}</div>
          {label.folder && <div className="agent-card-label-folder">{label.folder}</div>}
        </div>
      )}
    </div>
  );
}
