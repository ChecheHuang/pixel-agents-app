import type { Directory } from '../../../core/src/messages.js';

// How the Directory lists (the sidebar's folder panel, the launch drawer) are sorted, filtered
// and grouped. Pure: both lists show the same folders in the same order.

export type FolderSort = 'name' | 'recent';

export interface FolderGroup {
  /** The tag its folders share, or null for the untagged ones (listed last). */
  tag: string | null;
  directories: Directory[];
}

const byName = (a: string, b: string): number => a.localeCompare(b, 'zh-TW');

/** `name` keeps the server's order (host rows first, then by name); `recent` puts the folder an
 *  agent was last launched in first, and never-used ones after, still in the server's order. */
export function sortDirectories({
  directories,
  sort,
}: {
  directories: readonly Directory[];
  sort: FolderSort;
}): Directory[] {
  return sort === 'name'
    ? [...directories]
    : [...directories].sort((a, b) => (b.lastUsed ?? 0) - (a.lastUsed ?? 0));
}

/** Every tag in use, by name. */
export function tagsOf(directories: readonly Directory[]): string[] {
  return [...new Set(directories.flatMap((directory) => directory.tags ?? []))].sort(byName);
}

/** The folders whose name or path contains `query`, and which carry `tag` (null: any). */
export function filterDirectories({
  directories,
  query,
  tag,
}: {
  directories: readonly Directory[];
  query: string;
  tag: string | null;
}): Directory[] {
  const wanted = query.trim().toLowerCase();
  return directories.filter(
    (directory) =>
      (tag === null || (directory.tags ?? []).includes(tag)) &&
      `${directory.name}\n${directory.path}`.toLowerCase().includes(wanted),
  );
}

/** One group per tag, then the untagged. A folder with several tags is in each of their groups. */
export function groupByTag(directories: readonly Directory[]): FolderGroup[] {
  const tagged = tagsOf(directories).map((tag) => ({
    tag,
    directories: directories.filter((directory) => directory.tags?.includes(tag)),
  }));
  const untagged = directories.filter((directory) => !directory.tags?.length);
  return untagged.length > 0 ? [...tagged, { tag: null, directories: untagged }] : tagged;
}
