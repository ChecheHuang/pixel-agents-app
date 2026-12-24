import { useState } from 'react';

import type { ProjectRoots } from '../hooks/useProjectRoots.js';
import { pickFolder } from '../workshopHost.js';
import { Button } from './ui/Button.js';

/** Settings: the folders whose git repositories join the folder list by themselves. */
export function ProjectRootsField({ roots, error, add, remove, rescan }: ProjectRoots) {
  const [draft, setDraft] = useState('');
  if (roots === null) return null;

  const addDraft = () => {
    const path = draft.trim();
    if (!path) return;
    add(path);
    setDraft('');
  };
  const browse = async () => {
    const picked = await pickFolder?.();
    if (picked) add(picked);
  };

  return (
    // data-pa-project-roots: how the workshop's settings-integration script files this row.
    <div
      data-testid="project-roots"
      data-pa-project-roots="true"
      className="flex flex-col gap-4 py-4 px-10"
    >
      <div className="flex items-center justify-between gap-8">
        <span
          className="text-sm"
          title="這些資料夾底下（最多 4 層）的 git 專案會自動列進資料夾清單"
        >
          自動偵測 git 專案
        </span>
        {roots.length > 0 && (
          <Button variant="ghost" size="sm" onClick={rescan}>
            重新掃描
          </Button>
        )}
      </div>
      {roots.map((root) => (
        <div key={root} className="flex items-center justify-between gap-8">
          <span
            className="min-w-0 text-xs text-text-muted overflow-hidden text-ellipsis whitespace-nowrap"
            title={root}
          >
            {root}
          </span>
          <Button
            variant="ghost"
            size="sm"
            className="shrink-0"
            aria-label={`不再偵測 ${root}`}
            onClick={() => remove(root)}
          >
            x
          </Button>
        </div>
      ))}
      {pickFolder ? (
        <Button variant="default" size="sm" className="self-start" onClick={() => void browse()}>
          加上層資料夾…
        </Button>
      ) : (
        <div className="flex items-center gap-4">
          <input
            type="text"
            value={draft}
            placeholder="上層資料夾的路徑"
            onChange={(e) => setDraft(e.target.value)}
            className="flex-1 min-w-0 text-xs py-2 px-4 bg-bg border-2 border-border rounded-none text-text"
          />
          <Button variant="default" size="sm" className="shrink-0" onClick={addDraft}>
            新增
          </Button>
        </div>
      )}
      {error !== null && (
        <div role="alert" className="text-xs text-danger">
          {error}
        </div>
      )}
    </div>
  );
}
