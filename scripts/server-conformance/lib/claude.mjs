// 假的 Claude Code 資料：對話紀錄（JSONL）的記錄、hook 腳本會 POST 的事件內容。
// 格式照 server 的解析程式（crates/server/src/transcript/parser.rs、hooks/claude/mod.rs 的 normalize_hook_event）
// 以及 Claude Code 實際寫出的欄位。
import fs from 'node:fs';
import path from 'node:path';

import { postJson } from './http.mjs';
import { claudeProjectSlug } from './normalize.mjs';

/** 時間欄位寫死：server 不看它，但寫死才不會讓紀錄每次不一樣 */
const FIXED_TIMESTAMP = '2026-01-01T00:00:00.000Z';
const MODEL = 'claude-opus-4-5';

/** ~/.claude/projects/<slug>/：Claude 依工作資料夾存對話紀錄的地方 */
export function projectDirFor({ home, cwd }) {
  return path.join(home, '.claude', 'projects', claudeProjectSlug(cwd));
}

export function transcriptPathFor({ home, cwd, sessionId }) {
  return path.join(projectDirFor({ home, cwd }), `${sessionId}.jsonl`);
}

/** 一個 session 的紀錄產生器：每個函式回傳一筆記錄（物件） */
export function records({ sessionId, cwd }) {
  const base = { sessionId, cwd, timestamp: FIXED_TIMESTAMP, version: '2.1.0' };
  return {
    userPrompt: (text) => ({ ...base, type: 'user', message: { role: 'user', content: text } }),
    lastPrompt: (text) => ({ type: 'last-prompt', lastPrompt: text, sessionId }),
    aiTitle: (text) => ({ type: 'ai-title', aiTitle: text, sessionId }),
    assistantText: (text, usage) => ({
      ...base,
      type: 'assistant',
      message: { role: 'assistant', model: MODEL, content: [{ type: 'text', text }], ...(usage ? { usage } : {}) },
    }),
    toolUse: ({ id, name, input, usage }) => ({
      ...base,
      type: 'assistant',
      message: {
        role: 'assistant',
        model: MODEL,
        content: [{ type: 'tool_use', id, name, input }],
        ...(usage ? { usage } : {}),
      },
    }),
    toolResult: ({ id, content = 'ok' }) => ({
      ...base,
      type: 'user',
      message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content }] },
    }),
    turnDuration: (durationMs = 1234) => ({ ...base, type: 'system', subtype: 'turn_duration', durationMs }),
    /** 子 agent（Task／Agent 工具）的進度：裡面包著子 agent 自己的 assistant／user 記錄 */
    subagentToolUse: ({ parentId, id, name, input }) => ({
      ...base,
      type: 'progress',
      parentToolUseID: parentId,
      data: {
        type: 'agent_progress',
        message: { type: 'assistant', message: { role: 'assistant', content: [{ type: 'tool_use', id, name, input }] } },
      },
    }),
    subagentToolResult: ({ parentId, id }) => ({
      ...base,
      type: 'progress',
      parentToolUseID: parentId,
      data: {
        type: 'agent_progress',
        message: { type: 'user', message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content: 'ok' }] } },
      },
    }),
  };
}

/** usage 區塊：context 用量 = input + cache_creation + cache_read */
export function usage({ input = 0, cacheCreation = 0, cacheRead = 0, output = 10 }) {
  return {
    input_tokens: input,
    cache_creation_input_tokens: cacheCreation,
    cache_read_input_tokens: cacheRead,
    output_tokens: output,
  };
}

/** 在檔尾加幾筆記錄（Claude Code 一次寫一行、以 \n 結尾） */
export function appendRecords(file, list) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.appendFileSync(file, list.map((record) => `${JSON.stringify(record)}\n`).join(''));
}

/** 把檔案的修改時間設成 seconds 秒前（讓外部 session 掃描當它是舊檔、不收） */
export function backdate(file, seconds) {
  const when = new Date(Date.now() - seconds * 1000);
  fs.utimesSync(file, when, when);
}

/** hook 程式（pixel-agents-hook）收到什麼就原封 POST 到 /api/hooks/claude */
export function postHook({ server, event }) {
  return postJson({ port: server.port, path: '/api/hooks/claude', token: server.token, json: event });
}

/** 狀態列橋接（claude-statusline）POST 的內容：rate_limits 與 context_window 都是 Claude 狀態列 JSON 的原欄位 */
export function postStatusLine({ server, body, token = server.token }) {
  return postJson({ port: server.port, path: '/api/usage/claude', token, json: body });
}

/** 依 Claude Code 的 hook 輸入格式組事件 */
export function hookEvents({ sessionId, transcriptPath, cwd }) {
  const base = { session_id: sessionId, transcript_path: transcriptPath, cwd };
  return {
    sessionStart: (source = 'startup') => ({ ...base, hook_event_name: 'SessionStart', source }),
    userPromptSubmit: (prompt) => ({ ...base, hook_event_name: 'UserPromptSubmit', prompt }),
    preToolUse: (toolName, toolInput) => ({
      ...base,
      hook_event_name: 'PreToolUse',
      tool_name: toolName,
      tool_input: toolInput,
    }),
    postToolUse: (toolName, toolInput) => ({
      ...base,
      hook_event_name: 'PostToolUse',
      tool_name: toolName,
      tool_input: toolInput,
      tool_response: { stdout: 'ok' },
    }),
    permissionRequest: (toolName, toolInput) => ({
      ...base,
      hook_event_name: 'PermissionRequest',
      tool_name: toolName,
      tool_input: toolInput,
    }),
    notification: (type, message) => ({
      ...base,
      hook_event_name: 'Notification',
      notification_type: type,
      message,
    }),
    subagentStart: (agentType) => ({ ...base, hook_event_name: 'SubagentStart', agent_type: agentType }),
    subagentStop: (agentType) => ({ ...base, hook_event_name: 'SubagentStop', agent_type: agentType }),
    stop: () => ({ ...base, hook_event_name: 'Stop', stop_hook_active: false }),
    sessionEnd: (reason) => ({ ...base, hook_event_name: 'SessionEnd', reason }),
  };
}

/**
 * requestDiagnostics 那一步的紀錄裡，fileSize／fileOffset 是對話紀錄的位元組數。紀錄的每一行都有家目錄的路徑，
 * 所以這兩個數字跟著這台機器暫存資料夾的長短變（換一台電腦錄就不一樣）。
 * 換成要驗證的兩件事：「跟磁碟上的檔案一樣大」「已經讀到檔尾」；對不上才留原本的數字，比對時就會跳出來。
 */
export function describeFileProgress(recorded) {
  const describeAgent = (agent) => {
    if (!agent.jsonlExists) return agent;
    const sizeOnDisk = fs.statSync(agent.jsonlFile).size;
    return {
      ...agent,
      fileSize: agent.fileSize === sizeOnDisk ? '<磁碟上的檔案大小>' : agent.fileSize,
      fileOffset: agent.fileOffset === agent.fileSize ? '<檔尾>' : agent.fileOffset,
    };
  };
  const describeMessage = (message) =>
    message?.type === 'agentDiagnostics' ? { ...message, agents: message.agents.map(describeAgent) } : message;
  return { ...recorded, sender: recorded.sender.map(describeMessage) };
}
