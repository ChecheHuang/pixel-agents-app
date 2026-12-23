import { useSyncExternalStore } from 'react';

import type { CardBadgesByAgent } from '../cardBadges.js';
import { extensionStore } from '../extensionStore.js';

/** What the host said the agent cards' badges show (cardBadges.ts);
 *  re-renders only when the host sends new badges. */
export function useCardBadges(): CardBadgesByAgent {
  return useSyncExternalStore(extensionStore.subscribeCardBadges, extensionStore.getCardBadges);
}
