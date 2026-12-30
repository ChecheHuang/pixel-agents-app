import type { Terminal } from '@xterm/xterm';
import { describe, expect, it, vi } from 'vitest';

import type { ClientMessage, ServerMessage } from '../../core/src/messages.js';
import type { ExtensionActions, ExtensionState, OfficeSource } from '../src/extensionApi.js';
import { createExtensionStore, EXTENSION_API_VERSION } from '../src/extensionApi.js';

const stateOf = (shownAgentId: number | null): ExtensionState => ({
  agentIds: [1, 2],
  terminalAgentIds: [1],
  cardAgentIds: [2, 1],
  shownAgentId,
  focusedAgentId: null,
  agentStatuses: { 1: 'active' },
  agentTools: {},
  usageLimits: undefined,
  directories: [],
  terminalAvailable: true,
  version: '1.6.0',
});

const actions: ExtensionActions = {
  launch: () => {},
  resume: () => {},
  closeAgent: () => {},
  selectAgent: () => {},
  showFolders: () => {},
  toggleLights: () => {},
  pickLook: () => {},
  openCharacters: () => {},
  previewHeadCharacter: () => Promise.resolve(''),
  addHeadCharacter: () => Promise.resolve(),
  showNewImageCharacter: () => {},
  pickFolderLook: () => {},
  shuffleLooks: () => {},
};

const office = {
  officeState: {},
  zoom: 2,
  panRef: { current: { x: 0, y: 0 } },
} as unknown as OfficeSource & { panRef: { current: { x: number; y: number } } };

function fakeTransport() {
  const handlers = new Set<(message: ServerMessage) => void>();
  const sent: ClientMessage[] = [];
  return {
    sent,
    handlers,
    send: (message: ClientMessage) => {
      sent.push(message);
    },
    onMessage: (handler: (message: ServerMessage) => void) => {
      handlers.add(handler);
      return () => {
        handlers.delete(handler);
      };
    },
  };
}

describe('extension API', () => {
  it('has no state or actions until the app publishes them', () => {
    const { api } = createExtensionStore(fakeTransport());
    expect(api.apiVersion).toBe(EXTENSION_API_VERSION);
    expect(api.getState()).toBeNull();
    expect(api.getActions()).toBeNull();
  });

  it('serves the latest published state and tells subscribers', () => {
    const store = createExtensionStore(fakeTransport());
    const listener = vi.fn();
    const unsubscribe = store.api.subscribe(listener);

    store.publish(stateOf(1), actions, office);
    expect(store.api.getState()?.shownAgentId).toBe(1);
    expect(store.api.getActions()).toBe(actions);
    expect(listener).toHaveBeenCalledTimes(1);

    unsubscribe();
    store.publish(stateOf(null), actions, office);
    expect(store.api.getState()?.shownAgentId).toBeNull();
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('keeps notifying the others when one subscriber throws', () => {
    const store = createExtensionStore(fakeTransport());
    const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
    const later = vi.fn();
    store.api.subscribe(() => {
      throw new Error('host bug');
    });
    store.api.subscribe(later);

    store.publish(stateOf(1), actions, office);
    expect(later).toHaveBeenCalledTimes(1);
    expect(logged).toHaveBeenCalledTimes(1);
    logged.mockRestore();
  });

  it('passes messages both ways through the transport', () => {
    const transport = fakeTransport();
    const { api } = createExtensionStore(transport);
    const received: ServerMessage[] = [];
    // The store listens too (conversation titles, for the names).
    const ownHandlers = transport.handlers.size;
    const unsubscribe = api.onMessage((message) => received.push(message));

    const fromServer = { type: 'agentClosed', id: 3 } as ServerMessage;
    transport.handlers.forEach((handler) => handler(fromServer));
    expect(received).toEqual([fromServer]);

    unsubscribe();
    expect(transport.handlers.size).toBe(ownHandlers);

    api.send({ type: 'closeAgent', id: 3 });
    expect(transport.sent).toEqual([{ type: 'closeAgent', id: 3 }]);
  });

  it('reads the office pan when asked, not when published', () => {
    const store = createExtensionStore(fakeTransport());
    expect(store.api.getOffice()).toBeNull();
    store.publish(stateOf(1), actions, office);
    office.panRef.current = { x: 30, y: -4 };
    expect(store.api.getOffice()).toMatchObject({ zoom: 2, pan: { x: 30, y: -4 } });
  });

  it('finds what a row stands for from any element inside it', () => {
    const store = createExtensionStore(fakeTransport());
    const row = { parentElement: null } as unknown as Element;
    const inner = { parentElement: row } as unknown as Element;
    const outside = { parentElement: null } as unknown as Element;
    const directory = { name: 'app', path: '/app', source: 'user' as const };
    store.bindElement(row, { directory });
    store.bindElement(null, { directory });
    expect(store.api.getElementData(inner)).toEqual({ directory });
    expect(store.api.getElementData(outside)).toBeNull();
  });

  it('knows an agent’s terminal only while its pane is open', () => {
    const store = createExtensionStore(fakeTransport());
    const terminal = {} as Terminal;
    expect(store.api.getTerminal(1)).toBeNull();
    store.setTerminal(1, terminal);
    expect(store.api.getTerminal(1)).toBe(terminal);
    store.setTerminal(1, null);
    expect(store.api.getTerminal(1)).toBeNull();
  });

  it('keeps the host’s names and the listed titles, and tells only name readers', () => {
    const transport = fakeTransport();
    const store = createExtensionStore(transport);
    const onNames = vi.fn();
    const onState = vi.fn();
    store.subscribeNames(onNames);
    store.api.subscribe(onState);

    store.api.setDisplayNames({ agents: { 1: { name: 'api' } }, sessions: { s1: 'release' } });
    expect(store.getNames()).toMatchObject({
      agents: { 1: { name: 'api' } },
      sessions: { s1: 'release' },
      canRename: false,
    });
    expect(onNames).toHaveBeenCalledTimes(1);
    expect(onState).not.toHaveBeenCalled();

    const listing: ServerMessage = {
      type: 'conversationsLoaded',
      directories: [
        {
          name: 'app',
          path: '/app',
          conversations: [{ sessionId: 's1', title: 'Fix', agentId: 1, updatedAt: 1 }],
        },
      ],
    } as unknown as ServerMessage;
    transport.handlers.forEach((handler) => handler(listing));
    expect(store.getNames().titles).toEqual({ 1: 'Fix' });
    expect(onNames).toHaveBeenCalledTimes(2);
    // The same titles again change nothing.
    transport.handlers.forEach((handler) => handler(listing));
    expect(onNames).toHaveBeenCalledTimes(2);
  });

  it('passes a rename to the host’s handler, while there is one', () => {
    const store = createExtensionStore(fakeTransport());
    const anchor = {} as HTMLElement;
    store.requestRename(1, anchor);
    const handler = vi.fn();
    store.api.setRenameHandler(handler);
    expect(store.getNames().canRename).toBe(true);
    store.requestRename(2, anchor);
    expect(handler).toHaveBeenCalledWith(2, anchor);
    store.api.setRenameHandler(null);
    expect(store.getNames().canRename).toBe(false);
  });
  it('keeps the host’s card badges, and tells only badge readers', () => {
    const store = createExtensionStore(fakeTransport());
    const onBadges = vi.fn();
    const onNames = vi.fn();
    const onState = vi.fn();
    store.subscribeCardBadges(onBadges);
    store.subscribeNames(onNames);
    store.api.subscribe(onState);
    expect(store.getCardBadges()).toEqual({});

    const sent = { 1: { pages: 2 } };
    store.api.setCardBadges(sent);
    expect(store.getCardBadges()).toEqual({ 1: { pages: 2 } });
    // A copy: the host changing its object later doesn't reach the cards.
    expect(store.getCardBadges()).not.toBe(sent);
    expect(onBadges).toHaveBeenCalledTimes(1);
    expect(onNames).not.toHaveBeenCalled();
    expect(onState).not.toHaveBeenCalled();

    // Each call replaces the last.
    store.api.setCardBadges({ 2: { browserBusy: true } });
    expect(store.getCardBadges()).toEqual({ 2: { browserBusy: true } });
    expect(onBadges).toHaveBeenCalledTimes(2);
  });
});
