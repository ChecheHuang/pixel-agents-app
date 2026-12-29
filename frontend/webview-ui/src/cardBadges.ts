/**
 * Card badges: the small tags in an agent card's top-right corner. What they
 * say comes from the host (the desktop shell knows an agent's pages, its
 * browser, what an outside agent runs in, who handed it work); which tags that
 * makes and how they read is decided here. Pure: the host's facts come in
 * through the extension API (`setCardBadges`), names from displayNames.ts.
 */

import type { NamesSnapshot } from './displayNames.js';

/** What a host knows about one agent's card. Every field is optional: absent = nothing to show. */
export interface AgentBadges {
  /** Pages the agent's session made that are not on show right now. */
  pages?: number;
  /** Image files the agent made this turn (the host shows them on a click). */
  images?: number;
  /** Whether the agent's browser tabs are being driven right now. */
  browserBusy?: boolean;
  /** For an agent running outside this app: what it runs in (`short` on the
   *  tag, `full` on hover). */
  host?: { short: string; full: string };
  /** Agents that handed this one work, newest last; null = from outside the
   *  app (e.g. Claude Desktop). */
  handedFrom?: ReadonlyArray<number | null>;
  /** Agents this one handed work to, newest last. */
  handedTo?: readonly number[];
  /** The agent it is in a linked conversation with. */
  linkedWith?: number;
}

/** agent id → what the host knows; each `setCardBadges` call replaces the last. */
export type CardBadgesByAgent = Readonly<Record<number, AgentBadges>>;

/** How a badge looks (index.css `.agent-card-badge-*`). */
export type BadgeTone = 'limit' | 'info' | 'busy' | 'link' | 'external';

/** One tag on the card. */
export interface CardBadge {
  text: string;
  title: string;
  tone: BadgeTone;
  /** Set on a tag the host acts on when clicked (it finds the tag by `data-kind`); the others
   *  let clicks through to the card. */
  kind?: 'images';
}

export const EMPTY_CARD_BADGES: CardBadgesByAgent = {};

/** The card is narrow: a linked agent's name is cut to this many characters. */
const LINK_NAME_CHARS = 4;
/** At most this many "←" and this many "→" tags each. */
const MAX_LINK_BADGES = 2;
/** Who `null` stands for in a hand-over: work sent from outside the app. */
const OUTSIDE_SENDER = 'Desktop';
const LINK_EXPIRY_HINT = '（接手的做完、或你點過它的卡片就消失，最久 10 分鐘）';
const EXTERNAL_HINT =
  '這個 agent 是在小程式外面開的（例如 VS Code、其他終端機），這裡進不去它的終端機';
const EXTERNAL_TAG = '外部';

/** An agent's own name or its conversation's title, or null when it has neither. */
function knownName({ agentId, names }: { agentId: number; names: NamesSnapshot }): string | null {
  return names.agents[agentId]?.name || names.titles[agentId] || null;
}

/** A linked agent's whole name, for hover text. */
function linkName({ agentId, names }: { agentId: number | null; names: NamesSnapshot }): string {
  if (agentId === null) return OUTSIDE_SENDER;
  return knownName({ agentId, names }) ?? `Agent ${agentId}`;
}

/** A linked agent on the tag: its name cut short, or `#N` for an unnamed one
 *  ("Agent 12" cut to four characters would no longer say which). */
function linkLabel({ agentId, names }: { agentId: number | null; names: NamesSnapshot }): string {
  if (agentId === null) return OUTSIDE_SENDER;
  const name = knownName({ agentId, names });
  return name === null ? `#${agentId}` : [...name].slice(0, LINK_NAME_CHARS).join('');
}

/** The tags on one agent's card, in display order: where it runs (outside
 *  agents), pages, browser in use, linked conversation, hand-overs. */
export function cardBadges({
  badges,
  isExternal,
  names,
  usageLimit = null,
}: {
  badges: AgentBadges | undefined;
  isExternal: boolean;
  names: NamesSnapshot;
  /** What to say about the usage limit that stopped it (usageLimitText); null = none did. */
  usageLimit?: string | null;
}): CardBadge[] {
  const facts = badges ?? {};
  const external: CardBadge[] = isExternal
    ? [
        {
          text: `🔒 ${facts.host?.short ?? EXTERNAL_TAG}`,
          title: facts.host?.full ?? EXTERNAL_HINT,
          tone: 'external',
        },
      ]
    : [];
  const pages: CardBadge[] =
    facts.pages && facts.pages > 0
      ? [
          {
            text: `📄${facts.pages}`,
            title: `有 ${facts.pages} 個頁面（點這個 session 看）`,
            tone: 'info',
          },
        ]
      : [];
  const images: CardBadge[] =
    facts.images && facts.images > 0
      ? [
          {
            text: `🖼${facts.images}`,
            title: `這一輪做了 ${facts.images} 張圖（點一下看）`,
            tone: 'info',
            kind: 'images',
          },
        ]
      : [];
  const browser: CardBadge[] = facts.browserBusy
    ? [{ text: '🌐', title: '瀏覽器使用中', tone: 'busy' }]
    : [];
  const linked: CardBadge[] =
    facts.linkedWith === undefined
      ? []
      : [
          {
            text: `⇄${linkLabel({ agentId: facts.linkedWith, names })}`,
            title: `跟 ${linkName({ agentId: facts.linkedWith, names })} 連結對話中：每一輪的回覆自動轉給對方（卡片右鍵可取消）`,
            tone: 'link',
          },
        ];
  const handOver = ({
    arrow,
    ids,
    verb,
  }: {
    arrow: string;
    ids: ReadonlyArray<number | null>;
    verb: string;
  }): CardBadge[] =>
    ids.slice(0, MAX_LINK_BADGES).map((id) => ({
      text: `${arrow}${linkLabel({ agentId: id, names })}`,
      title: `${linkName({ agentId: id, names })} ${verb}${LINK_EXPIRY_HINT}`,
      tone: 'link',
    }));
  const limit: CardBadge[] =
    usageLimit === null
      ? []
      : [
          {
            text: usageLimit,
            title: '方案的用量用完了。留著這個 agent，重置後 Claude Code 通常會自己接著做',
            tone: 'limit',
          },
        ];
  return [
    ...limit,
    ...external,
    ...pages,
    ...images,
    ...browser,
    ...linked,
    ...handOver({ arrow: '←', ids: facts.handedFrom ?? [], verb: '交給它的' }),
    ...handOver({ arrow: '→', ids: facts.handedTo ?? [], verb: '是它交出去給的' }),
  ];
}

/** Whether an agent runs outside this app (no terminal of its own here).
 *  `terminalAgentIds` is null where terminals don't exist at all (VS Code):
 *  there no agent counts as outside. */
export function isExternalAgent({
  agentId,
  terminalAgentIds,
}: {
  agentId: number;
  terminalAgentIds: readonly number[] | null;
}): boolean {
  return terminalAgentIds !== null && !terminalAgentIds.includes(agentId);
}
