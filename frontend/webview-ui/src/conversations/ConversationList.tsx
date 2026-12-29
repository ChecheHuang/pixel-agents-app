import type { ReactNode } from 'react';
import { Fragment, useEffect, useRef, useState, useSyncExternalStore } from 'react';

import type {
  Conversation,
  Directory,
  DirectoryConversations,
} from '../../../core/src/messages.js';
import type { TabStatus } from '../components/AgentCard.js';
import { CharacterMugShot } from '../components/CharacterMugShot.js';
import { STATUS_DOT } from '../components/statusDot.js';
import { PixelIcon } from '../components/ui/PixelIcon.js';
import { PixelText } from '../components/ui/PixelText.js';
import {
  CONVERSATION_EXPANDED_KEY,
  CONVERSATION_RECENT_FOLDED_KEY,
  CONVERSATION_UNFOLD_MS,
  CONVERSATIONS_PER_DIRECTORY,
  CONVERSATIONS_SHOW_MORE_STEP,
  FOLDER_LIT_MS,
  MUGSHOT_CROP_SIDE_PX,
  RECENT_CONVERSATIONS_COUNT,
} from '../constants.js';
import { rowTitle, rowWhere } from '../displayNames.js';
import { extensionStore } from '../extensionStore.js';
import { useDisplayNames } from '../hooks/useDisplayNames.js';
import { prefersReducedMotion } from '../hooks/usePresence.js';
import { isChatFolder } from '../workshopHost.js';
import { filterDirectories, groupByTag, sortDirectories, tagsOf } from './folderGroups.js';
import {
  groupKey,
  setCollapsedGroups,
  setFolderSort,
  unfoldGroupsOf,
  useFolderPrefs,
} from './folderPrefs.js';
import { FolderToolbar } from './FolderToolbar.js';
import { folderKey, getForgotten, subscribeForgotten } from './forgottenConversations.js';
import { recentAcross } from './recent.js';
import { timeAgo } from './timeAgo.js';
import { type ConversationLimits, useConversations } from './useConversations.js';

interface ConversationListProps {
  /** Whether it shows: the list is only fetched (and kept fresh) while it does. */
  open: boolean;
  /** A past conversation pressed: resume it. */
  onResume: (sessionId: string, directoryPath: string) => void;
  /** A running one pressed: go to its agent (as its card would). */
  onOpenAgent: (agentId: number) => void;
  /** A running conversation's status dot, the same as its agent card's. */
  statusFor: (agentId: number) => TabStatus | null;
  /** Rows sized for a finger (the phone's panel). */
  roomy?: boolean;
  /** Open the search over every conversation (or one Directory's). */
  onSearch?: (scope: ConversationSearchScope) => void;
  /** Manage the Directories here too (the desktop sidebar); without it they are only headers. */
  folders?: FolderPanel;
}

export interface FolderPanel {
  directories: Directory[];
  /** Add one by typing its path; the two below replace it where they exist. */
  onAdd: () => void;
  onPickExisting: (() => void) | null;
  onCreateNew: (() => void) | null;
  /** The folder just added (or added again): shown and lit up for a moment. */
  added: { path: string } | null;
  /** `added` has been shown: do not show it again when the sidebar reopens. */
  onAddedShown: () => void;
  onLaunch: (directory: Directory) => void;
}

/** Where a search looks: every Directory, or the one named. */
export interface ConversationSearchScope {
  directoryPath?: string;
  directoryName?: string;
}

/**
 * The recent conversations, shared by the desktop sidebar and the phone's
 * panel: first the newest across every Directory ("Recent", each with its
 * Directory's name), then each Directory's own last conversations under a
 * header that expands and collapses it (one open at a time, collapsed until
 * this viewer opens it; remembered per browser). Titled as the coding agent
 * titles them, each with a mug shot of the character its agent wore. One an
 * agent in the office is running shows its status dot, and pressing it goes
 * to that agent; pressing a past one resumes it.
 */
export function ConversationList({
  open,
  onResume,
  onOpenAgent,
  statusFor,
  roomy = false,
  onSearch,
  folders,
}: ConversationListProps) {
  /** What pressing a row does: a running one opens its agent, a past one resumes. */
  const press = (conversation: Conversation, directory: DirectoryConversations) => () =>
    conversation.agentId !== undefined
      ? onOpenAgent(conversation.agentId)
      : onResume(conversation.sessionId, directory.path);
  // Conversations per Directory beyond the default five ("Show more"):
  // forgotten when a section opens or shuts, and on reload.
  const [limits, setLimits] = useState<ConversationLimits>({});
  const list = useConversations(open, limits);
  // "最近" folds to its heading for a viewer who never uses it; remembered on this device.
  const [recentFolded, setRecentFolded] = useState(storedRecentFolded);
  const toggleRecent = () => {
    storeRecentFolded(!recentFolded);
    setRecentFolded(!recentFolded);
  };
  // One open at a time: opening a Directory shuts the one that was open.
  const [openPath, setOpenPath] = useState(storedOpenPath);
  const toggle = (path: string) => {
    const next = openPath === path ? null : path;
    storeOpenPath(next);
    setOpenPath(next);
    setLimits({});
  };
  const showMore = (path: string) =>
    setLimits((prev) => ({
      ...prev,
      [path]: (prev[path] ?? CONVERSATIONS_PER_DIRECTORY) + CONVERSATIONS_SHOW_MORE_STEP,
    }));

  // flex-1 even while empty: whatever sits below the list stays at the bottom.
  if (list === null || (list.directories.length === 0 && !folders)) {
    return (
      <p className="flex-1 m-0 px-10 py-8 text-sm text-text-muted">
        {list === null ? 'Loading…' : '還沒有資料夾。'}
      </p>
    );
  }
  const recent = recentAcross(list.directories, RECENT_CONVERSATIONS_COUNT);
  const now = list.receivedAt;
  const section = (directory: DirectoryConversations, folder?: FolderRowExtras) => (
    <DirectorySection
      directory={directory}
      expanded={openPath === directory.path}
      onToggle={() => toggle(directory.path)}
      now={now}
      press={press}
      statusFor={statusFor}
      roomy={roomy}
      onShowMore={() => showMore(directory.path)}
      onSearch={
        onSearch &&
        (() => onSearch({ directoryPath: directory.path, directoryName: directory.name }))
      }
      folder={folder}
    />
  );
  return (
    <div className="flex-1 min-h-0 quiet-scrollbar">
      {onSearch && <SearchField onPress={() => onSearch({})} roomy={roomy} />}
      <section data-testid="recent-conversations" className="pb-6 border-b-2 border-border">
        <SectionHeading
          folded={recentFolded}
          onToggle={toggleRecent}
          action={
            onSearch && recent.length > 0 && !recentFolded ? (
              <TextButton testId="conversations-see-all" onPress={() => onSearch({})}>
                查看全部
              </TextButton>
            ) : undefined
          }
        >
          最近
        </SectionHeading>
        <Unfold open={!recentFolded}>
          {recent.length === 0 ? (
            <p className="m-0 px-10 py-2 text-xs text-text-muted">沒有對話</p>
          ) : (
            recent.map(({ conversation, directory }) => (
              <ConversationRow
                key={conversation.sessionId}
                conversation={conversation}
                where={directory.name}
                onPress={press(conversation, directory)}
                statusFor={statusFor}
                now={now}
                roomy={roomy}
              />
            ))
          )}
        </Unfold>
      </section>
      {folders ? (
        <FolderSections
          folders={folders}
          listings={list.directories}
          section={section}
          onShutAll={() => openPath !== null && toggle(openPath)}
        />
      ) : (
        <>
          <SectionHeading>依資料夾</SectionHeading>
          {list.directories.map((directory) => (
            <Fragment key={directory.path}>{section(directory)}</Fragment>
          ))}
        </>
      )}
    </div>
  );
}

/**
 * The Directories as a list to manage: a toolbar (add, filter, sort, fold), then a section each,
 * grouped by tag once any has one. Everything is a direct child of the scroller, group headings
 * included: the workshop's chat-tools script lines up the chat folders among these siblings.
 */
function FolderSections({
  folders,
  listings,
  section,
  onShutAll,
}: {
  folders: FolderPanel;
  listings: DirectoryConversations[];
  section: (directory: DirectoryConversations, folder?: FolderRowExtras) => ReactNode;
  onShutAll: () => void;
}) {
  const { sort, collapsed } = useFolderPrefs();
  const [query, setQuery] = useState<string | null>(null);
  const [chosenTag, setChosenTag] = useState<string | null>(null);
  const [isTagRowOpen, setIsTagRowOpen] = useState(false);
  const [isAddOpen, setIsAddOpen] = useState(false);
  const [litPath, setLitPath] = useState<string | null>(null);
  // The folder just added keeps its launch button in view after the light fades: whoever adds a
  // folder most likely wants an agent in it, and the button otherwise shows only on hover.
  const [freshPath, setFreshPath] = useState<string | null>(null);
  const forgotten = useSyncExternalStore(subscribeForgotten, getForgotten);

  // Nothing may hide the folder that was just added: not a filter, not a folded group.
  const { added, onAddedShown } = folders;
  useEffect(() => {
    if (added === null) return;
    setQuery(null);
    setChosenTag(null);
    unfoldGroupsOf(folders.directories.find((directory) => directory.path === added.path));
    setLitPath(added.path);
    setFreshPath(added.path);
    onAddedShown();
    // Read once, when the folder arrives: the list itself changing is no reason to show it again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [added, onAddedShown]);
  useEffect(() => {
    if (litPath === null) return;
    const timer = setTimeout(() => setLitPath(null), FOLDER_LIT_MS);
    return () => clearTimeout(timer);
  }, [litPath]);

  const listingOf = new Map(listings.map((listing) => [listing.path, listing]));
  // Launches are only recorded since 0.10.20: before that, its newest conversation tells.
  const lastUsedOf = ({ path, lastUsed }: Directory) =>
    lastUsed ?? listingOf.get(path)?.conversations[0]?.updatedAt;
  const listed = folders.directories
    .filter((d) => !forgotten.folders.has(folderKey(d.path)))
    .map((directory) => ({ ...directory, lastUsed: lastUsedOf(directory) }));
  const chats = listed.filter((directory) => isChatFolder(directory.path));
  const projects = listed.filter((directory) => !isChatFolder(directory.path));
  const tags = tagsOf(projects);
  // The chosen tag may have just been taken off its last folder.
  const tag = chosenTag !== null && tags.includes(chosenTag) ? chosenTag : null;
  const isNarrowed = tag !== null || Boolean(query?.trim());
  const shown = sortDirectories({
    directories: filterDirectories({ directories: projects, query: query ?? '', tag }),
    sort,
  });
  const allGroups = groupByTag(shown);
  const groups = tag === null ? allGroups : allGroups.filter((group) => group.tag === tag);
  const toListing = (directory: Directory): DirectoryConversations => ({
    // A folder added a moment ago is not in the listing yet.
    ...(listingOf.get(directory.path) ?? { conversations: [] }),
    name: directory.name,
    path: directory.path,
  });
  const addOption = (label: string, add: (() => void) | null) =>
    add
      ? [
          {
            label,
            onPress: () => {
              setIsAddOpen(false);
              add();
            },
          },
        ]
      : [];
  const addOptions = [
    ...addOption('選電腦裡的資料夾…', folders.onPickExisting),
    ...addOption('建立新專案資料夾…', folders.onCreateNew),
  ];
  const toggleGroup = (key: string) =>
    setCollapsedGroups(
      collapsed.includes(key) ? collapsed.filter((other) => other !== key) : [...collapsed, key],
    );

  return (
    <>
      <FolderToolbar
        count={projects.length}
        sort={sort}
        onSort={setFolderSort}
        tags={tags}
        tag={tag}
        onTag={setChosenTag}
        isTagRowOpen={isTagRowOpen}
        onToggleTagRow={() => {
          setIsTagRowOpen(!isTagRowOpen);
          setChosenTag(null);
        }}
        query={query}
        onQuery={setQuery}
        isAddOpen={isAddOpen}
        onAdd={() => (addOptions.length > 0 ? setIsAddOpen(!isAddOpen) : folders.onAdd())}
        addOptions={addOptions}
        onCollapseAll={() => {
          onShutAll();
          if (tags.length > 0) setCollapsedGroups([...tags, null].map(groupKey));
        }}
      />
      {shown.length === 0 && (
        <p className="m-0 px-10 py-4 text-xs text-text-muted">
          {isNarrowed ? '沒有符合的資料夾' : '還沒有資料夾，按上面的存檔圖示加一個。'}
        </p>
      )}
      {groups.map((group) => {
        const key = groupKey(group.tag);
        // A search looks inside folded groups too.
        const isFolded = tags.length > 0 && !isNarrowed && collapsed.includes(key);
        return (
          <Fragment key={key}>
            {tags.length > 0 && (
              <button
                type="button"
                data-testid="folder-group"
                aria-expanded={!isFolded}
                onClick={() => toggleGroup(key)}
                className="w-full flex items-center gap-6 px-10 py-3 bg-transparent border-none rounded-none cursor-pointer text-left text-xs text-text-muted hover:text-text"
              >
                <PixelIcon name={isFolded ? 'next' : 'down'} scale={1} />
                <span className="min-w-0 overflow-hidden text-ellipsis whitespace-nowrap">
                  {group.tag ?? '其他'}（{group.directories.length}）
                </span>
              </button>
            )}
            {!isFolded &&
              group.directories.map((directory) => (
                <Fragment key={directory.path}>
                  {section(toListing(directory), {
                    badge: SOURCE_BADGE[directory.source],
                    onLaunch: () => {
                      if (directory.path === freshPath) setFreshPath(null);
                      folders.onLaunch(directory);
                    },
                    isGrouped: tags.length > 0,
                    isLit: directory.path === litPath,
                    isFresh: directory.path === freshPath,
                  })}
                </Fragment>
              ))}
          </Fragment>
        );
      })}
      {!isNarrowed &&
        chats.map((directory) => (
          <Fragment key={directory.path}>{section(toListing(directory))}</Fragment>
        ))}
    </>
  );
}

/** Where a folder the user did not add comes from. */
const SOURCE_BADGE: Record<Directory['source'], string | undefined> = {
  user: undefined,
  host: '啟動',
  detected: 'git',
};

/** Looks like a search field; pressing it opens the search (ConversationSearch). */
function SearchField({ onPress, roomy }: { onPress: () => void; roomy: boolean }) {
  return (
    <div className="px-8 pt-8">
      <button
        type="button"
        data-testid="conversations-search"
        onClick={onPress}
        className={`w-full flex items-center gap-6 px-6 ${roomy ? 'py-6' : 'py-3'} bg-bg-dark border-2 border-border rounded-none cursor-text text-left text-sm text-text-muted hover:border-accent`}
      >
        <PixelIcon name="search" scale={1} />
        搜尋對話
      </button>
    </div>
  );
}

/** A small text-only button (a heading's "See all", a section's "Show 5 more"). */
function TextButton({
  children,
  onPress,
  testId,
}: {
  children: string;
  onPress: () => void;
  testId?: string;
}) {
  return (
    <button
      type="button"
      data-testid={testId}
      onClick={onPress}
      className="shrink-0 px-2 bg-transparent border-none rounded-none cursor-pointer text-2xs text-text-muted hover:text-text normal-case tracking-normal"
    >
      {children}
    </button>
  );
}

/** A group's label: small, muted, uppercase-spaced, above its rows; an
 *  `action` (a "See all") at its other end. */
function SectionHeading({
  children,
  action,
  folded,
  onToggle,
}: {
  children: string;
  action?: ReactNode;
  /** With `onToggle`: the heading is a button that folds its section. */
  folded?: boolean;
  onToggle?: () => void;
}) {
  return (
    <div className="flex items-baseline justify-between gap-8 pl-10 pr-8 pt-10 pb-4">
      <h3 className="m-0 text-2xs font-normal tracking-wider uppercase text-text-muted">
        {onToggle ? (
          <button
            type="button"
            data-testid="section-fold"
            aria-expanded={!folded}
            title={folded ? '展開' : '收起'}
            onClick={onToggle}
            className="m-0 p-0 bg-transparent border-0 rounded-none cursor-pointer text-inherit tracking-inherit uppercase hover:text-text"
            style={{ font: 'inherit' }}
          >
            {`${folded ? '▸' : '▾'} ${children}`}
          </button>
        ) : (
          children
        )}
      </h3>
      {action}
    </div>
  );
}

function storedRecentFolded(): boolean {
  try {
    return localStorage.getItem(CONVERSATION_RECENT_FOLDED_KEY) === '1';
  } catch {
    return false;
  }
}

function storeRecentFolded(folded: boolean): void {
  try {
    localStorage.setItem(CONVERSATION_RECENT_FOLDED_KEY, folded ? '1' : '0');
  } catch {
    // Not remembered; it still folds.
  }
}

/** The open Directory, stored as `[path]` (or `[]`). */
function storedOpenPath(): string | null {
  try {
    const raw = JSON.parse(localStorage.getItem(CONVERSATION_EXPANDED_KEY) ?? '[]') as unknown;
    const paths = Array.isArray(raw) ? raw.filter((p): p is string => typeof p === 'string') : [];
    return paths[0] ?? null;
  } catch {
    return null;
  }
}

function storeOpenPath(path: string | null): void {
  try {
    localStorage.setItem(CONVERSATION_EXPANDED_KEY, JSON.stringify(path === null ? [] : [path]));
  } catch {
    // Not remembered; it still expands and collapses.
  }
}

interface SectionProps {
  directory: DirectoryConversations;
  expanded: boolean;
  onToggle: () => void;
  now: number;
  press: (conversation: Conversation, directory: DirectoryConversations) => () => void;
  statusFor: ConversationListProps['statusFor'];
  roomy: boolean;
  /** Lists CONVERSATIONS_SHOW_MORE_STEP more of its conversations. */
  onShowMore: () => void;
  /** Opens the search on this Directory's conversations. */
  onSearch?: () => void;
  folder?: FolderRowExtras;
}

/** What the folder panel adds to a Directory's header. */
interface FolderRowExtras {
  badge?: string;
  onLaunch: () => void;
  /** Under a tag's heading: indented. */
  isGrouped: boolean;
  /** Just added: scrolled to and lit up. */
  isLit: boolean;
  /** Just added and not launched into yet: its launch button stays in view, with its name. */
  isFresh: boolean;
}

function DirectorySection({
  directory,
  expanded,
  onToggle,
  now,
  press,
  statusFor,
  roomy,
  onShowMore,
  onSearch,
  folder,
}: SectionProps) {
  const { conversations } = directory;
  const sectionRef = useRef<HTMLElement>(null);
  const isLit = folder?.isLit ?? false;
  useEffect(() => {
    if (isLit) sectionRef.current?.scrollIntoView({ block: 'nearest' });
  }, [isLit]);
  const empty = conversations.length === 0;
  const runningIds = conversations.flatMap((c) => (c.agentId !== undefined ? [c.agentId] : []));
  const running = runningIds.length > 0;
  const runningStatus = mostUrgent(runningIds.map(statusFor));
  const latest = empty ? undefined : Math.max(...conversations.map((c) => c.updatedAt));
  return (
    <section
      ref={sectionRef}
      className={`relative mb-2 mr-6 ${folder?.isGrouped ? 'ml-18' : 'ml-6'} ${folder?.isLit ? 'bg-active-bg' : ''}`}
    >
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={expanded}
        title={directory.path}
        className={`peer group w-full flex items-center gap-6 px-6 ${roomy ? 'py-6' : 'py-3'} border-2 rounded-none cursor-pointer text-left text-sm leading-tight ${
          expanded ? 'bg-btn-bg border-border' : 'bg-transparent border-transparent hover:bg-btn-bg'
        } ${empty ? 'text-text-muted' : 'text-text'}`}
      >
        <span
          className={`min-w-0 overflow-hidden text-ellipsis whitespace-nowrap ${
            directory.missing ? 'line-through text-text-muted' : ''
          }`}
        >
          {directory.name}
        </span>
        {directory.missing && (
          <span
            title="這個資料夾已經不在硬碟上（被刪掉或改名），可以按右鍵從清單移除"
            className="shrink-0 text-2xs text-status-error"
          >
            找不到
          </span>
        )}
        {folder?.badge && !directory.missing && (
          <span
            aria-hidden="true"
            className="shrink-0 px-2 text-2xs leading-none text-text-muted border border-border"
          >
            {folder.badge}
          </span>
        )}
        <span
          className={`shrink-0 flex ${expanded ? 'text-accent' : 'text-text-muted group-hover:text-text'}`}
        >
          <PixelIcon name={expanded ? 'down' : 'next'} scale={1} />
        </span>
        {/* Like a row: a running agent's status dot, else how long ago the last one was. */}
        <RowTrail running={running} status={runningStatus} at={latest} now={now} push />
      </button>
      {folder && !directory.missing && (
        // Beside the header, not in it (a button cannot hold another); left of the "⋯" the
        // workshop hangs at the header's right end.
        <button
          type="button"
          data-testid="folder-launch"
          title={`在「${directory.name}」開新 agent`}
          aria-label={`在「${directory.name}」開新 agent`}
          onClick={folder.onLaunch}
          // Fresh: a row of its own under the header. The panel is too narrow for a named button
          // beside the folder's name.
          className={`flex items-center justify-center h-28 bg-btn-bg border rounded-none cursor-pointer text-text hover:bg-btn-hover ${
            folder.isFresh
              ? 'w-full mt-2 gap-4 px-6 border-accent text-xs leading-none'
              : 'absolute top-3 right-44 w-28 p-0 border-border opacity-0 peer-hover:opacity-100 hover:opacity-100 focus-visible:opacity-100'
          }`}
        >
          <PixelIcon name="plus" scale={1} />
          {folder.isFresh && <span>開 agent</span>}
        </button>
      )}
      <Unfold open={expanded}>
        {/* A rule along the bottom: where its drawer ends. */}
        {directory.conversations.length === 0 ? (
          <p className="m-0 px-10 py-4 border-b-2 border-border text-xs text-text-muted">
            沒有對話
          </p>
        ) : (
          <div className="py-2 border-b-2 border-border">
            {directory.conversations.map((conversation) => (
              <ConversationRow
                key={conversation.sessionId}
                conversation={conversation}
                onPress={press(conversation, directory)}
                statusFor={statusFor}
                now={now}
                roomy={roomy}
              />
            ))}
            {(directory.more || onSearch) && (
              <div className="flex items-center justify-between gap-8 pl-8 pr-6 pt-2 pb-2">
                {directory.more ? (
                  <TextButton testId="conversations-show-more" onPress={onShowMore}>
                    {`再顯示 ${CONVERSATIONS_SHOW_MORE_STEP} 筆`}
                  </TextButton>
                ) : (
                  <span />
                )}
                {onSearch && (
                  <TextButton testId="conversations-directory-search" onPress={onSearch}>
                    查看全部
                  </TextButton>
                )}
              </div>
            )}
          </div>
        )}
      </Unfold>
    </section>
  );
}

/**
 * Its children slide open and shut (a grid row growing from 0fr to 1fr, so
 * no height is measured). Shut, they are unmounted, once the fold has played.
 * Whatever is open on first render shows at once, without the slide.
 */
function Unfold({ open, children }: { open: boolean; children: ReactNode }) {
  const [mounted, setMounted] = useState(open);
  const [unfolded, setUnfolded] = useState(open);
  const instant = prefersReducedMotion();

  useEffect(() => {
    if (open) {
      setMounted(true);
      if (instant) {
        setUnfolded(true);
        return;
      }
      // One frame at 0fr first, or there is nothing to slide from.
      let second = 0;
      const first = requestAnimationFrame(() => {
        second = requestAnimationFrame(() => setUnfolded(true));
      });
      return () => {
        cancelAnimationFrame(first);
        cancelAnimationFrame(second);
      };
    }
    setUnfolded(false);
    if (instant) {
      setMounted(false);
      return;
    }
    const timer = setTimeout(() => setMounted(false), CONVERSATION_UNFOLD_MS);
    return () => clearTimeout(timer);
  }, [open, instant]);

  if (!mounted) return null;
  return (
    <div
      className="grid"
      style={{
        gridTemplateRows: unfolded ? '1fr' : '0fr',
        transition: instant ? 'none' : `grid-template-rows ${CONVERSATION_UNFOLD_MS}ms ease-out`,
      }}
    >
      <div className="min-h-0 overflow-hidden">{children}</div>
    </div>
  );
}

/** What the status dot reads out to a screen reader. */
const STATUS_LABEL: Record<TabStatus, string> = {
  idle: '閒置',
  working: '工作中',
  attention: '需要處理',
  disconnected: '已斷線',
};

/** The status that most needs the user, of several agents' (null: none known). */
const URGENCY: TabStatus[] = ['attention', 'disconnected', 'working', 'idle'];
function mostUrgent(statuses: Array<TabStatus | null>): TabStatus | null {
  return URGENCY.find((s) => statuses.includes(s)) ?? null;
}

export interface RowProps {
  conversation: Conversation;
  /** The Directory's name, shown under the title (the Recent section). */
  where?: string;
  onPress: () => void;
  statusFor: ConversationListProps['statusFor'];
  now: number;
  roomy: boolean;
}

export function ConversationRow({ conversation, where, onPress, statusFor, now, roomy }: RowProps) {
  const { title, updatedAt, palette, repeat, agentId } = conversation;
  const status = agentId !== undefined ? statusFor(agentId) : null;
  const names = useDisplayNames();
  // The name the user gave this conversation replaces its title; the title
  // stays reachable as the hover text.
  const shownTitle = rowTitle({ title, chosen: names.sessions[conversation.sessionId] });
  const shownWhere = rowWhere({ where, title });
  return (
    <button
      type="button"
      data-testid="conversation-row"
      ref={(row) => extensionStore.bindElement(row, { conversation, where })}
      onClick={onPress}
      title={agentId !== undefined ? `前往「${title}」` : `繼續「${title}」`}
      className={`w-full flex items-center gap-8 px-10 ${roomy ? 'py-8' : where ? 'py-3' : 'py-5'} bg-transparent border-none rounded-none cursor-pointer text-left text-text hover:bg-btn-bg`}
    >
      <span className="shrink-0 flex" style={{ width: MUGSHOT_CROP_SIDE_PX }}>
        {palette !== undefined ? (
          <CharacterMugShot palette={palette} repeat={repeat ?? 0} zoom={1} />
        ) : (
          // Never seen in the office: it gets a character when it resumes.
          <span
            aria-hidden="true"
            className="border-2 border-dashed border-border"
            style={{ width: MUGSHOT_CROP_SIDE_PX, height: MUGSHOT_CROP_SIDE_PX }}
          />
        )}
      </span>
      {/* leading-[1.3]: tight enough to keep the title by its Directory,
          loose enough that CJK glyphs of the two lines don't touch. */}
      <span className="flex-1 min-w-0 flex flex-col leading-[1.3]">
        <span
          className="text-sm overflow-hidden text-ellipsis whitespace-nowrap"
          title={shownTitle === title ? undefined : `對話：${title}`}
        >
          {shownTitle}
        </span>
        {shownWhere && (
          <span className="text-2xs text-text-muted overflow-hidden text-ellipsis whitespace-nowrap">
            {shownWhere}
          </span>
        )}
      </span>
      <RowTrail
        running={agentId !== undefined}
        status={status}
        at={updatedAt}
        now={now}
        testId="conversation-status"
      />
    </button>
  );
}

interface RowTrailProps {
  running: boolean;
  status: TabStatus | null;
  /** When it was last written (nothing shows without it). */
  at: number | undefined;
  now: number;
  /** Pushed to the row's end (the header's; a row's title already fills). */
  push?: boolean;
  /** The status dot's test id. */
  testId?: string;
}

/**
 * A row's end: running, its agent card's status colour in place of the time,
 * as a round dot (a square one reads as a stop button); else how long ago.
 */
function RowTrail({ running, status, at, now, push = false, testId }: RowTrailProps) {
  if (running) {
    return (
      <span
        data-testid={testId}
        aria-label={status ? STATUS_LABEL[status] : '執行中'}
        className={`shrink-0 flex ${push ? 'ml-auto ' : ''}mx-4 ${status ? STATUS_DOT[status] : 'text-text-muted'}`}
      >
        <PixelIcon name="dot" scale={1} />
      </span>
    );
  }
  if (at === undefined) return null;
  return (
    <PixelText
      text={timeAgo(at, now)}
      smaller
      className={`shrink-0 ${push ? 'ml-auto ' : ''}text-xs text-text-muted`}
    />
  );
}
