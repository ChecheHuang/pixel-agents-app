// /terminal/<agentId> 的用戶端：replay（第一則）、output、exit 三種 frame；送 input、resize。
import { connectWs } from './ws.mjs';

const DEFAULT_WAIT_MS = 15_000;
/** ANSI 控制碼（CSI、OSC）：比對畫面文字前先拿掉 */
const ANSI_PATTERN = /\x1b\[[0-9;?<=>]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[=>()][0-9A-Za-z]?/g;

export function stripAnsi(text) {
  return text.replace(ANSI_PATTERN, '');
}

/** 連上某個 agent 的終端機；回傳的 conn 多了 text()（目前收到的所有畫面文字，去掉控制碼） */
export async function attachTerminal({ server, agentId, token = server.token, host, origin, withToken = true }) {
  const query = withToken ? `?token=${encodeURIComponent(token)}` : '';
  const conn = await connectWs({ port: server.port, path: `/terminal/${agentId}${query}`, host, origin });
  conn.frames = () => conn.messages;
  conn.text = () =>
    stripAnsi(
      conn.messages
        .filter((frame) => frame?.type === 'replay' || frame?.type === 'output')
        .map((frame) => frame.data)
        .join(''),
    );
  conn.input = (data) => conn.send({ type: 'input', data });
  conn.resize = (cols, rows) => conn.send({ type: 'resize', cols, rows });
  return conn;
}

/** 等畫面文字（從第 fromFrame 則 frame 起）出現符合 pattern 的內容 */
export function waitForText(conn, pattern, { fromFrame = 0, timeoutMs = DEFAULT_WAIT_MS } = {}) {
  const textFrom = () =>
    stripAnsi(
      conn.messages
        .slice(fromFrame)
        .filter((frame) => frame?.type === 'replay' || frame?.type === 'output')
        .map((frame) => frame.data)
        .join(''),
    );
  return new Promise((resolve, reject) => {
    const check = () => {
      const text = textFrom();
      const match = typeof pattern === 'string' ? (text.includes(pattern) ? [pattern] : null) : text.match(pattern);
      if (!match) return false;
      clearTimeout(timer);
      off();
      resolve({ match, text });
      return true;
    };
    const timer = setTimeout(() => {
      off();
      reject(new Error(`終端機等不到 ${pattern}；目前畫面：${JSON.stringify(textFrom().slice(-300))}`));
    }, timeoutMs);
    const off = conn.onMessage(() => check());
    check();
  });
}

/** 等某種 frame（例如 exit） */
export function waitForFrame(conn, type, { timeoutMs = DEFAULT_WAIT_MS } = {}) {
  const found = conn.messages.find((frame) => frame?.type === type);
  if (found) return Promise.resolve(found);
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      off();
      reject(new Error(`終端機等不到 ${type} frame`));
    }, timeoutMs);
    const off = conn.onMessage((frame) => {
      if (frame?.type !== type) return;
      clearTimeout(timer);
      off();
      resolve(frame);
    });
  });
}

/** frame 型別序列，連續的 output 合成一個（output 怎麼切塊看 PTY，不是行為的一部分） */
export function frameShape(conn) {
  return conn.messages.reduce((shape, frame) => {
    const type = frame?.type ?? typeof frame;
    return shape[shape.length - 1] === type && type === 'output' ? shape : [...shape, type];
  }, []);
}
