import type { ReactNode } from 'react';
import { useEffect, useState } from 'react';

import type { Directory } from '../../../core/src/messages.js';
import { cardLabel } from '../displayNames.js';
import { useDisplayNames } from '../hooks/useDisplayNames.js';
import type { OfficeState } from '../office/engine/officeState.js';
import type { ToolActivity } from '../office/types.js';
import type { RepoLine } from '../offWork.js';
import { agentLines, foldersToCheck, uncommittedRepos } from '../offWork.js';
import { agentFolderOf, gitReader, isChatFolder } from '../workshopHost.js';
import { Button } from './ui/Button.js';
import { Modal } from './ui/Modal.js';

interface OffWorkListProps {
  officeState: OfficeState;
  agentTools: Record<number, ToolActivity[]>;
  directories: readonly Directory[];
}

const MEDALS = ['🥇', '🥈', '🥉'];

interface DayTally {
  total: number;
  busiest: { name: string; turns: number }[];
}

function todayTally(): DayTally | null {
  const host = window as { __paOfficeFun?: { todayTally?: () => DayTally | null } };
  return host.__paOfficeFun?.todayTally?.() ?? null;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mb-12">
      <h3 className="m-0 mb-2 text-sm text-status-permission">{title}</h3>
      {children}
    </section>
  );
}

function Row({ name, detail, title }: { name: string; detail: string; title?: string }) {
  return (
    <div className="flex justify-between gap-16" title={title}>
      <span className="min-w-0 overflow-hidden text-ellipsis whitespace-nowrap">{name}</span>
      <span className="shrink-0 max-w-[60%] overflow-hidden text-ellipsis whitespace-nowrap text-text-muted">
        {detail}
      </span>
    </div>
  );
}

function OffWorkList({ officeState, agentTools, directories }: OffWorkListProps) {
  const names = useDisplayNames();
  // null：還在查。沒有工坊（手機、分享連結）查不了 git，整段不出現
  const [repos, setRepos] = useState<RepoLine[] | null>(null);
  useEffect(() => {
    if (!gitReader) return;
    let isGone = false;
    const agentFolders = officeState
      .getCharacters()
      .filter((ch) => !ch.isSubagent)
      .flatMap((ch) => agentFolderOf(ch.id) ?? []);
    const folders = foldersToCheck({ directories, agentFolders, isChatFolder });
    void uncommittedRepos({ folders, git: gitReader }).then((found) => {
      if (!isGone) setRepos(found);
    });
    return () => {
      isGone = true;
    };
    // 打開時查一次就好，開著的時候資料夾清單或 agent 變了也不重查
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 打開時讀一次；沒有工坊、關掉了、今天還沒做完任何一輪都是 null
  const [tally] = useState(() => todayTally());
  const { waiting, running } = agentLines({
    characters: officeState.getCharacters(),
    tools: agentTools,
  });
  const nameOf = (agentId: number) => cardLabel({ agentId, names }).name;
  const isChecking = gitReader !== null && repos === null;
  const isAllClear = !isChecking && !repos?.length && !waiting.length && !running.length;

  return (
    <>
      {isChecking && (
        <Section title="還沒 commit">
          <span className="text-text-muted">查詢中…</span>
        </Section>
      )}
      {repos && repos.length > 0 && (
        <Section title="還沒 commit">
          {repos.map(({ name, path, changes }) => (
            <Row
              key={path}
              name={name}
              title={path}
              detail={changes === null ? '查不到 git 狀態' : `${changes} 個檔案`}
            />
          ))}
        </Section>
      )}
      {waiting.length > 0 && (
        <Section title="在等你回答">
          {waiting.map(({ id, detail }) => (
            <Row key={id} name={nameOf(id)} detail={detail} />
          ))}
        </Section>
      )}
      {running.length > 0 && (
        <Section title="還在跑（關燈後會繼續）">
          {running.map(({ id, detail }) => (
            <Row key={id} name={nameOf(id)} detail={detail} />
          ))}
        </Section>
      )}
      {tally && (
        <Section title={`今天的戰績：做完 ${tally.total} 輪 🎉`}>
          {tally.busiest.map(({ name, turns }, index) => (
            <Row key={name} name={`${MEDALS[index]} ${name}`} detail={`${turns} 輪`} />
          ))}
        </Section>
      )}
      {isAllClear && (
        <p className="m-0 my-16 text-center" data-testid="off-work-clear">
          都收好了，可以安心下班。
        </p>
      )}
    </>
  );
}

/** 關燈前的清單「走之前看一眼」：只列出來，不擋。 */
export function OffWorkDialog({
  isOpen,
  onStay,
  onLeave,
  ...list
}: OffWorkListProps & { isOpen: boolean; onStay: () => void; onLeave: () => void }) {
  return (
    <Modal isOpen={isOpen} onClose={onStay} title="走之前看一眼" className="w-[440px]">
      <div className="px-10 pt-6 pb-8">
        <OffWorkList {...list} />
        <div className="flex justify-end gap-8 mt-16">
          <Button onClick={onStay}>先不走</Button>
          <Button variant="accent" onClick={onLeave} autoFocus>
            關燈下班
          </Button>
        </div>
      </div>
    </Modal>
  );
}
