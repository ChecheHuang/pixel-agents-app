import { WebglAddon } from '@xterm/addon-webgl';
import type { IEvent, Terminal } from '@xterm/xterm';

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

/** The GPU can take a drawing context away for good (driver reset, too many contexts); xterm tells
 *  us after waiting 3 s for it to come back. A new renderer is tried this much later, so that a
 *  terminal left on screen does not stay on the slower DOM rows until it is hidden and shown again. */
const CONTEXT_RETRY_MS = 1000;
/** Losses in a row before giving up (the DOM rows stay until the pane is shown again): a GPU that
 *  keeps dropping contexts would otherwise have us build one every few seconds. */
const MAX_CONTEXT_RETRIES = 3;
/** A renderer that lasted this long was a working one: the next loss counts from one again. */
const CONTEXT_STABLE_MS = 60_000;

/** The addon (0.18) has this event, fired for each glyph page that a merge replaces, but its type
 *  declarations leave it out. */
type MergingWebglAddon = WebglAddon & { onRemoveTextureAtlasCanvas: IEvent<HTMLCanvasElement> };

export interface GpuRenderer {
  attach: () => void;
  detach: () => void;
  /** Detach a moment after the pane was hidden (an attach before then keeps the renderer). At once,
   *  xterm does not know yet that it is hidden, and draws the whole screen as DOM rows: with no
   *  layout to measure in, every glyph forces one — about 30 ms on every switch to another agent. */
  detachOnceHidden: () => void;
}

/** One terminal's hold on the GPU renderer, for starting the glyph cache over. */
interface GlyphCacheUser {
  release: () => void;
  acquire: () => void;
}

/** The terminals drawing on the GPU right now. Those with the same font, size and colours share one
 *  glyph cache inside xterm, which lives until the last of them lets go. */
const glyphCacheUsers = new Set<GlyphCacheUser>();
let isFreshGlyphCacheQueued = false;

/**
 * Gives every terminal a new, empty glyph cache, once the frame being drawn is done.
 *
 * When xterm's glyph cache runs out of pages it merges four into one, and from then on (addon 0.18):
 * - it decides by version number alone whether a page must go to the GPU again, so a page that
 *   moved to another slot with the same number is not sent, and its glyphs are read from the old
 *   picture: other characters, or pieces of them. Chinese text on a 2x screen gets there quickly
 *   (four times the pixels per glyph);
 * - every frame works out the whole screen again instead of the rows that changed, for good;
 * - the merged pages only grow: nothing is ever dropped from the cache.
 * Clearing the cache (`clearTextureAtlas`) cures the first only, and leaves the merged pages behind
 * empty: measured 125 MB of them after 37 merges. So all terminals let go, which makes xterm throw
 * the cache away, and take the renderer again: about 40 ms for two terminals, once per several
 * thousand new glyphs.
 */
function queueFreshGlyphCache(): void {
  // A merge is announced once per merged page, to every terminal that shares the cache.
  if (isFreshGlyphCacheQueued) return;
  isFreshGlyphCacheQueued = true;
  queueMicrotask(() => {
    isFreshGlyphCacheQueued = false;
    const users = [...glyphCacheUsers];
    users.forEach((user) => user.release());
    users.forEach((user) => user.acquire());
  });
}

/**
 * The GPU renderer of one terminal, held only while its pane is the one shown: a page gets a
 * limited number of WebGL contexts, and a hidden terminal draws nothing anyway. Without it (off,
 * detached, or the context lost) xterm falls back to its DOM rows.
 */
export function gpuRenderer(term: Terminal): GpuRenderer {
  let addon: WebglAddon | null = null;
  let hiddenTimer: ReturnType<typeof setTimeout> | undefined;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;
  let lossesInARow = 0;
  let lastLossAt = 0;
  const release = () => {
    if (!addon) return;
    // The addon (0.18) forgets its cursor-blink timer when disposed: it kept firing every 600 ms and
    // held on to the terminal, one more for every switch to another terminal. Turning blinking off
    // first makes it stop the timer itself.
    const { cursorBlink } = term.options;
    term.options.cursorBlink = false;
    addon.dispose();
    addon = null;
    term.options.cursorBlink = cursorBlink;
    glyphCacheUsers.delete(user);
  };
  const detach = () => {
    clearTimeout(hiddenTimer);
    clearTimeout(retryTimer);
    release();
  };
  const retryAfterContextLoss = () => {
    release();
    const now = Date.now();
    lossesInARow = now - lastLossAt > CONTEXT_STABLE_MS ? 1 : lossesInARow + 1;
    lastLossAt = now;
    if (lossesInARow > MAX_CONTEXT_RETRIES) return;
    clearTimeout(retryTimer);
    retryTimer = setTimeout(acquire, CONTEXT_RETRY_MS);
  };
  const acquire = () => {
    if (!USES_GPU || addon || !term.element) return;
    const created = new WebglAddon() as MergingWebglAddon;
    created.onContextLoss(retryAfterContextLoss);
    created.onRemoveTextureAtlasCanvas(queueFreshGlyphCache);
    try {
      term.loadAddon(created);
      addon = created;
      glyphCacheUsers.add(user);
    } catch {
      // No WebGL2 here: the DOM renderer stays.
    }
  };
  // A pane hidden a moment ago keeps its timer through a fresh cache, and still detaches on time.
  const user: GlyphCacheUser = { release, acquire };
  return {
    attach: () => {
      clearTimeout(hiddenTimer);
      clearTimeout(retryTimer);
      acquire();
    },
    detach,
    detachOnceHidden: () => {
      clearTimeout(hiddenTimer);
      hiddenTimer = setTimeout(detach, HIDDEN_DETACH_MS);
    },
  };
}
