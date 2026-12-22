// 最小的 WebSocket 用戶端（RFC 6455），直接走 TCP。
// 為什麼不用 Node 內建的 WebSocket 或 ws 套件：測試要能任意指定 Host、Origin，
// 甚至送出錯的 Host，瀏覽器式的 API 做不到；而且 Node 版 server 拆掉之後，
// pixel-agents/node_modules 也會跟著消失，harness 不能依賴它。
import crypto from 'node:crypto';
import net from 'node:net';

const OPCODE_CONTINUATION = 0x0;
const OPCODE_TEXT = 0x1;
const OPCODE_BINARY = 0x2;
const OPCODE_CLOSE = 0x8;
const OPCODE_PING = 0x9;
const OPCODE_PONG = 0xa;

/** 把一個 frame 編碼成 client→server 的格式（client 一定要 mask） */
function encodeFrame({ opcode, payload }) {
  const mask = crypto.randomBytes(4);
  const length = payload.length;
  const header =
    length < 126
      ? Buffer.from([0x80 | opcode, 0x80 | length])
      : length < 65536
        ? Buffer.concat([Buffer.from([0x80 | opcode, 0x80 | 126]), u16(length)])
        : Buffer.concat([Buffer.from([0x80 | opcode, 0x80 | 127]), u64(length)]);
  const masked = Buffer.from(payload.map((byte, i) => byte ^ mask[i % 4]));
  return Buffer.concat([header, mask, masked]);
}

function u16(n) {
  const b = Buffer.alloc(2);
  b.writeUInt16BE(n);
  return b;
}

function u64(n) {
  const b = Buffer.alloc(8);
  b.writeBigUInt64BE(BigInt(n));
  return b;
}

/** 從緩衝區切出一個完整 frame；不完整就回 null */
function decodeFrame(buffer) {
  if (buffer.length < 2) return null;
  const fin = (buffer[0] & 0x80) !== 0;
  const opcode = buffer[0] & 0x0f;
  const masked = (buffer[1] & 0x80) !== 0;
  const short = buffer[1] & 0x7f;
  const lengthBytes = short === 126 ? 2 : short === 127 ? 8 : 0;
  const maskBytes = masked ? 4 : 0;
  const headerLength = 2 + lengthBytes + maskBytes;
  if (buffer.length < headerLength) return null;
  const length =
    short === 126 ? buffer.readUInt16BE(2) : short === 127 ? Number(buffer.readBigUInt64BE(2)) : short;
  if (buffer.length < headerLength + length) return null;
  const raw = buffer.subarray(headerLength, headerLength + length);
  const payload = masked
    ? Buffer.from(raw.map((byte, i) => byte ^ buffer[2 + lengthBytes + (i % 4)]))
    : Buffer.from(raw);
  return { fin, opcode, payload, rest: buffer.subarray(headerLength + length) };
}

/** 握手回應的標頭（\r\n\r\n 之前）解析成 { status, headers } */
function parseHead(text) {
  const [statusLine, ...lines] = text.split('\r\n');
  const status = Number(statusLine.split(' ')[1]);
  const headers = Object.fromEntries(
    lines
      .filter((line) => line.includes(':'))
      .map((line) => [line.slice(0, line.indexOf(':')).trim().toLowerCase(), line.slice(line.indexOf(':') + 1).trim()]),
  );
  return { status, headers };
}

/**
 * 連上 ws://127.0.0.1:<port><path>。
 * host：Host 標頭（預設 127.0.0.1:<port>）；origin：有給才送 Origin。
 * 回傳的物件：
 *   - accepted：握手是否 101
 *   - httpStatus／httpBody：沒升級時的 HTTP 回應
 *   - messages：收到的文字訊息（已 JSON.parse，失敗就留字串），依抵達順序
 *   - closed：Promise<{ code, reason }>，server 關掉或連線斷掉時完成
 */
export function connectWs({ port, path, host, origin, timeoutMs = 10_000 }) {
  return new Promise((resolve, reject) => {
    const socket = net.connect({ host: '127.0.0.1', port });
    const key = crypto.randomBytes(16).toString('base64');
    const listeners = new Set();
    const conn = {
      accepted: false,
      httpStatus: 0,
      httpBody: '',
      messages: [],
      closeInfo: null,
      send: (value) => sendText(typeof value === 'string' ? value : JSON.stringify(value)),
      close: () => closeSocket(),
      onMessage: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      closed: null,
    };
    let resolveClosed;
    conn.closed = new Promise((r) => {
      resolveClosed = r;
    });
    let buffer = Buffer.alloc(0);
    let handshakeDone = false;
    let fragments = [];
    let fragmentOpcode = 0;
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new Error(`WebSocket ${path} 握手逾時`));
    }, timeoutMs);

    function sendText(text) {
      if (socket.destroyed) return;
      socket.write(encodeFrame({ opcode: OPCODE_TEXT, payload: Buffer.from(text, 'utf8') }));
    }

    function closeSocket() {
      if (socket.destroyed) return;
      socket.write(encodeFrame({ opcode: OPCODE_CLOSE, payload: u16(1000) }));
      socket.end();
    }

    function finishClose(info) {
      if (conn.closeInfo) return;
      conn.closeInfo = info;
      resolveClosed(info);
    }

    function deliver(text) {
      let value = text;
      try {
        value = JSON.parse(text);
      } catch {
        // 非 JSON 原樣保留
      }
      conn.messages.push(value);
      for (const listener of listeners) listener(value);
    }

    function handleFrame({ fin, opcode, payload }) {
      if (opcode === OPCODE_PING) {
        socket.write(encodeFrame({ opcode: OPCODE_PONG, payload }));
        return;
      }
      if (opcode === OPCODE_CLOSE) {
        const code = payload.length >= 2 ? payload.readUInt16BE(0) : 1005;
        const reason = payload.length > 2 ? payload.subarray(2).toString('utf8') : '';
        finishClose({ code, reason });
        socket.end();
        return;
      }
      if (opcode === OPCODE_TEXT || opcode === OPCODE_BINARY) {
        fragments = [payload];
        fragmentOpcode = opcode;
      } else if (opcode === OPCODE_CONTINUATION) {
        fragments.push(payload);
      } else {
        return;
      }
      if (!fin) return;
      const whole = Buffer.concat(fragments);
      fragments = [];
      if (fragmentOpcode === OPCODE_TEXT) deliver(whole.toString('utf8'));
    }

    socket.on('connect', () => {
      const head = [
        `GET ${path} HTTP/1.1`,
        `Host: ${host ?? `127.0.0.1:${port}`}`,
        'Upgrade: websocket',
        'Connection: Upgrade',
        `Sec-WebSocket-Key: ${key}`,
        'Sec-WebSocket-Version: 13',
        ...(origin !== undefined ? [`Origin: ${origin}`] : []),
        '',
        '',
      ].join('\r\n');
      socket.write(head);
    });

    socket.on('data', (chunk) => {
      buffer = Buffer.concat([buffer, chunk]);
      if (!handshakeDone) {
        const end = buffer.indexOf('\r\n\r\n');
        if (end < 0) return;
        const { status, headers } = parseHead(buffer.subarray(0, end).toString('latin1'));
        buffer = buffer.subarray(end + 4);
        handshakeDone = true;
        clearTimeout(timer);
        conn.httpStatus = status;
        if (status !== 101) {
          // 沒升級：把剩下的內容當 HTTP body 收完再回傳
          const length = Number(headers['content-length'] ?? 0);
          const settle = () => {
            conn.httpBody = buffer.toString('utf8');
            finishClose({ code: null, reason: 'http' });
            socket.destroy();
            resolve(conn);
          };
          if (buffer.length >= length) settle();
          else socket.on('data', () => buffer.length >= length && settle());
          socket.on('end', settle);
          return;
        }
        conn.accepted = true;
        resolve(conn);
      }
      for (;;) {
        const frame = decodeFrame(buffer);
        if (!frame) break;
        buffer = frame.rest;
        handleFrame(frame);
      }
    });

    socket.on('error', (err) => {
      clearTimeout(timer);
      if (!handshakeDone) reject(err);
      finishClose({ code: 1006, reason: err.message });
    });
    socket.on('close', () => finishClose({ code: 1006, reason: 'socket closed' }));
  });
}
