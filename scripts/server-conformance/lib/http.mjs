// 原始 HTTP/1.1 請求：路徑原封不動送出（測路徑穿越時 fetch 會先把 ../ 正規化掉，不能用）。
import net from 'node:net';

const RESPONSE_TIMEOUT_MS = 10_000;

/** chunked 編碼解回原始 body */
function decodeChunked(buffer) {
  const parts = [];
  let offset = 0;
  for (;;) {
    const lineEnd = buffer.indexOf('\r\n', offset);
    if (lineEnd < 0) break;
    const size = parseInt(buffer.subarray(offset, lineEnd).toString('latin1'), 16);
    if (!Number.isFinite(size) || size === 0) break;
    parts.push(buffer.subarray(lineEnd + 2, lineEnd + 2 + size));
    offset = lineEnd + 2 + size + 2;
  }
  return Buffer.concat(parts);
}

/**
 * 送一個請求，等 server 關連線後回 { status, headers, body(Buffer) }。
 * 一律 Connection: close，所以讀到 EOF 就是整個回應。
 */
export function rawRequest({ port, method = 'GET', path, headers = {}, body }) {
  return new Promise((resolve, reject) => {
    const socket = net.connect({ host: '127.0.0.1', port });
    const payload = body === undefined ? null : Buffer.isBuffer(body) ? body : Buffer.from(body, 'utf8');
    const allHeaders = {
      Host: `127.0.0.1:${port}`,
      Connection: 'close',
      ...(payload ? { 'Content-Length': String(payload.length) } : {}),
      ...headers,
    };
    const chunks = [];
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error(`HTTP ${method} ${path} 逾時`));
    }, RESPONSE_TIMEOUT_MS);
    socket.on('connect', () => {
      const head = [
        `${method} ${path} HTTP/1.1`,
        ...Object.entries(allHeaders).map(([name, value]) => `${name}: ${value}`),
        '',
        '',
      ].join('\r\n');
      socket.write(head);
      if (payload) socket.write(payload);
    });
    socket.on('data', (chunk) => chunks.push(chunk));
    socket.on('error', (err) => {
      clearTimeout(timer);
      reject(err);
    });
    socket.on('close', () => {
      clearTimeout(timer);
      const all = Buffer.concat(chunks);
      const end = all.indexOf('\r\n\r\n');
      if (end < 0) {
        resolve({ status: 0, headers: {}, body: Buffer.alloc(0) });
        return;
      }
      const [statusLine, ...lines] = all.subarray(0, end).toString('latin1').split('\r\n');
      const responseHeaders = Object.fromEntries(
        lines.map((line) => [line.slice(0, line.indexOf(':')).trim().toLowerCase(), line.slice(line.indexOf(':') + 1).trim()]),
      );
      const rest = all.subarray(end + 4);
      const responseBody = /chunked/i.test(responseHeaders['transfer-encoding'] ?? '') ? decodeChunked(rest) : rest;
      resolve({ status: Number(statusLine.split(' ')[1]), headers: responseHeaders, body: responseBody });
    });
  });
}

/** POST JSON（hook／usage 端點用），模仿 hook 腳本送的標頭 */
export function postJson({ port, path, token, json, rawBody, contentType = 'application/json' }) {
  return rawRequest({
    port,
    method: 'POST',
    path,
    headers: {
      'Content-Type': contentType,
      ...(token !== undefined ? { Authorization: `Bearer ${token}` } : {}),
    },
    body: rawBody ?? JSON.stringify(json),
  });
}
