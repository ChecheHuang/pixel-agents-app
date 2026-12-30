// The workshop (the Tauri desktop app this UI ships in) exposes its Rust commands on the page.
// In a plain browser — the phone, a shared link — there is no host and these stay null, so a
// feature that needs one simply is not offered.

import type { GitReader } from './offWork.js';

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

const invoke: Invoke | null =
  (window as { __TAURI_INTERNALS__?: { invoke?: Invoke } }).__TAURI_INTERNALS__?.invoke ?? null;

/** 把工坊視窗叫到前面並開那個 agent（在彈出的辦公室視窗點人時，工坊可能縮著或被蓋住）。 */
export const showAgentInWorkshop: ((agentId: number) => void) | null = invoke
  ? (agentId) => void invoke('attention_show_main', { agentId })
  : null;

/** 彈出的辦公室視窗縮放時要維持的長寬比（寬 ÷ 高）。 */
export const lockOfficeWindowAspect: ((aspect: number) => void) | null = invoke
  ? (aspect) => void invoke('office_window_aspect', { aspect })
  : null;

/** The system's folder dialog; resolves null when cancelled. Null itself where there is no host. */
export const pickFolder: (() => Promise<string | null>) | null = invoke
  ? async () => ((await invoke('pick_folder')) as string | null) ?? null
  : null;

interface CharacterMakerScript {
  open: () => void;
  openImage: () => void;
}

/** 工坊的畫角色視窗（src/character-maker.js）；沒有工坊時是 null。 */
export const characterMaker: { draw: () => void; fromImage: () => void } | null = invoke
  ? {
      draw: () =>
        (window as { __paCharacterMaker?: CharacterMakerScript }).__paCharacterMaker?.open(),
      fromImage: () =>
        (window as { __paCharacterMaker?: CharacterMakerScript }).__paCharacterMaker?.openImage(),
    }
  : null;

/** 收下的圖片角色原圖（data URL），匯出分享用；沒有工坊時是 null。 */
export const exportImageCharacter: ((directory: string) => Promise<string>) | null = invoke
  ? async (directory) => (await invoke('character_export', { directory })) as string
  : null;

interface FolderPickerScript {
  createFolder?: () => Promise<{ path: string } | null>;
}

/** Ask where and what name, make the folder, and resolve its path (null when cancelled; rejects
 *  when it cannot be made). The dialogs are the workshop's own (its folder-picker script). */
export const createFolder: (() => Promise<string | null>) | null = invoke
  ? async () => {
      const app = (window as { __pixelAgentsApp?: FolderPickerScript }).__pixelAgentsApp;
      return (await app?.createFolder?.())?.path ?? null;
    }
  : null;

/** The workshop keeps each "new chat" in a folder of its own, registered like any other. Its
 *  chat-tools script tells them apart and lists them as one group; nowhere else has them. */
export const isChatFolder = (path: string): boolean =>
  (window as { __paIsChatFolder?: (path: string) => boolean }).__paIsChatFolder?.(path) ?? false;

/** The workshop's power-save switch (its ticker script): decorative animation holds still. */
export const isPowerSaving = (): boolean =>
  (window as { __paPowerSave?: { isOn: () => boolean } }).__paPowerSave?.isOn() ?? false;

/** Git status through the workshop's Rust commands; null where there is no host. */
export const gitReader: GitReader | null = invoke
  ? {
      status: (dir) =>
        invoke('git_status', { dir, known: null }) as ReturnType<GitReader['status']>,
      repos: (dir) => invoke('git_repos', { dir }) as ReturnType<GitReader['repos']>,
    }
  : null;

interface AgentFolderScript {
  launchedDirectoryOf?: (agentId: number) => string | null | undefined;
  directoryOf?: (agentId: number) => string | null;
}

/** The folder an agent works in, as the workshop's scripts know it; null when unknown. */
export const agentFolderOf = (agentId: number): string | null => {
  const app = (window as { __pixelAgentsApp?: AgentFolderScript }).__pixelAgentsApp;
  return app?.launchedDirectoryOf?.(agentId) ?? app?.directoryOf?.(agentId) ?? null;
};

/** True inside the workshop: the buttons whose menus its scripts own are drawn only there. */
export const isWorkshop = invoke !== null;
