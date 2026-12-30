/**
 * 使用者在 agent 終端機按鍵的訊號，給「跟著敲」與「打字火焰」共用。
 *
 * 聽終端機容器的 keydown，不聽 xterm 的 onData：onData 也會送出終端機自動回覆的內容
 * （游標位置、焦點進出、滑鼠回報），那些是 agent 的輸出或滑鼠引起的，不是使用者按鍵。
 */

type TypingKeyEvent = Pick<
  KeyboardEvent,
  'key' | 'repeat' | 'isTrusted' | 'ctrlKey' | 'altKey' | 'metaKey'
>;

/** 單獨按下時不算打字的鍵。 */
const MODIFIER_KEYS: ReadonlySet<string> = new Set([
  'Shift',
  'Control',
  'Alt',
  'AltGraph',
  'Meta',
  'CapsLock',
  'NumLock',
  'ScrollLock',
]);

/** 這個 keydown 算不算「敲了一下」。輸入法處理中的按鍵（key 是 Process）也算，打注音才有反應。 */
export function isTypingKey(event: TypingKeyEvent): boolean {
  if (!event.isTrusted || event.repeat) return false;
  if (MODIFIER_KEYS.has(event.key)) return false;
  // Ctrl+Alt 是歐洲鍵盤的 AltGr（打 @ 之類的字），不是快捷鍵
  const isShortcut = event.metaKey || (event.ctrlKey && !event.altKey);
  return !isShortcut;
}

const listeners = new Map<number, Set<() => void>>();

/** 使用者在這個 agent 的終端機敲了一下。 */
export function emitTypingKey(agentId: number): void {
  listeners.get(agentId)?.forEach((listener) => listener());
}

/** 訂閱某個 agent 的按鍵；回傳取消訂閱的函式。 */
export function onTypingKey({
  agentId,
  listener,
}: {
  agentId: number;
  listener: () => void;
}): () => void {
  const group = listeners.get(agentId) ?? new Set<() => void>();
  group.add(listener);
  listeners.set(agentId, group);
  return () => {
    group.delete(listener);
    if (group.size === 0 && listeners.get(agentId) === group) listeners.delete(agentId);
  };
}

/** 把一個終端機容器的按鍵接到上面的訊號；回傳拆除函式。 */
export function attachTypingKeys({
  host,
  agentId,
}: {
  host: Pick<HTMLElement, 'addEventListener' | 'removeEventListener'>;
  agentId: number;
}): () => void {
  const onKeyDown = (event: Event) => {
    if (isTypingKey(event as KeyboardEvent)) emitTypingKey(agentId);
  };
  // 捕獲階段：xterm 處理完按鍵會擋掉往上冒泡
  const options = { capture: true, passive: true };
  host.addEventListener('keydown', onKeyDown, options);
  return () => host.removeEventListener('keydown', onKeyDown, options);
}
