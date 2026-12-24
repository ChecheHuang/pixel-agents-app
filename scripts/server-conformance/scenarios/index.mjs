// 情境清單：依這個順序執行；名稱就是 golden 檔名
import http from './http.mjs';
import startupFiles from './startup-files.mjs';
import wsAuth from './ws-auth.mjs';
import wsInitialBurst from './ws-initial-burst.mjs';
import wsMessages from './ws-messages.mjs';
import hooksInstaller from './hooks-installer.mjs';
import agentTranscript from './agent-transcript.mjs';
import agentHooks from './agent-hooks.mjs';
import terminal from './terminal.mjs';
import directoryPanel from './directory-panel.mjs';

export const scenarios = [http, startupFiles, wsAuth, wsInitialBurst, wsMessages, hooksInstaller, agentTranscript, agentHooks, terminal, directoryPanel];
