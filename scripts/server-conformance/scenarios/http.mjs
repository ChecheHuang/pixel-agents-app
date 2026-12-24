// HTTP 端點：健康檢查、網頁檔案、SPA 後備、路徑穿越、hook 與用量端點的驗證。
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

import { postJson, rawRequest } from '../lib/http.mjs';

/** hook 端點的 body 上限（crates/server/src/core/constants.rs 的 MAX_HOOK_BODY_SIZE） */
const MAX_HOOK_BODY_BYTES = 65_536;
/** 放在家目錄裡的「秘密」：路徑穿越如果讀得到它就是漏洞 */
const SECRET_MARKER = 'conformance-secret-marker-7f3a';

function sha(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex');
}

/** 只留比對有意義的標頭：內容型別、快取、CORS */
function pickHeaders(headers) {
  const keep = ['content-type', 'cache-control', 'access-control-allow-origin', 'access-control-allow-credentials', 'vary'];
  return {
    ...Object.fromEntries(keep.filter((name) => headers[name] !== undefined).map((name) => [name, headers[name]])),
    hasEtag: headers.etag !== undefined,
    hasLastModified: headers['last-modified'] !== undefined,
  };
}

export default {
  name: 'http',
  description:
    'GET /api/health、首頁與素材檔、未知路徑回首頁（SPA 後備）、路徑穿越、POST /api/hooks/:id 與 /api/usage/:id 的權杖驗證與錯誤碼',
  async run(ctx) {
    const dirs = ctx.home();
    fs.writeFileSync(path.join(dirs.home, 'secret.txt'), SECRET_MARKER);
    const server = await ctx.start(dirs);
    const { port, token } = server;
    const get = (requestPath, headers) => rawRequest({ port, path: requestPath, headers });

    // ── 健康檢查 ──
    const health = await get('/api/health');
    const healthBody = JSON.parse(health.body.toString('utf8'));
    const healthRecord = {
      status: health.status,
      contentType: health.headers['content-type'],
      keys: Object.keys(healthBody).sort(),
      statusField: healthBody.status,
      uptimeIsNonNegativeInteger: Number.isInteger(healthBody.uptime) && healthBody.uptime >= 0,
      pidIsServerPid: healthBody.pid === server.pid,
    };

    // ── 網頁：首頁、首頁引用的素材、未知路徑 ──
    const index = await get('/');
    const indexHtml = index.body.toString('utf8');
    const indexHash = sha(index.body);
    // 首頁裡的路徑可能是相對的（./assets/…），先換成從根開始的路徑
    const absolute = (ref) => (ref ? new URL(ref, 'http://server/').pathname : null);
    const scriptSrc = absolute(indexHtml.match(/<script[^>]+src="([^"]+)"/)?.[1]);
    const styleHref = absolute(indexHtml.match(/<link[^>]+rel="stylesheet"[^>]+href="([^"]+)"/)?.[1]);
    const describe = async (requestPath, headers) => {
      const response = await get(requestPath, headers);
      const body = response.body.toString('utf8');
      return {
        status: response.status,
        headers: pickHeaders(response.headers),
        isIndexHtml: sha(response.body) === indexHash,
        leaksSecret: body.includes(SECRET_MARKER),
        empty: response.body.length === 0,
      };
    };
    const staticFiles = {
      '/': { ...(await describe('/')), looksLikeHtml: /^<!doctype html>/i.test(indexHtml.trim()) },
      '/index.html': await describe('/index.html'),
      '<首頁引用的 script>': scriptSrc ? await describe(scriptSrc) : null,
      '<首頁引用的 stylesheet>': styleHref ? await describe(styleHref) : null,
      '/assets/default-layout-1.json': await describe('/assets/default-layout-1.json'),
      '/favicon.ico': await describe('/favicon.ico'),
      '/some/client/route（SPA 後備）': await describe('/some/client/route'),
      '/missing.png（不存在的檔案）': await describe('/missing.png'),
      '/?token=<TOKEN>（首頁帶 token）': await describe(`/?token=${token}`),
      '/ 帶 Origin（CORS）': await describe('/', { Origin: 'http://example.com' }),
    };

    // ── 路徑穿越：不論回 404、400 還是首頁，都不能讀到家目錄裡的檔案 ──
    const traversal = {};
    for (const attempt of [
      '/../secret.txt',
      '/../../secret.txt',
      '/..%2f..%2fsecret.txt',
      '/%2e%2e/%2e%2e/secret.txt',
      '/assets/..%5c..%5c..%5csecret.txt',
      '/..\\..\\secret.txt',
      '/%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2fWindows/win.ini',
      '/assets/%252e%252e/%252e%252e/secret.txt',
    ]) {
      traversal[attempt] = await describe(attempt);
    }

    // ── hook 端點 ──
    const event = { session_id: 'conformance-unknown-session', hook_event_name: 'Stop' };
    const post = async ({ path: requestPath, auth, json, rawBody, contentType }) => {
      const response = await postJson({ port, path: requestPath, token: auth, json, rawBody, contentType });
      const text = response.body.toString('utf8');
      // 4xx 的 JSON 錯誤內容是框架自己的格式，Rust 不必一字不差；只比狀態碼與純文字回應
      return { status: response.status, body: response.status === 200 || response.status === 401 ? text : undefined };
    };
    const hooks = {
      '沒有 Authorization': await post({ path: '/api/hooks/claude', json: event }),
      '錯的 token': await post({ path: '/api/hooks/claude', auth: 'wrong-token', json: event }),
      '正確 token': await post({ path: '/api/hooks/claude', auth: token, json: event }),
      '正確 token、未知的 provider（codex）': await post({ path: '/api/hooks/codex', auth: token, json: event }),
      '正確 token、provider id 不合格式（Bad_Id）': await post({ path: '/api/hooks/Bad_Id', auth: token, json: event }),
      '正確 token、缺 session_id': await post({ path: '/api/hooks/claude', auth: token, json: { hook_event_name: 'Stop' } }),
      '正確 token、body 不是 JSON': await post({ path: '/api/hooks/claude', auth: token, rawBody: '{not json' }),
      '正確 token、body 超過 64KB': await post({
        path: '/api/hooks/claude',
        auth: token,
        json: { ...event, padding: 'x'.repeat(MAX_HOOK_BODY_BYTES) },
      }),
      'GET（方法不對）': await describe('/api/hooks/claude'),
    };

    // ── 用量端點（狀態列橋接用）──
    const usageBody = { rate_limits: { five_hour: { used_percentage: 10, resets_at: 1_900_000_000 } } };
    const usage = {
      '沒有 Authorization': await post({ path: '/api/usage/claude', json: usageBody }),
      '錯的 token': await post({ path: '/api/usage/claude', auth: 'wrong-token', json: usageBody }),
      '正確 token': await post({ path: '/api/usage/claude', auth: token, json: usageBody }),
      '正確 token、未知的 provider': await post({ path: '/api/usage/nope', auth: token, json: usageBody }),
      '正確 token、內容不合格式': await post({ path: '/api/usage/claude', auth: token, json: { hello: 1 } }),
    };

    return { health: healthRecord, staticFiles, traversal, hooks, usage };
  },
};
