import { serverToken } from './serverToken.js';
import type { MessageTransport } from './types.js';
import { WebSocketTransport } from './webSocketTransport.js';

function createTransport(): MessageTransport {
  // Connect via WebSocket to the same host serving the SPA.
  // The server token rides the handshake query when this page was opened from
  // the tokened URL the CLI printed — that is what makes the session privileged
  // enough to approve a hook install (server/src/httpServer.ts). Without it the
  // socket still connects and the office still renders; only the hooks toggle
  // is refused (so is launching an agent or attaching to its terminal, which
  // read the same token from serverToken.ts). WebSocketTransport captures the
  // url once, so the token survives reconnects even if the address bar is later
  // cleared.
  const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const wsUrl = `${protocol}//${window.location.host}/ws${
    serverToken ? `?token=${encodeURIComponent(serverToken)}` : ''
  }`;
  const ws = new WebSocketTransport(wsUrl);
  ws.connect();
  return ws;
}

/** Singleton transport instance. Import this everywhere. */
export const transport: MessageTransport = createTransport();
export type { MessageTransport } from './types.js';
