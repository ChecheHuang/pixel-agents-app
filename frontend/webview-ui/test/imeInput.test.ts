import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { ImeTextarea } from '../src/terminal/imeInput.js';
import { attachImeTextareaReset } from '../src/terminal/imeInput.js';

const IME_KEY_CODE = 229;

const fakeTextarea = (): ImeTextarea & EventTarget =>
  Object.assign(new EventTarget(), { value: '' }) as ImeTextarea & EventTarget;
const keyDown = (keyCode: number): Event => Object.assign(new Event('keydown'), { keyCode });

describe('attachImeTextareaReset', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('empties the textarea after a composition has been sent', () => {
    const textarea = fakeTextarea();
    attachImeTextareaReset(textarea);
    textarea.dispatchEvent(new Event('compositionstart'));
    textarea.value = '你好';
    textarea.dispatchEvent(new Event('compositionend'));
    expect(textarea.value).toBe('你好'); // xterm reads it in its own timer first
    vi.runAllTimers();
    expect(textarea.value).toBe('');
  });

  it('keeps the text while the next composition is already under way', () => {
    const textarea = fakeTextarea();
    attachImeTextareaReset(textarea);
    textarea.dispatchEvent(new Event('compositionstart'));
    textarea.value = '你';
    textarea.dispatchEvent(new Event('compositionend'));
    textarea.dispatchEvent(new Event('compositionstart'));
    vi.runAllTimers();
    expect(textarea.value).toBe('你');
    textarea.value = '你好';
    textarea.dispatchEvent(new Event('compositionend'));
    vi.runAllTimers();
    expect(textarea.value).toBe('');
  });

  it('empties it after text the IME typed without a composition', () => {
    const textarea = fakeTextarea();
    attachImeTextareaReset(textarea);
    textarea.dispatchEvent(keyDown(IME_KEY_CODE));
    textarea.value = '，';
    vi.runAllTimers();
    expect(textarea.value).toBe('');
  });

  it('clears once, from the last of several quick IME keys', () => {
    const writes: string[] = [];
    let text = '';
    const textarea = Object.defineProperty(new EventTarget(), 'value', {
      get: () => text,
      set: (next: string) => {
        text = next;
        writes.push(next);
      },
    }) as ImeTextarea & EventTarget;
    attachImeTextareaReset(textarea);
    textarea.dispatchEvent(keyDown(IME_KEY_CODE));
    text = '，';
    textarea.dispatchEvent(keyDown(IME_KEY_CODE));
    text = '，。';
    vi.runAllTimers();
    // The first key's timer runs before xterm has read the second key's text: it must not clear.
    expect(writes).toEqual(['']);
    expect(text).toBe('');
  });

  it('leaves ordinary keys and a detached textarea alone', () => {
    const textarea = fakeTextarea();
    const detach = attachImeTextareaReset(textarea);
    textarea.value = 'a';
    textarea.dispatchEvent(keyDown(65));
    vi.runAllTimers();
    expect(textarea.value).toBe('a');
    detach();
    textarea.dispatchEvent(keyDown(IME_KEY_CODE));
    vi.runAllTimers();
    expect(textarea.value).toBe('a');
  });
});
