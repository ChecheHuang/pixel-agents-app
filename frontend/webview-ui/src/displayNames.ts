/**
 * Agent names: the names a host keeps for its agents (the desktop shell
 * stores the ones its user picks) and how the UI shows them — on an agent's
 * card, over its terminal, under its character in the office, and in the
 * conversation lists. Pure: the host's names come in through the extension
 * API (`setDisplayNames`), the conversation titles from the server.
 */

/** What the host calls one agent. Every field is optional: absent = none. */
export interface AgentNames {
  /** The name given to the agent (by its user, or by the host for them). */
  name?: string;
  /** The folder shown under the name on its card. */
  folder?: string;
  /** For an agent running outside this app: what it runs in (its office
   *  tag says so when it has no name). */
  host?: string;
}

/** Everything a host tells the UI about names; each call replaces the last. */
export interface DisplayNames {
  /** agent id → its names. */
  agents?: Readonly<Record<number, AgentNames>>;
  /** session id → the name the user picked for that conversation: the
   *  conversation lists show it in place of the title. */
  sessions?: Readonly<Record<string, string>>;
}

/** What the UI reads: the host's names plus what the server told it. */
export interface NamesSnapshot {
  agents: Readonly<Record<number, AgentNames>>;
  sessions: Readonly<Record<string, string>>;
  /** agent id → its conversation's title, as the server last listed it. */
  titles: Readonly<Record<number, string>>;
  /** Whether the host renames agents (the terminal shows a rename button). */
  canRename: boolean;
}

export const EMPTY_NAMES: NamesSnapshot = {
  agents: {},
  sessions: {},
  titles: {},
  canRename: false,
};

const NO_NAMES: AgentNames = {};

/** The label under an agent's card: its name, and its folder on a second
 *  line unless the folder says the same (an agent named after its folder). */
export interface CardLabel {
  name: string;
  folder: string | null;
}

export function cardLabel({
  agentId,
  names,
}: {
  agentId: number;
  names: NamesSnapshot;
}): CardLabel {
  const own = names.agents[agentId] ?? NO_NAMES;
  const name = own.name || names.titles[agentId] || `Agent ${agentId}`;
  const folder = own.folder && own.folder !== name ? own.folder : null;
  return { name, folder };
}

/** The card's hover text: the whole name (the label may be cut short). */
export function cardTooltip({ name, folder }: CardLabel): string {
  return folder ? `${name}\n資料夾：${folder}` : name;
}

/** What an agent running outside this app is called when nothing names it. */
const EXTERNAL_TAG = '外部';

/** The tag under a character in the office, or null for none: an agent the
 *  user named, and every agent running outside this app (marked 🔒: there is
 *  no terminal of its own to go into). */
export function officeTag({
  names,
  isExternal,
}: {
  names: AgentNames | undefined;
  isExternal: boolean;
}): string | null {
  if (isExternal) return `🔒 ${names?.name || names?.host || EXTERNAL_TAG}`;
  return names?.name || null;
}

/** A conversation row's title: the name the user picked for it, when there
 *  is one and it differs from the title; else the title itself. */
export function rowTitle({ title, chosen }: { title: string; chosen: string | undefined }): string {
  return chosen || title;
}

const CHAT_PREFIX = '💬 ';
const CHAT_WHERE = '💬 對話';

/** A chat's Directory is named after its first title ("💬 <title>"), which
 *  would repeat the title right under it: say only that it is a chat. */
export function rowWhere({
  where,
  title,
}: {
  where: string | undefined;
  title: string;
}): string | undefined {
  return where?.startsWith(CHAT_PREFIX) && where.slice(CHAT_PREFIX.length) === title
    ? CHAT_WHERE
    : where;
}

/** agent id → title, from a conversation listing (running agents only). */
export function titlesOf(
  directories: ReadonlyArray<{
    conversations: ReadonlyArray<{ agentId?: number; title: string }>;
  }>,
): Record<number, string> {
  return Object.fromEntries(
    directories
      .flatMap((directory) => directory.conversations)
      .filter((conversation) => conversation.agentId !== undefined && conversation.title)
      .map((conversation) => [conversation.agentId, conversation.title]),
  );
}

/** Whether two flat records hold the same entries. */
export function sameEntries(
  a: Readonly<Record<string | number, string>>,
  b: Readonly<Record<string | number, string>>,
): boolean {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
}
