import { WebglAddon } from '@xterm/addon-webgl';
import type { Terminal } from '@xterm/xterm';

import { isWorkshop } from '../workshopHost.js';

/**
 * Whether terminals draw on the GPU (xterm's WebGL renderer) rather than as DOM rows. With an
 * agent printing steadily, the DOM rows were most of the page's work (layout and style per line):
 * measured at a line every 30 ms, about a third less main-thread time and a third of the layouts.
 * Workshop only (the phone and share links keep the DOM renderer); `pa-webgl` = `0` in
 * localStorage turns it off.
 */
export const USES_GPU = isWorkshop && localStorage.getItem('pa-webgl') !== '0';

/** Long enough for xterm to have noticed that its pane is hidden (an IntersectionObserver, a frame
 *  or two later), and for a quick look at another agent to come back to the same renderer. */
const HIDDEN_DETACH_MS = 500;

export interface GpuRenderer {
  attach: () => void;
  detach: () => void;
  /** Detach a moment after the pane was hidden (an attach before then keeps the renderer). At once,
   *  xterm does not know yet that it is hidden, and draws the whole screen as DOM rows: with no
   *  layout to measure in, every glyph forces one — about 30 ms on every switch to another agent. */
  detachOnceHidden: () => void;
}

/**
 * The GPU renderer of one terminal, held only while its pane is the one shown: a page gets a
 * limited number of WebGL contexts, and a hidden terminal draws nothing anyway. Without it (off,
 * detached, or the context lost) xterm falls back to its DOM rows.
 */
export function gpuRenderer(term: Terminal): GpuRenderer {
  let addon: WebglAddon | null = null;
  let hiddenTimer: ReturnType<typeof setTimeout> | undefined;
  const detach = () => {
    clearTimeout(hiddenTimer);
    if (!addon) return;
    // The addon (0.18) forgets its cursor-blink timer when disposed: it kept firing every 600 ms and
    // held on to the terminal, one more for every switch to another terminal. Turning blinking off
    // first makes it stop the timer itself.
    const { cursorBlink } = term.options;
    term.options.cursorBlink = false;
    addon.dispose();
    addon = null;
    term.options.cursorBlink = cursorBlink;
  };
  return {
    attach: () => {
      clearTimeout(hiddenTimer);
      if (!USES_GPU || addon || !term.element) return;
      const created = new WebglAddon();
      created.onContextLoss(detach);
      try {
        term.loadAddon(created);
        addon = created;
      } catch {
        // No WebGL2 here: the DOM renderer stays.
      }
    },
    detach,
    detachOnceHidden: () => {
      clearTimeout(hiddenTimer);
      hiddenTimer = setTimeout(detach, HIDDEN_DETACH_MS);
    },
  };
}
