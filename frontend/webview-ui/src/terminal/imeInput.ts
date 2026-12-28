/** What an IME reports as the key code of every key it handles itself. */
const IME_KEY_CODE = 229;

/** The part of xterm's hidden textarea this needs: its events and its text. */
export type ImeTextarea = Pick<HTMLTextAreaElement, 'addEventListener' | 'removeEventListener'> & {
  value: string;
};

/**
 * Empty xterm's hidden textarea once the text an IME put there has been sent.
 *
 * xterm 5.5 leaves every committed character in the textarea until Enter, a
 * blur or a paste, so a prompt typed in Chinese piles up there. When the IME
 * then goes back and changes an earlier character, xterm cannot tell what is
 * new and sends the whole textarea again: each keystroke repeats everything
 * typed so far (xtermjs/xterm.js#6078). With nothing left behind, there is nothing to
 * resend and nothing for the IME to rewrite.
 *
 * Attach after term.open(): xterm reads the textarea in a zero-delay timer set
 * from its own listeners, and a timer set from a listener added later runs
 * after it. A newer key or composition keeps the text, since xterm has not
 * read it yet; the timer that key sets clears it.
 *
 * Returns a function that removes the listeners.
 */
export function attachImeTextareaReset(textarea: ImeTextarea): () => void {
  let isComposing = false;
  let latest = 0;

  const clearOnceSent = () => {
    const mine = ++latest;
    setTimeout(() => {
      if (mine !== latest || isComposing) return;
      if (textarea.value !== '') textarea.value = '';
    }, 0);
  };
  const onCompositionStart = () => {
    isComposing = true;
    latest++;
  };
  const onCompositionEnd = () => {
    isComposing = false;
    clearOnceSent();
  };
  // Full-width punctuation and the like: typed through the IME with no composition.
  const onKeyDown = (event: Event) => {
    if ((event as KeyboardEvent).keyCode === IME_KEY_CODE) clearOnceSent();
  };

  textarea.addEventListener('compositionstart', onCompositionStart);
  textarea.addEventListener('compositionend', onCompositionEnd);
  textarea.addEventListener('keydown', onKeyDown);
  return () => {
    textarea.removeEventListener('compositionstart', onCompositionStart);
    textarea.removeEventListener('compositionend', onCompositionEnd);
    textarea.removeEventListener('keydown', onKeyDown);
  };
}
