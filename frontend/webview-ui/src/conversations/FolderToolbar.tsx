import { PixelIcon, type PixelIconName } from '../components/ui/PixelIcon.js';
import type { FolderSort } from './folderGroups.js';

interface FolderToolbarProps {
  count: number;
  sort: FolderSort;
  onSort: (sort: FolderSort) => void;
  /** Every tag in use. */
  tags: string[];
  /** The tag the list is narrowed to, or null. */
  tag: string | null;
  onTag: (tag: string | null) => void;
  isTagRowOpen: boolean;
  onToggleTagRow: () => void;
  /** The filter text, or null while the field is shut. */
  query: string | null;
  onQuery: (query: string | null) => void;
  isAddOpen: boolean;
  onAdd: () => void;
  /** The ways to add a folder, shown under the heading while `isAddOpen`. */
  addOptions: Array<{ label: string; onPress: () => void }>;
  onCollapseAll: () => void;
}

/** The folder panel's heading: how many folders, and what can be done with the list. */
export function FolderToolbar({
  count,
  sort,
  onSort,
  tags,
  tag,
  onTag,
  isTagRowOpen,
  onToggleTagRow,
  query,
  onQuery,
  isAddOpen,
  onAdd,
  addOptions,
  onCollapseAll,
}: FolderToolbarProps) {
  return (
    <div data-testid="folder-toolbar" className="shrink-0 pt-8 pb-4">
      <div className="flex items-center justify-between gap-8 pl-10 pr-6">
        <h3 className="m-0 text-2xs font-normal tracking-wider text-text-muted whitespace-nowrap">
          資料夾（{count}）
        </h3>
        <div className="flex items-center">
          <ToolButton icon="save" label="新增資料夾到清單" isOn={isAddOpen} onPress={onAdd} />
          <ToolButton
            icon="tag"
            label="依標籤篩選"
            isOn={isTagRowOpen || tag !== null}
            onPress={onToggleTagRow}
          />
          <ToolButton
            icon="sort"
            label={
              sort === 'name'
                ? '目前依名稱排序，按一下改成最近使用'
                : '目前依最近使用排序，按一下改成名稱'
            }
            isOn={sort === 'recent'}
            onPress={() => onSort(sort === 'name' ? 'recent' : 'name')}
          />
          <ToolButton
            icon="search"
            label="搜尋資料夾"
            isOn={query !== null}
            onPress={() => onQuery(query === null ? '' : null)}
          />
          <ToolButton icon="collapse" label="全部收合" onPress={onCollapseAll} />
        </div>
      </div>
      {isAddOpen && (
        <div data-testid="folder-add" className="flex flex-col mt-4 mx-8 border-2 border-border">
          {addOptions.map(({ label, onPress }) => (
            <button
              key={label}
              type="button"
              onClick={onPress}
              className="py-4 px-8 bg-transparent border-none rounded-none cursor-pointer text-left text-sm text-text hover:bg-btn-bg"
            >
              {label}
            </button>
          ))}
        </div>
      )}
      {query !== null && (
        <input
          type="text"
          autoFocus
          value={query}
          placeholder="資料夾名稱或路徑"
          aria-label="搜尋資料夾"
          onChange={(e) => onQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Escape') return;
            e.stopPropagation();
            onQuery(null);
          }}
          className="block box-border mt-4 mx-8 w-[calc(100%-16px)] py-2 px-6 text-sm bg-bg-dark border-2 border-border rounded-none text-text"
        />
      )}
      {isTagRowOpen && (
        <div data-testid="folder-tags" className="flex flex-wrap gap-4 pt-4 px-8">
          {tags.length === 0 ? (
            <span className="text-xs text-text-muted">
              還沒有標籤：在資料夾上按右鍵 →「編輯標籤」
            </span>
          ) : (
            [null, ...tags].map((option) => (
              <button
                key={option ?? ''}
                type="button"
                aria-pressed={tag === option}
                onClick={() => onTag(option)}
                className={`py-1 px-6 text-xs border-2 rounded-none cursor-pointer ${
                  tag === option
                    ? 'bg-accent border-accent text-text'
                    : 'bg-transparent border-border text-text-muted hover:text-text'
                }`}
              >
                {option ?? '全部'}
              </button>
            ))
          )}
        </div>
      )}
    </div>
  );
}

function ToolButton({
  icon,
  label,
  isOn,
  onPress,
}: {
  icon: PixelIconName;
  label: string;
  /** For a toggle: whether it is on. */
  isOn?: boolean;
  onPress: () => void;
}) {
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      aria-pressed={isOn}
      onClick={onPress}
      className={`flex items-center justify-center w-24 h-24 p-0 border-none rounded-none cursor-pointer hover:bg-btn-bg hover:text-text ${
        isOn ? 'bg-active-bg text-text' : 'bg-transparent text-text-muted'
      }`}
    >
      <PixelIcon name={icon} />
    </button>
  );
}
