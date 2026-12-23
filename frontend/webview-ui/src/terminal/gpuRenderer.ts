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

export interface GpuRenderer {
  attach: () => void;
  detach: () => void;
}

/**
 * The GPU renderer of one terminal, held only while its pane is the one shown: a page gets a
 * limited number of WebGL contexts, and a hidden terminal draws nothing anyway. Without it (off,
 * detached, or the context lost) xterm falls back to its DOM rows.
 */
export function gpuRenderer(term: Terminal): GpuRenderer {
  let addon: WebglAddon | null = null;
  const detach = () => {
    addon?.dispose();
    addon = null;
  };
  return {
    attach: () => {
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
  };
}
