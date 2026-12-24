import type { DirectoryConversations } from '../../../core/src/messages.js';

// Conversations and Directories the host has just deleted. The server's next listing leaves
// them out, but that listing reads transcripts from disk and can take a second; until then the
// sidebar drops them itself, so a deleted row is gone the moment it is deleted.

export interface Forgotten {
  readonly sessionIds: ReadonlySet<string>;
  /** Directory paths, as folderKey makes them. */
  readonly folders: ReadonlySet<string>;
}

/** One key per folder, however its path is written (slashes, a trailing one, case). */
export const folderKey = (path: string): string =>
  path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

/** The listing without what was forgotten; the same array when nothing was. */
export function withoutForgotten({
  directories,
  forgotten,
}: {
  directories: DirectoryConversations[];
  forgotten: Forgotten;
}): DirectoryConversations[] {
  if (forgotten.sessionIds.size + forgotten.folders.size === 0) return directories;
  return directories
    .filter((directory) => !forgotten.folders.has(folderKey(directory.path)))
    .map((directory) => ({
      ...directory,
      conversations: directory.conversations.filter(
        (conversation) => !forgotten.sessionIds.has(conversation.sessionId),
      ),
    }));
}

let forgotten: Forgotten = { sessionIds: new Set(), folders: new Set() };
const listeners = new Set<() => void>();

export const getForgotten = (): Forgotten => forgotten;

export function subscribeForgotten(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** A folder removed earlier was added again: list it. */
export function recallFolder(path: string): void {
  const key = folderKey(path);
  if (!forgotten.folders.has(key)) return;
  forgotten = {
    ...forgotten,
    folders: new Set([...forgotten.folders].filter((folder) => folder !== key)),
  };
  listeners.forEach((listener) => listener());
}

/** Drop these from the sidebar now and ask the server for a fresh listing. */
export function forgetConversations({
  sessionIds = [],
  folders = [],
}: {
  sessionIds?: readonly string[];
  folders?: readonly string[];
}): void {
  forgotten = {
    sessionIds: new Set([...forgotten.sessionIds, ...sessionIds]),
    folders: new Set([...forgotten.folders, ...folders.map(folderKey)]),
  };
  listeners.forEach((listener) => listener());
}
