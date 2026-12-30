import type { Terminal } from '@xterm/xterm';

import type {
  ClientMessage,
  Conversation,
  Directory,
  ServerMessage,
  UsageLimits,
} from '../../core/src/messages.js';
import type { MessageTransport } from '../../core/src/transport.js';
import type { CardBadgesByAgent } from './cardBadges.js';
import { EMPTY_CARD_BADGES } from './cardBadges.js';
import { forgetConversations } from './conversations/forgottenConversations.js';
import type { DisplayNames, NamesSnapshot } from './displayNames.js';
import { EMPTY_NAMES, sameEntries, titlesOf } from './displayNames.js';
import type { OfficeState } from './office/engine/officeState.js';
import type { createPreviewStage, PreviewStage } from './office/preview/previewStage.js';
import type { ToolActivity } from './office/types.js';
import type { GpuRenderer } from './terminal/gpuRenderer.js';
import { attachImeTextareaReset } from './terminal/imeInput.js';

/**
 * Host extension API (`window.__pixelAgents`)
 *
 * A small, stable surface for a page that embeds this UI and adds its own
 * features on top (a desktop shell that injects scripts, a browser extension):
 * read the UI's state, call its actions, listen to the server's messages, and
 * reach an agent's terminal, without digging through React internals or
 * wrapping `WebSocket`. It only exposes what the UI already knows and does;
 * nothing here changes how the app itself behaves.
 *
 * Additive only: bump `apiVersion` when a field is removed or changes meaning.
 */
export const EXTENSION_API_VERSION = 1;

/** What the UI currently shows. A new object on every change; never mutated. */
export interface ExtensionState {
  /** Every agent with a character in the office. */
  agentIds: readonly number[];
  /** Agents this app can open a terminal for (it launched or resumed them). */
  terminalAgentIds: readonly number[];
  /** Agents in the card bar, in the user's order. */
  cardAgentIds: readonly number[];
  /** The agent whose terminal pane is shown, or null. */
  shownAgentId: number | null;
  /** The agent selected in the office (the camera follows it), or null. */
  focusedAgentId: number | null;
  /** agent id → status as the cards show it. */
  agentStatuses: Readonly<Record<number, string>>;
  /** agent id → the tools it is running now, as the office shows them. */
  agentTools: Readonly<Record<number, readonly ToolActivity[]>>;
  /** The provider's usage limits as the usage bars show them, if reported. */
  usageLimits: UsageLimits | undefined;
  /** The Directories agents can be launched into. */
  directories: readonly Directory[];
  /** Whether terminals are available here (false under VS Code). */
  terminalAvailable: boolean;
  /** The running app's version. */
  version: string;
}

/** The UI's own handlers, so a host triggers exactly what a click would. */
export interface ExtensionActions {
  /** Launch an agent into a Directory (as the "+" menu does). */
  launch(directory: Directory, palette?: number): void;
  /** Resume a past conversation (as the conversation sidebar does). */
  resume(sessionId: string, directoryPath: string): void;
  /** Close an agent (as its card's close button does). */
  closeAgent(agentId: number): void;
  /** Show an agent (as pressing its card does): its terminal, or focus. */
  selectAgent(agentId: number): void;
  /** Show the sidebar's folder panel, closing the terminal that folds it away. */
  showFolders(): void;
  /** The office's light switch: on → the "before you leave" list first; off → on at once. */
  toggleLights(): void;
  /** Open the look picker for an agent's character. */
  pickLook(agentId: number): void;
  /** Open the character roster (view and edit the cast). */
  openCharacters(): void;
  /** Open the roster on the image character just added. */
  showNewImageCharacter(): void;
  /** A head drawn for the wardrobe body, dressed: the sheet as a data URL. */
  previewHeadCharacter(input: HeadInput): Promise<string>;
  /** Add that head on a wardrobe body to the roster, and open the roster on it. */
  addHeadCharacter(input: HeadInput): Promise<void>;
  /** Choose the character that agents launched in this folder wear. */
  pickFolderLook(path: string): void;
  /** Give every agent in the office a random different character. */
  shuffleLooks(): void;
}

/** A head drawn for the wardrobe body (characters/headCharacter.ts). */
export interface HeadInput {
  /** The 128×96 part sheet as a PNG data URL. */
  url: string;
  /** Skin (fur) colour, so the body matches the head. */
  skinHex: string;
  label: string;
}

/** What a list row stands for: a conversation row, or a Directory row. */
export type ElementData =
  | { conversation: Conversation; /** The Directory name shown under it, if any. */ where?: string }
  | { directory: Directory };

/**
 * The office as it is drawn. `officeState` is the engine's live object, not a
 * frozen contract: it is here so a host reads it from one place.
 */
export interface OfficeView {
  officeState: OfficeState;
  zoom: number;
  /** The camera pan, in CSS pixels, read when asked. */
  pan: { x: number; y: number };
}

/** What the app reports to the store; the pan is a ref the store reads lazily. */
export interface OfficeSource {
  officeState: OfficeState;
  zoom: number;
  panRef: { readonly current: { x: number; y: number } };
}

export interface ExtensionApi {
  readonly apiVersion: number;
  /** The latest state, or null until the app has rendered once. */
  getState(): ExtensionState | null;
  /** Called after each state change. Returns the unsubscribe function. */
  subscribe(listener: () => void): () => void;
  /** The UI's handlers, or null until the app has rendered once. */
  getActions(): ExtensionActions | null;
  /** Every message the server sends the UI. Returns the unsubscribe function. */
  onMessage(handler: (message: ServerMessage) => void): () => void;
  /** Send the server a message, as the UI does. */
  send(message: ClientMessage): void;
  /** The xterm.js terminal of an agent's open pane, or null. */
  getTerminal(agentId: number): Terminal | null;
  /** A GPU renderer for a terminal the host page made itself (same xterm): attach it while the
   *  terminal is on show, detach it while it is hidden. Does nothing where GPU drawing is off. */
  createGpuRenderer(terminal: Terminal): GpuRenderer;
  /** For a terminal the host page made itself, once it has opened: stop IME text from being sent
   *  again (imeInput.ts). Returns a function that undoes it; does nothing before open(). */
  fixImeInput(terminal: Terminal): () => void;
  /** The office as it is drawn, or null until the app has rendered once. */
  getOffice(): OfficeView | null;
  /** A small stage that acts out the office's extras inside `container`, without
   *  any agent (the host's settings preview). Null until the office exists. */
  createPreviewStage(container: HTMLElement): PreviewStage | null;
  /** A head shot of every character, in palette order (the host's launch menu). */
  characterMugshots(): HTMLCanvasElement[];
  /** What the list row at (or around) an element stands for, or null. */
  getElementData(element: Element): ElementData | null;
  /** Tell the UI what to call agents and conversations (displayNames.ts).
   *  Replaces the previous names; call it only when they changed. */
  setDisplayNames(names: DisplayNames): void;
  /** Who renames an agent: the terminal's name button calls it with the agent
   *  and the button (to place a name field by). Null takes the button away. */
  setRenameHandler(handler: ((agentId: number, anchor: HTMLElement) => void) | null): void;
  /** Tell the UI what the agent cards' badges show (cardBadges.ts): agent id
   *  → what the host knows. Replaces the previous badges; call it only when
   *  they changed (every call re-renders the cards). */
  setCardBadges(badges: CardBadgesByAgent): void;
  /** The host has deleted these conversations (by session id) or Directories (by path): the
   *  sidebar drops them at once and asks the server for a fresh listing. */
  forgetConversations(what: { sessionIds?: readonly string[]; folders?: readonly string[] }): void;
}

declare global {
  interface Window {
    __pixelAgents?: ExtensionApi;
  }
}

/** The mutable store behind the API; one per page (see `extensionStore`). */
export interface ExtensionStore {
  readonly api: ExtensionApi;
  /** The app reports its state and handlers after each render that changed them. */
  publish(state: ExtensionState, actions: ExtensionActions, office: OfficeSource): void;
  /** A list row reports what it stands for (a ref callback; null on unmount). */
  bindElement(element: Element | null, data: ElementData): void;
  /** A terminal pane reports its terminal when it opens, and null when it closes. */
  setTerminal(agentId: number, terminal: Terminal | null): void;
  /** The names to show (a new object on every change, for useSyncExternalStore). */
  getNames(): NamesSnapshot;
  /** Called after the names change. Returns the unsubscribe function. */
  subscribeNames(listener: () => void): () => void;
  /** Ask the host to rename an agent (the terminal's name button). */
  requestRename(agentId: number, anchor: HTMLElement): void;
  /** What the host said the card badges show (a new object on every change). */
  getCardBadges(): CardBadgesByAgent;
  /** Called after the card badges change. Returns the unsubscribe function. */
  subscribeCardBadges(listener: () => void): () => void;
}

/** Listeners must not break the app, or each other: one that throws is reported and skipped. */
function notify(listeners: ReadonlySet<() => void>): void {
  for (const listener of listeners) {
    try {
      listener();
    } catch (error) {
      console.error('[pixel-agents] extension listener failed', error);
    }
  }
}

/** Where GPU drawing is not wired in (tests: xterm's WebGL addon needs a browser). */
const NO_GPU_RENDERER: GpuRenderer = {
  attach: () => {},
  detach: () => {},
  detachOnceHidden: () => {},
};

export function createExtensionStore(
  transport: Pick<MessageTransport, 'send' | 'onMessage'>,
  createGpuRenderer: (terminal: Terminal) => GpuRenderer = () => NO_GPU_RENDERER,
  // Wired in by extensionStore.ts: the stage draws on canvases, which tests lack
  createStage: typeof createPreviewStage | null = null,
  drawMugshots: () => HTMLCanvasElement[] = () => [],
): ExtensionStore {
  let state: ExtensionState | null = null;
  let actions: ExtensionActions | null = null;
  const listeners = new Set<() => void>();
  const terminals = new Map<number, Terminal>();
  let office: OfficeSource | null = null;
  // Weak: a row that leaves the page takes its entry with it.
  const elementData = new WeakMap<Element, ElementData>();
  const dataAround = (element: Element | null): ElementData | null =>
    element ? (elementData.get(element) ?? dataAround(element.parentElement)) : null;
  // Names live apart from the app's state: they come from the host and from
  // conversation listings, and only the name-showing components re-render.
  let names: NamesSnapshot = EMPTY_NAMES;
  const nameListeners = new Set<() => void>();
  let renameHandler: ((agentId: number, anchor: HTMLElement) => void) | null = null;
  // Badges change on the host's schedule (a page made, a browser in use), not
  // the app's: kept apart so only the cards re-render.
  let cardBadges: CardBadgesByAgent = EMPTY_CARD_BADGES;
  const cardBadgeListeners = new Set<() => void>();
  const setNames = (next: NamesSnapshot) => {
    names = next;
    notify(nameListeners);
  };
  transport.onMessage((message) => {
    if (message.type !== 'conversationsLoaded') return;
    const titles = titlesOf(message.directories);
    if (!sameEntries(titles, names.titles)) setNames({ ...names, titles });
  });

  return {
    api: {
      apiVersion: EXTENSION_API_VERSION,
      getState: () => state,
      subscribe: (listener) => {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
      getActions: () => actions,
      onMessage: (handler) => transport.onMessage(handler),
      send: (message) => transport.send(message),
      getTerminal: (agentId) => terminals.get(agentId) ?? null,
      createGpuRenderer,
      fixImeInput: (terminal) =>
        terminal.textarea ? attachImeTextareaReset(terminal.textarea) : () => undefined,
      getOffice: () =>
        office && {
          officeState: office.officeState,
          zoom: office.zoom,
          pan: office.panRef.current,
        },
      createPreviewStage: (container) => createStage?.({ container }) ?? null,
      characterMugshots: drawMugshots,
      getElementData: dataAround,
      forgetConversations,
      setDisplayNames: (next) =>
        setNames({ ...names, agents: next.agents ?? {}, sessions: next.sessions ?? {} }),
      setRenameHandler: (handler) => {
        renameHandler = handler;
        if (names.canRename !== (handler !== null)) {
          setNames({ ...names, canRename: handler !== null });
        }
      },
      setCardBadges: (next) => {
        cardBadges = { ...next };
        notify(cardBadgeListeners);
      },
    },
    publish: (nextState, nextActions, nextOffice) => {
      state = nextState;
      actions = nextActions;
      office = nextOffice;
      notify(listeners);
    },
    bindElement: (element, data) => {
      if (element) elementData.set(element, data);
    },
    setTerminal: (agentId, terminal) => {
      if (terminal) terminals.set(agentId, terminal);
      else terminals.delete(agentId);
    },
    getNames: () => names,
    subscribeNames: (listener) => {
      nameListeners.add(listener);
      return () => {
        nameListeners.delete(listener);
      };
    },
    requestRename: (agentId, anchor) => renameHandler?.(agentId, anchor),
    getCardBadges: () => cardBadges,
    subscribeCardBadges: (listener) => {
      cardBadgeListeners.add(listener);
      return () => {
        cardBadgeListeners.delete(listener);
      };
    },
  };
}
