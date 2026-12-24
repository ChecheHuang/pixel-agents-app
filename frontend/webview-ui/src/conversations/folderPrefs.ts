import { useSyncExternalStore } from 'react';

import type { Directory } from '../../../core/src/messages.js';
import { FOLDER_COLLAPSED_TAGS_KEY, FOLDER_SORT_KEY } from '../constants.js';
import type { FolderSort } from './folderGroups.js';

// How this viewer likes the folder lists: the order (shared by the sidebar and the launch
// drawer) and which tag groups are folded. Remembered per browser.

interface FolderPrefs {
  sort: FolderSort;
  /** Folded tag groups; the untagged group is UNTAGGED_KEY. */
  collapsed: readonly string[];
}

/** The untagged group's name in `collapsed`: tags are trimmed, so none is a lone space. */
const UNTAGGED_KEY = ' ';
export const groupKey = (tag: string | null): string => tag ?? UNTAGGED_KEY;

const store: { prefs: FolderPrefs } = { prefs: stored() };
const listeners = new Set<() => void>();

function stored(): FolderPrefs {
  try {
    const collapsed = JSON.parse(
      localStorage.getItem(FOLDER_COLLAPSED_TAGS_KEY) ?? '[]',
    ) as unknown;
    return {
      sort: localStorage.getItem(FOLDER_SORT_KEY) === 'recent' ? 'recent' : 'name',
      collapsed: Array.isArray(collapsed)
        ? collapsed.filter((key): key is string => typeof key === 'string')
        : [],
    };
  } catch {
    return { sort: 'name', collapsed: [] };
  }
}

function update(change: Partial<FolderPrefs>): void {
  store.prefs = { ...store.prefs, ...change };
  try {
    localStorage.setItem(FOLDER_SORT_KEY, store.prefs.sort);
    localStorage.setItem(FOLDER_COLLAPSED_TAGS_KEY, JSON.stringify(store.prefs.collapsed));
  } catch {
    // Not remembered; it still applies until the page reloads.
  }
  listeners.forEach((listener) => listener());
}

export const setFolderSort = (sort: FolderSort): void => update({ sort });
export const setCollapsedGroups = (collapsed: readonly string[]): void => update({ collapsed });

/** Open the groups a folder is in; the others stay as they are. */
export function unfoldGroupsOf(directory: Directory | undefined): void {
  const tags: Array<string | null> = directory?.tags?.length ? directory.tags : [null];
  const opened = new Set(tags.map(groupKey));
  setCollapsedGroups(store.prefs.collapsed.filter((key) => !opened.has(key)));
}

export function useFolderPrefs(): FolderPrefs {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    () => store.prefs,
  );
}
