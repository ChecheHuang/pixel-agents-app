// 「走之前看一眼」的清單：還沒 commit 的資料夾、在等使用者的 agent、還在跑的 agent。純計算；git 由外面傳進來。

import type { Directory } from '../../core/src/messages.js';
import { activityTextOf, waitingKindOf } from './office/agentActivity.js';
import type { Character, ToolActivity } from './office/types.js';

export interface AgentLine {
  id: number;
  detail: string;
}

const WAITING_TEXT = { question: '在問你問題', permission: '等你核准' } as const;
const HELPER_RUNNING_TEXT = '小幫手還在跑';

/** 主 agent 分成「在等你」與「還在跑」；都不是的（閒著）不列。 */
export function agentLines({
  characters,
  tools,
}: {
  characters: readonly Pick<
    Character,
    'id' | 'isActive' | 'isSubagent' | 'parentAgentId' | 'bubbleType'
  >[];
  tools: Readonly<Record<number, readonly ToolActivity[]>>;
}): { waiting: AgentLine[]; running: AgentLine[] } {
  const busyParents = new Set(
    characters.filter((ch) => ch.isSubagent && ch.isActive).map((ch) => ch.parentAgentId),
  );
  const agents = characters
    .filter((ch) => !ch.isSubagent)
    .map(({ id, isActive, bubbleType }) => {
      const own = { tools: tools[id] ?? [], bubbleType };
      return { id, isActive, own, kind: waitingKindOf(own) };
    });
  return {
    waiting: agents.flatMap(({ id, kind }) => (kind ? [{ id, detail: WAITING_TEXT[kind] }] : [])),
    running: agents.flatMap(({ id, isActive, own, kind }) => {
      if (kind) return [];
      if (isActive) return [{ id, detail: activityTextOf({ ...own, isActive }) }];
      return busyParents.has(id) ? [{ id, detail: HELPER_RUNNING_TEXT }] : [];
    }),
  };
}

export interface Folder {
  name: string;
  path: string;
}

/** Windows 的路徑大小寫、斜線方向可能不同，其實是同一個資料夾。 */
const folderKey = (path: string): string =>
  path.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();

/** 同一個資料夾留前面那一筆（清單裡的名字比路徑最後一段好認）。 */
function uniqueByPath(folders: readonly Folder[]): Folder[] {
  const keys = folders.map(({ path }) => folderKey(path));
  return folders.filter((_, index) => keys.indexOf(keys[index]) === index);
}

/** 要看哪些資料夾：開著的 agent 所在的，加上清單裡的。自動找到但從沒在裡面開過 agent 的 repo、
 *  每段新對話自己的空資料夾不看，不然一按就是一長串跟今天無關的東西。 */
export function foldersToCheck({
  directories,
  agentFolders,
  isChatFolder,
}: {
  directories: readonly Directory[];
  agentFolders: readonly string[];
  isChatFolder: (path: string) => boolean;
}): Folder[] {
  const used = directories.filter(
    ({ source, lastUsed }) => source !== 'detected' || lastUsed !== undefined,
  );
  const open = agentFolders.map((path) => ({
    name: path.split(/[\\/]/).filter(Boolean).at(-1) ?? path,
    path,
  }));
  return uniqueByPath([...used.map(({ name, path }) => ({ name, path })), ...open]).filter(
    ({ path }) => !isChatFolder(path),
  );
}

export interface GitReader {
  /** 資料夾所在 repo 的狀態；不是 git 專案或查不到就丟出 Rust 給的訊息。 */
  status(dir: string): Promise<{ root: string; changes: readonly unknown[] }>;
  /** 資料夾底下的每個 repo；changes 是 null 表示那個 repo 查不到。 */
  repos(
    dir: string,
  ): Promise<ReadonlyArray<{ name: string; path: string; changes: number | null }>>;
}

/** 一個 repo 還沒 commit 的檔案數；null 是查不到。 */
export interface RepoLine extends Folder {
  changes: number | null;
}

/** git 對不在任何 repo 裡的資料夾回的訊息（src/git/mod.rs 的 NOT_A_REPOSITORY）。 */
const NOT_A_REPOSITORY = 'not a git repository';

async function reposIn({ folder, git }: { folder: Folder; git: GitReader }): Promise<RepoLine[]> {
  try {
    const { root, changes } = await git.status(folder.path);
    return [{ name: folder.name, path: root, changes: changes.length }];
  } catch (error) {
    if (!String(error).includes(NOT_A_REPOSITORY)) return [{ ...folder, changes: null }];
    // 資料夾本身不是 repo，底下可能放了好幾個；連這個都查不到就老實說查不到
    return git.repos(folder.path).then(
      (repos) => repos.map(({ name, path, changes }) => ({ name, path, changes })),
      () => [{ ...folder, changes: null }],
    );
  }
}

/** 同時最多查幾個資料夾：每個都要開一個 git 程序，一次全開會讓整台電腦頓一下。 */
const MAX_PARALLEL = 4;

/** 有改動沒 commit（或查不到）的 repo，照資料夾的順序，同一個 repo 只列一次。 */
export async function uncommittedRepos({
  folders,
  git,
}: {
  folders: readonly Folder[];
  git: GitReader;
}): Promise<RepoLine[]> {
  const found = new Array<RepoLine[]>(folders.length);
  const waiting = folders.map((folder, index) => ({ folder, index }));
  const work = async (): Promise<void> => {
    for (let next = waiting.shift(); next; next = waiting.shift()) {
      found[next.index] = await reposIn({ folder: next.folder, git });
    }
  };
  await Promise.all(Array.from({ length: MAX_PARALLEL }, work));
  const seen = new Set<string>();
  return found.flat().filter(({ path, changes }) => {
    const key = folderKey(path);
    if (seen.has(key) || changes === 0) return false;
    seen.add(key);
    return true;
  });
}
