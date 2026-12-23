import { useSyncExternalStore } from 'react';

import type { NamesSnapshot } from '../displayNames.js';
import { extensionStore } from '../extensionStore.js';

/** The agent and conversation names to show (displayNames.ts); re-renders
 *  only when they change. */
export function useDisplayNames(): NamesSnapshot {
  return useSyncExternalStore(extensionStore.subscribeNames, extensionStore.getNames);
}
