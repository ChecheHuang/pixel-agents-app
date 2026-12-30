/** 角色卡的小人現在是什麼狀況：舉手（等你）、抱頭（出事）、打瞌睡（閒很久）。 */
import { useEffect, useState, useSyncExternalStore } from 'react';

import { getOfficeState } from '../office/officeStateInstance.js';
import type { TabStatus } from './AgentCard.js';
import { useCardAlive } from './officeExtras.js';

export type CardMood = 'raise' | 'head' | 'sleep';

export const CARD_MOOD_ICON: Record<CardMood, string> = { raise: '✋', head: '💫', sleep: '💤' };

const POLL_MS = 500;
const SLEEP_AFTER_MS = 60_000;

/** 整排卡片共用一個計時器；視窗看不到時不查 */
const listeners = new Set<() => void>();
let timer = 0;

function subscribe(listener: () => void) {
  listeners.add(listener);
  timer ||= window.setInterval(() => {
    if (!document.hidden) listeners.forEach((notify) => notify());
  }, POLL_MS);
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    clearInterval(timer);
    timer = 0;
  };
}

export function useCardMood({
  agentId,
  status,
}: {
  agentId: number;
  status: TabStatus | null;
}): CardMood | null {
  const isOn = useCardAlive();
  const gesture = useSyncExternalStore(
    subscribe,
    () => getOfficeState().characters.get(agentId)?.gesture ?? null,
  );
  const isIdle = status !== 'working' && status !== 'attention';
  const [isAsleep, setIsAsleep] = useState(false);
  useEffect(() => {
    if (!isIdle) return;
    const sleep = window.setTimeout(() => setIsAsleep(true), SLEEP_AFTER_MS);
    return () => {
      clearTimeout(sleep);
      setIsAsleep(false);
    };
  }, [isIdle]);

  if (!isOn) return null;
  if (gesture === 'holdHead') return 'head';
  if (gesture === 'raiseHand' || status === 'attention') return 'raise';
  return isAsleep ? 'sleep' : null;
}
