import { extensionStore } from '../extensionStore.js';
import { useDisplayNames } from '../hooks/useDisplayNames.js';

/**
 * The shown agent's name over its terminal; a press asks the host to rename
 * it (the host keeps the names, displayNames.ts). Only while the host renames
 * agents. Its class is the host page's handle on it (it hides it with the
 * top bar and lays its own buttons out beside it).
 */
export function AgentNameButton({ agentId }: { agentId: number }) {
  const names = useDisplayNames();
  if (!names.canRename) return null;
  const name = names.agents[agentId]?.name;
  return (
    <button
      type="button"
      className="pa-agent-name agent-name-button"
      data-testid="agent-name-button"
      data-empty={name ? 'false' : 'true'}
      title="幫這個 agent 取名字"
      onClick={(e) => {
        e.stopPropagation();
        extensionStore.requestRename(agentId, e.currentTarget);
      }}
    >
      {name ? `✎ ${name}` : '✎ 取名字'}
    </button>
  );
}
