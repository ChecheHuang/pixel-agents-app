import { useEffect, useState } from 'react';

import { transport } from '../transport/index.js';

export interface ProjectRoots {
  /** Folders whose git repositories are listed automatically; null until the server says
   *  (it only tells an office that may change them). */
  roots: string[] | null;
  /** Why the last change was refused, or null. */
  error: string | null;
  add: (path: string) => void;
  remove: (path: string) => void;
  rescan: () => void;
}

const add = (path: string) => transport.send({ type: 'addProjectRoot', path });
const remove = (path: string) => transport.send({ type: 'removeProjectRoot', path });
const rescan = () => transport.send({ type: 'rescanProjects' });

export function useProjectRoots(): ProjectRoots {
  const [state, setState] = useState<Pick<ProjectRoots, 'roots' | 'error'>>({
    roots: null,
    error: null,
  });
  useEffect(
    () =>
      transport.onMessage((msg) => {
        if (msg.type !== 'projectRootsLoaded') return;
        setState({ roots: msg.roots, error: msg.error ?? null });
      }),
    [],
  );
  return { ...state, add, remove, rescan };
}
