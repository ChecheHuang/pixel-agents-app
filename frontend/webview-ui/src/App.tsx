import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';

import { addHeadCharacter, previewHeadCharacter } from './characters/headCharacter.js';
import { CharactersView } from './characters/ui/CharactersView.js';
import {
  AddCharacterCard,
  ImageCards,
  ImagePreview,
  type ImageSelection,
} from './characters/ui/ImageCharacters.js';
import { AgentCardBar } from './components/AgentCardBar.js';
import { BottomToolbar } from './components/BottomToolbar.js';
import { ConnectionIndicator } from './components/ConnectionIndicator.js';
import { DebugView } from './components/DebugView.js';
import { DirectoryModal } from './components/DirectoryModal.js';
import { EditActionBar } from './components/EditActionBar.js';
import { LightSwitch } from './components/LightSwitch.js';
import { LoadingScene } from './components/LoadingScene.js';
import { LookPickerDialog } from './components/LookPickerDialog.js';
import { MigrationNotice } from './components/MigrationNotice.js';
import { OfficeWindow } from './components/OfficeWindow.js';
import { OffWorkDialog } from './components/OffWorkDialog.js';
import { SettingsModal } from './components/SettingsModal.js';
import { TerminalDrawer } from './components/TerminalDrawer.js';
import { TerminalHideRibbon } from './components/TerminalHideRibbon.js';
import { MobileZoomLevel, ZoomControls } from './components/ZoomControls.js';
import { CONVERSATION_SIDEBAR_WIDTH_PX, OFFICE_CANVAS_TEST_ID } from './constants.js';
import type { ConversationSearchScope } from './conversations/ConversationList.js';
import { ConversationSearch } from './conversations/ConversationSearch.js';
import { ConversationSidebar } from './conversations/ConversationSidebar.js';
import { useConversationSidebar } from './conversations/useConversationSidebar.js';
import { extensionStore } from './extensionStore.js';
import { useDirectoryEditor } from './hooks/useDirectoryEditor.js';
import { useEditorActions } from './hooks/useEditorActions.js';
import { useEditorKeyboard } from './hooks/useEditorKeyboard.js';
import { useExtensionMessages } from './hooks/useExtensionMessages.js';
import { useIsMobile } from './hooks/useIsMobile.js';
import { useKeyboardViewport } from './hooks/useKeyboardViewport.js';
import { useLaunchActions } from './hooks/useLaunchActions.js';
import { useLights } from './hooks/useLights.js';
import { popClass, usePresence } from './hooks/usePresence.js';
import { useProjectRoots } from './hooks/useProjectRoots.js';
import { useTerminalDrawer } from './hooks/useTerminalDrawer.js';
import { MobileMenu, MobileMenuButton } from './mobile/MobileMenu.js';
import { MobileShell } from './mobile/MobileShell.js';
import { useMobileMenu } from './mobile/useMobileMenu.js';
import { useMobileShell } from './mobile/useMobileShell.js';
import { MusicPlayer } from './music/MusicPlayer.js';
import { OfficeCanvas } from './office/components/OfficeCanvas.js';
import { ToolOverlay } from './office/components/ToolOverlay.js';
import { EditorState } from './office/editor/editorState.js';
import { EditorToolbar } from './office/editor/EditorToolbar.js';
import { exportLayoutToFile } from './office/layout/exportLayout.js';
import { isRotatable } from './office/layout/furnitureCatalog.js';
import { migrateLayoutColors } from './office/layout/layoutSerializer.js';
import { turnLightsOff, turnLightsOn } from './office/lights.js';
import { getOfficeState, officeStateRef } from './office/officeStateInstance.js';
import { overlayProjection } from './office/projection.js';
import { getPetCount } from './office/sprites/petSpriteData.js';
import { getLoadedCharacterCount } from './office/sprites/spriteData.js';
import { EditTool, type OfficeLayout, TILE_SIZE } from './office/types.js';
import { isE2E } from './runtime.js';
import { installTestHooks } from './testHooks.js';
import { transport } from './transport/index.js';
import { UsageBars } from './usage/UsageBars.js';
import { useUsageBridge } from './usage/useUsageBridge.js';
import { isWorkshop } from './workshopHost.js';

// Game state lives outside React — updated imperatively by message handlers
const editorState = new EditorState();

// Test-only observability hooks (message/sound logs, addAgent wrapper, selectAgent).
// Installed only under the e2e harness so they never patch prototypes or grow
// unbounded logs in a real user's session.
if (isE2E) installTestHooks(officeStateRef);

function App() {
  const editor = useEditorActions(getOfficeState, editorState);

  const isEditDirty = useCallback(
    () => editor.isEditMode && editor.isDirty,
    [editor.isEditMode, editor.isDirty],
  );

  const {
    agents,
    selectedAgent,
    agentTools,
    agentStatuses,
    usageLimited,
    agentSeenActivity,
    subagentTools,
    subagentCharacters,
    layoutReady,
    layoutWasReset,
    loadedAssets,
    directories,
    directoryRejection,
    directorySaved,
    directorySuggestions,
    agentDirectoryNames,
    externalAssetDirectories,
    extensionVersion,
    watchAllSessions,
    setWatchAllSessions,
    alwaysShowLabels,
    hooksInstalled,
    consentRequest,
    dismissConsentRequest,
    areaMappings,
    setAreaMappings,
    showAreas,
    setShowAreas,
    bypassPermissions,
    setBypassPermissions,
    showHostDirectories,
    setShowHostDirectories,
    officeReadOnly,
    terminalAvailable,
    terminalUnavailableReason,
    terminalAgentIds,
    cardAgents,
    saveCardOrder,
  } = useExtensionMessages(getOfficeState, editor.setLastSavedLayout, isEditDirty);
  const usage = useUsageBridge();
  const projectRoots = useProjectRoots();

  // Show migration notice once layout reset is detected
  const [migrationNoticeDismissed, setMigrationNoticeDismissed] = useState(false);
  const showMigrationNotice = layoutWasReset && !migrationNoticeDismissed;

  const [isSettingsOpen, setIsSettingsOpen] = useState(false);
  const toggleSettings = useCallback(() => setIsSettingsOpen((v) => !v), []);
  // The Layout editor's panel, kept on screen while it rolls shut.
  const editorPanel = usePresence(editor.isEditMode);
  const sidebar = useConversationSidebar(terminalAvailable, officeReadOnly);
  const { hasSidebar } = sidebar;
  // The phone menu (recent conversations + Settings).
  const menu = useMobileMenu();
  const [isCharactersOpen, setIsCharactersOpen] = useState(false);
  const openCharacters = useCallback(() => {
    setIsSettingsOpen(false);
    setIsCharactersOpen(true);
  }, []);
  const [imageSelection, setImageSelection] = useState<ImageSelection>(null);
  const closeCharacters = useCallback(() => {
    setIsCharactersOpen(false);
    setImageSelection(null);
  }, []);
  const showNewImageCharacter = useCallback(() => {
    setImageSelection('newest');
    openCharacters();
  }, [openCharacters]);
  const [isDebugMode, setIsDebugMode] = useState(false);
  const [alwaysShowOverlay, setAlwaysShowOverlay] = useState(false);

  // Mobile shell (phones, touch tablets): office and terminal as sliding
  // full-screen pages with the cards in a bottom bar. Desktop keeps the
  // right-docked drawer.
  const isMobile = useIsMobile();
  // Software keyboard: whether it is up (the key bar shows), and the height
  // to clamp the shell to so the terminal shrinks (and the PTY resizes)
  // instead of hiding its input line under the keys (iOS only — Android
  // resizes the layout viewport itself).
  const keyboard = useKeyboardViewport(isMobile);
  // The office's imperative character selection, mirrored into React so the
  // card bars can restyle the focused agent's card on canvas taps.
  const focusedAgentId = useSyncExternalStore(
    useCallback((onChange: () => void) => getOfficeState().subscribeSelection(onChange), []),
    () => getOfficeState().selectedAgentId,
  );

  // Standalone only: every input here stays false/empty under VS Code. Owns the
  // active tab on both shells; the desktop-only bits (isOpen, width, resize)
  // are simply unread on mobile, where the sliding track plays the drawer.
  const terminalDrawer = useTerminalDrawer({
    terminalAgentIds,
    getOfficeState,
    agentTools,
    agentStatuses,
    agentSeenActivity,
    besidePx: hasSidebar && sidebar.open ? CONVERSATION_SIDEBAR_WIDTH_PX : 0,
  });

  const { launch: launchIntoDirectory, resume: resumeAndFocus } = useLaunchActions(
    terminalDrawer.expectLaunch,
  );
  const mobileShell = useMobileShell({
    getOfficeState,
    terminalAgentIds,
    drawer: terminalDrawer,
    focusedAgentId,
    launchAgent: launchIntoDirectory,
  });

  // A launched or resumed agent comes in focused: once its terminal opens (the
  // pane and the active card already switch to it), select its character so
  // the office follows it and its card is tinted, and on the phone slide over
  // to it. Both are async — the server announces agentCreated, then
  // terminalSessionOpened — so the character exists by the time the drawer
  // reports the new pane. Only our own launches and resumes: the office is the
  // app's main screen, so a reload that re-announces live sessions must land
  // on the office.
  const { lastLaunched } = terminalDrawer;
  const { showTerminal: showMobileTerminal } = mobileShell;
  useEffect(() => {
    if (!lastLaunched) return;
    getOfficeState().selectAndFollow(lastLaunched.agentId);
    if (isMobile) showMobileTerminal();
    // Keyed on the launch alone: a later breakpoint change must not slide.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lastLaunched]);

  // The folder panel, whatever covers it: an open terminal folds the sidebar away.
  const { close: closeTerminal } = terminalDrawer;
  const { open: isSidebarOpen, toggle: toggleSidebar } = sidebar;
  const showFolders = useCallback(() => {
    closeTerminal();
    if (!isSidebarOpen) toggleSidebar();
  }, [closeTerminal, isSidebarOpen, toggleSidebar]);

  // 燈的開關：開著時先跳「走之前看一眼」，關著時直接開燈。
  const isLightsOff = useLights();
  const [isLeaving, setIsLeaving] = useState(false);
  const toggleLights = useCallback(() => {
    if (isLightsOff) turnLightsOn();
    else setIsLeaving(true);
  }, [isLightsOff]);

  // 換造型：哪個 agent 正在挑
  const [lookAgentId, setLookAgentId] = useState<number | null>(null);
  const applyLook = useCallback(
    (palette: number) => {
      if (lookAgentId === null) return;
      const office = getOfficeState();
      office.setAgentLook(lookAgentId, palette, 0);
      transport.send({ type: 'saveAgentSeats', seats: office.getPersistableSeats() });
      setLookAgentId(null);
    },
    [lookAgentId],
  );

  // 全員隨機換裝：角色夠用時不重複
  const shuffleLooks = useCallback(() => {
    const office = getOfficeState();
    const agents = Array.from(office.characters.values()).filter((ch) => !ch.isSubagent);
    const count = getLoadedCharacterCount();
    const deck = Array.from({ length: count }, (_, palette) => ({ palette, key: Math.random() }))
      .sort((a, b) => a.key - b.key)
      .map(({ palette }) => palette);
    agents.forEach((ch, i) => office.setAgentLook(ch.id, deck[i % deck.length], 0));
    transport.send({ type: 'saveAgentSeats', seats: office.getPersistableSeats() });
  }, []);

  // 資料夾固定角色：存進資料夾的預設角色，之後在那裡開的 agent 就穿它
  const [lookFolderPath, setLookFolderPath] = useState<string | null>(null);
  const lookFolder = directories.find((d) => d.path === lookFolderPath);
  const saveFolderLook = (characters: number[]) => {
    if (lookFolder)
      transport.send({
        type: 'saveDirectory',
        name: lookFolder.name,
        path: lookFolder.path,
        previousPath: lookFolder.path,
        characters,
        characterOrder: 'priority',
      });
    setLookFolderPath(null);
  };

  // Sync alwaysShowOverlay from persisted settings
  useEffect(() => {
    setAlwaysShowOverlay(alwaysShowLabels);
  }, [alwaysShowLabels]);

  const directoryEditor = useDirectoryEditor({
    directories,
    directoryRejection,
    directorySaved,
    areaMappings,
    setAreaMappings,
    getOfficeState,
  });

  // 側欄是 memo 的（ConversationSidebar）：給它的東西沒變就要是同一個物件。
  const {
    add: addDirectory,
    pickExisting: pickExistingDirectory,
    createNew: createNewDirectory,
    added: addedDirectory,
    clearAdded: clearAddedDirectory,
  } = directoryEditor;
  const folderPanel = useMemo(
    () => ({
      directories,
      onAdd: addDirectory,
      onPickExisting: pickExistingDirectory,
      onCreateNew: createNewDirectory,
      added: addedDirectory,
      onAddedShown: clearAddedDirectory,
      onLaunch: launchIntoDirectory,
    }),
    [
      directories,
      addDirectory,
      pickExistingDirectory,
      createNewDirectory,
      addedDirectory,
      clearAddedDirectory,
      launchIntoDirectory,
    ],
  );

  const handleToggleDebugMode = useCallback(() => setIsDebugMode((prev) => !prev), []);
  const handleToggleAlwaysShowOverlay = useCallback(() => {
    setAlwaysShowOverlay((prev) => {
      const newVal = !prev;
      transport.send({ type: 'setAlwaysShowLabels', enabled: newVal });
      return newVal;
    });
  }, []);

  const handleSelectAgent = useCallback((id: number) => {
    transport.send({ type: 'focusAgent', id });
  }, []);

  // The workshop installs the provider's hooks without asking: watching the agents it launches is
  // what it is for, and Settings can turn them off. Anywhere else (a phone, a shared link) nobody
  // is asked and nothing is installed; the server keeps the ask for the next client.
  useEffect(() => {
    if (!consentRequest) return;
    const { providerId } = consentRequest;
    if (isWorkshop) transport.send({ type: 'hooksConsentResponse', providerId, choice: 'install' });
    dismissConsentRequest(providerId);
  }, [consentRequest, dismissConsentRequest]);

  // The Settings surface renders one provider today; its checkbox binds to
  // the Claude row of the per-provider install-state map.
  const claudeHooksInstalled = hooksInstalled['claude'] === true;

  // Mutate Directory→Area mappings locally + send to server. Updates OfficeState in
  // the same tick so a follow-up agentCreated picks up the new mapping.
  const handleAreaMappingChange = useCallback(
    (directoryName: string, areaLabel: string, action: 'add' | 'remove') => {
      const current = areaMappings[directoryName] ?? [];
      let nextLabels: string[];
      if (action === 'add') {
        if (current.includes(areaLabel)) return;
        nextLabels = [...current, areaLabel];
      } else {
        nextLabels = current.filter((l) => l !== areaLabel);
      }
      const next = { ...areaMappings };
      if (nextLabels.length === 0) {
        delete next[directoryName];
      } else {
        next[directoryName] = nextLabels;
      }
      setAreaMappings(next);
      getOfficeState().setAreaMappings(next);
      transport.send({ type: 'saveAreaMappings', mappings: next });
    },
    [areaMappings, setAreaMappings],
  );

  // Toggle global Show Areas — persisted via setShowAreas message; runs server-
  // side through configPersistence.
  const onToggleShowAreas = useCallback(() => {
    const next = !showAreas;
    setShowAreas(next);
    transport.send({ type: 'setShowAreas', enabled: next });
  }, [showAreas, setShowAreas]);

  // When AREA_PAINT is active in the editor, force the overlay on even if the
  // user has toggled Show Areas off globally — they need to see what they're
  // editing. The selected area's overlay is alpha-bumped via activeAreaLabel.
  const isEditingAreas = editor.isEditMode && editorState.activeTool === EditTool.AREA_PAINT;
  const effectiveShowAreas = isEditingAreas || showAreas;
  const activeAreaLabel = isEditingAreas ? editor.selectedAreaLabel : null;

  // e2e: register the component-scoped editor-action drivers + the effective
  // show-areas gate on the test-hooks namespace (module-load installTestHooks
  // can't reach these React callbacks). The action drivers bypass canvas
  // pixel→tile geometry — the handlers still own undo/dirty/rebuild; for specs
  // that drive the real canvas gesture instead, getTileCenter projects a tile
  // to canvas CSS pixels with the renderer's own zoom + pan. Guarded on isE2E.
  useEffect(() => {
    if (!isE2E || typeof window === 'undefined') return;
    const hooks = (window.__pixelAgentsTestHooks ??= {});
    hooks.editorTileAction = (col, row) => editor.handleEditorTileAction(col, row);
    hooks.editorEraseAction = (col, row) => editor.handleEditorEraseAction(col, row);
    hooks.editorDrop = (uid, col, row, duplicate = false) =>
      editor.handleDrop(uid, col, row, { duplicate });
    hooks.getTileCenter = (col, row) => {
      const canvas = document.querySelector(`[data-testid="${OFFICE_CANVAS_TEST_ID}"]`);
      if (!canvas) return null;
      const projection = overlayProjection(
        getOfficeState().getLayout(),
        canvas.getBoundingClientRect(),
        editor.zoom,
        editor.panRef.current,
        window.devicePixelRatio || 1,
      );
      return {
        x: projection.toScreenX((col + 0.5) * TILE_SIZE),
        y: projection.toScreenY((row + 0.5) * TILE_SIZE),
      };
    };
    hooks.getShowAreas = () => effectiveShowAreas;
  }, [
    editor.handleEditorTileAction,
    editor.handleEditorEraseAction,
    editor.handleDrop,
    editor.zoom,
    editor.panRef,
    effectiveShowAreas,
  ]);

  const containerRef = useRef<HTMLDivElement>(null);

  const [editorTickForKeyboard, setEditorTickForKeyboard] = useState(0);
  useEditorKeyboard(
    // the Characters view has its own undo and shortcuts
    editor.isEditMode && !isCharactersOpen,
    editorState,
    editor.handleDeleteSelected,
    editor.handleRotateSelected,
    editor.handleToggleState,
    editor.handleUndo,
    editor.handleRedo,
    useCallback(() => setEditorTickForKeyboard((n) => n + 1), []),
    editor.handleToggleEditMode,
  );

  const handleCloseAgent = useCallback((id: number) => {
    transport.send({ type: 'closeAgent', id });
  }, []);

  const { reveal: revealTerminal } = terminalDrawer;
  const handleClick = useCallback(
    (agentId: number) => {
      // If clicked agent is a sub-agent, focus the parent's terminal instead
      const os = getOfficeState();
      const focusId = os.terminalOwnerOf(agentId);
      transport.send({ type: 'focusAgent', id: focusId });
      // Standalone: focusAgent is a no-op server-side (there's no editor to
      // raise a panel in), so focus is resolved here — reveal the agent's tab
      // (desktop drawer) and slide to the terminal page (mobile). A Teammate
      // without a terminal of its own runs in its Lead's, so it reveals that
      // one (VS Code resolves the same way server-side).
      const leadId = os.characters.get(focusId)?.leadAgentId;
      const terminalId =
        leadId !== undefined && !terminalAgentIds.includes(focusId) ? leadId : focusId;
      if (terminalAgentIds.includes(terminalId)) {
        revealTerminal(terminalId);
        if (isMobile) showMobileTerminal();
      }
    },
    [terminalAgentIds, isMobile, revealTerminal, showMobileTerminal],
  );

  // Desktop card click. A card with a terminal pane is its tab: show that
  // pane and select + follow the character. Without one (VS Code, or a
  // watch-only standalone session) ask the host to raise the agent's own
  // terminal — VS Code shows the editor terminal, standalone has nothing to
  // show — and select its character so the office follows the click.
  const { select: selectTerminal } = terminalDrawer;
  const handleCardSelect = useCallback(
    (agentId: number) => {
      if (terminalAgentIds.includes(agentId)) {
        selectTerminal(agentId);
        return;
      }
      transport.send({ type: 'focusAgent', id: agentId });
      getOfficeState().selectAndFollow(agentId);
    },
    [terminalAgentIds, selectTerminal],
  );

  // A running conversation pressed in the desktop sidebar: its agent, as its
  // card would show it (its terminal pane, or focus without one). The phone's
  // menu takes mobileShell.openAgent.
  // Host extension API (window.__pixelAgents): what a host page may read and
  // call, republished whenever any of it changes (extensionApi.ts).
  const { shownAgentId } = terminalDrawer;
  // 切到正在裝忙的角色：被發現了，趕快坐好（skits.ts）
  useEffect(() => {
    if (shownAgentId !== null) getOfficeState().catchSkit(shownAgentId);
  }, [shownAgentId]);
  const { limits: usageLimits } = usage;
  const { zoom, panRef } = editor;
  useEffect(() => {
    extensionStore.publish(
      {
        agentIds: agents,
        terminalAgentIds,
        cardAgentIds: cardAgents,
        shownAgentId,
        focusedAgentId,
        agentStatuses,
        agentTools,
        usageLimits,
        directories,
        terminalAvailable,
        version: extensionVersion,
      },
      {
        launch: launchIntoDirectory,
        resume: resumeAndFocus,
        closeAgent: handleCloseAgent,
        selectAgent: handleCardSelect,
        showFolders,
        toggleLights,
        pickLook: setLookAgentId,
        openCharacters,
        showNewImageCharacter,
        previewHeadCharacter,
        addHeadCharacter: async (input) => {
          await addHeadCharacter(input);
          setImageSelection(null);
          openCharacters();
        },
        pickFolderLook: setLookFolderPath,
        shuffleLooks,
      },
      { officeState: getOfficeState(), zoom, panRef },
    );
  }, [
    agents,
    terminalAgentIds,
    cardAgents,
    shownAgentId,
    focusedAgentId,
    agentStatuses,
    agentTools,
    usageLimits,
    directories,
    terminalAvailable,
    extensionVersion,
    zoom,
    panRef,
    launchIntoDirectory,
    resumeAndFocus,
    handleCloseAgent,
    handleCardSelect,
    showFolders,
    toggleLights,
    openCharacters,
    showNewImageCharacter,
    shuffleLooks,
  ]);

  // The conversation search: open (and where it looks) or null.
  const [conversationSearch, setConversationSearch] = useState<ConversationSearchScope | null>(
    null,
  );

  const openAgentFromSidebar = useCallback(
    (agentId: number) => {
      getOfficeState().selectAndFollow(agentId);
      handleCardSelect(agentId);
    },
    [handleCardSelect],
  );

  const officeState = getOfficeState();

  // Merged set of Directories the Areas dropdown can map: host-contributed ones plus
  // every distinct Directory an agent has run in this session (deduped by name; name
  // is the areaMappings key / seat-bias identity, path is only the React list key).
  const areaDirectories = useMemo(() => {
    const byName = new Map<string, { name: string; path: string }>();
    for (const f of directories) byName.set(f.name, f);
    for (const name of agentDirectoryNames) {
      if (!byName.has(name)) byName.set(name, { name, path: name });
    }
    return [...byName.values()];
  }, [directories, agentDirectoryNames]);

  // The Areas the office defines, offered as a multi-select in the Directory
  // modal. Read straight off the layout (imperative state) on each render, so a
  // layout that loaded — or an Area just added in the editor — is in the list
  // the next time the modal opens.
  const areaLabels = (officeState.getLayout().areas ?? []).map((area) => area.label);

  // Areas authoring is available when the layout already defines areas, or when
  // there is at least one mappable Directory. Decouples the Areas UI from VS Code
  // multi-root workspaces (fixes single-root VS Code AND standalone, where
  // directories is always empty).
  const areasAvailable =
    (officeState.getLayout().areas?.length ?? 0) > 0 || areaDirectories.length > 0;

  const handleExportLayout = useCallback(() => {
    exportLayoutToFile(getOfficeState().getLayout());
  }, []);

  const handleImportLayout = useCallback(
    (file: File) => {
      // Browser-native import (standalone): read + validate + apply directly,
      // bypassing the layoutLoaded message whose dirty guard would skip it.
      if (isEditDirty() && !window.confirm('要取代目前的格局嗎？未儲存的編輯會遺失。')) {
        return;
      }
      const reader = new FileReader();
      reader.onload = () => {
        try {
          const imported = JSON.parse(String(reader.result)) as Record<string, unknown>;
          // Match the VS Code guard, plus the furniture-array check VS Code omits
          // (migrate + rebuild iterate furniture and would throw on a non-array).
          if (
            imported.version !== 1 ||
            !Array.isArray(imported.tiles) ||
            !Array.isArray(imported.furniture)
          ) {
            window.alert('格局檔格式錯誤。');
            return;
          }
          const migrated = migrateLayoutColors(imported as unknown as OfficeLayout);
          getOfficeState().rebuildFromLayout(migrated);
          editor.setLastSavedLayout(migrated);
          transport.send({
            type: 'saveLayout',
            layout: migrated as unknown as Record<string, unknown>,
          });
          editor.markClean();
        } catch {
          window.alert('讀取或解析格局檔失敗。');
        }
      };
      reader.readAsText(file);
    },
    [isEditDirty, editor],
  );

  // Force dependency on editorTickForKeyboard to propagate keyboard-triggered re-renders
  void editorTickForKeyboard;

  // Show "Press R to rotate" hint when a rotatable item is selected or being placed
  const showRotateHint =
    editor.isEditMode &&
    (() => {
      if (editorState.selectedFurnitureUid) {
        const item = officeState
          .getLayout()
          .furniture.find((f) => f.uid === editorState.selectedFurnitureUid);
        if (item && isRotatable(item.type)) return true;
      }
      if (
        editorState.activeTool === EditTool.FURNITURE_PLACE &&
        isRotatable(editorState.placingType)
      ) {
        return true;
      }
      return false;
    })();

  if (!layoutReady) {
    return <LoadingScene />;
  }

  // The office region is shared by both shells: desktop mounts it as the
  // flexing left half of the split view (the terminal panel docks beside it);
  // mobile mounts it as the first page of the sliding track. containerRef
  // (ToolOverlay geometry) rides along either way.
  const officeRegion = (
    <div
      ref={containerRef}
      className={`pa-col-office relative h-full overflow-hidden ${isMobile ? 'w-full' : 'flex-1 min-w-0'}`}
    >
      <OfficeCanvas
        officeState={officeState}
        onClick={handleClick}
        isEditMode={editor.isEditMode}
        editorState={editorState}
        onEditorTileAction={editor.handleEditorTileAction}
        onEditorEraseAction={editor.handleEditorEraseAction}
        onEditorSelectionChange={editor.handleEditorSelectionChange}
        onDeleteSelected={editor.handleDeleteSelected}
        onRotateSelected={editor.handleRotateSelected}
        onDrop={editor.handleDrop}
        editorTick={editor.editorTick}
        zoom={editor.zoom}
        onZoomChange={editor.handleZoomChange}
        panRef={editor.panRef}
        showAreas={effectiveShowAreas}
        activeAreaLabel={activeAreaLabel}
        tapSelectsFirst={isMobile}
      />

      {!isDebugMode ? (
        <>
          {/* Mobile: pinch replaces the zoom buttons, and the toolbar's
                jobs move to the card bar (+) and the floating Settings button. */}
          {isMobile ? (
            <MobileZoomLevel zoom={editor.zoom} />
          ) : (
            <ZoomControls
              zoom={editor.zoom}
              onZoomChange={editor.handleZoomChange}
              sidebar={hasSidebar ? { open: sidebar.open, onToggle: sidebar.toggle } : undefined}
            />
          )}

          <LightSwitch isOff={isLightsOff} mobile={isMobile} onToggle={toggleLights} />

          {/* The provider's plan usage, top-left (Settings → Usage Bars). */}
          {usage.status?.installed && (
            <UsageBars
              limits={usage.limits}
              providerName={usage.status.providerName}
              mobile={isMobile}
            />
          )}

          {/* Vignette overlay */}
          <div
            className="absolute inset-0 pointer-events-none"
            style={{ background: 'var(--vignette)' }}
          />

          {editor.isEditMode && editor.isDirty && (
            <EditActionBar editor={editor} editorState={editorState} />
          )}

          {/* Desktop shell, nothing running yet: say where to start (its "+" is
              in the card column, left of the office). */}
          {isWorkshop && cardAgents.length === 0 && !editor.isEditMode && (
            <div
              className="empty-office-hint absolute left-1/2 -translate-x-1/2 top-64 z-11 pointer-events-none bg-bg text-text-muted text-sm py-3 px-8 border-2 border-border whitespace-nowrap"
              data-testid="empty-office-hint"
            >
              還沒有 agent：按左上的「＋」開一個
            </div>
          )}

          {showRotateHint && (
            <div
              className="absolute left-1/2 -translate-x-1/2 z-11 bg-accent-bright text-white text-sm py-3 px-8 rounded-none border-2 border-accent shadow-pixel pointer-events-none whitespace-nowrap"
              style={{ top: editor.isDirty ? 64 : 8 }}
            >
              旋轉（R）
            </div>
          )}

          {editorPanel.mounted &&
            (() => {
              const selUid = editorState.selectedFurnitureUid;
              const selColor = selUid
                ? (officeState.getLayout().furniture.find((f) => f.uid === selUid)?.color ?? null)
                : null;
              return (
                <EditorToolbar
                  className={popClass(editorPanel.closing)}
                  activeTool={editorState.activeTool}
                  selectedTileType={editorState.selectedTileType}
                  selectedFurnitureType={editorState.placingType}
                  selectedFurnitureUid={selUid}
                  selectedFurnitureColor={selColor}
                  floorColor={editorState.floorColor}
                  wallColor={editorState.wallColor}
                  selectedWallSet={editorState.selectedWallSet}
                  onToolChange={editor.handleToolChange}
                  onTileTypeChange={editor.handleTileTypeChange}
                  onFloorColorChange={editor.handleFloorColorChange}
                  onWallColorChange={editor.handleWallColorChange}
                  onWallSetChange={editor.handleWallSetChange}
                  onSelectedFurnitureColorChange={editor.handleSelectedFurnitureColorChange}
                  pickedFurnitureColor={editorState.pickedFurnitureColor}
                  onPickedFurnitureColorChange={editor.handlePickedFurnitureColorChange}
                  onColorPickToggle={editor.handleColorPickToggle}
                  onFurnitureTypeChange={editor.handleFurnitureTypeChange}
                  loadedAssets={loadedAssets}
                  activePetTypes={officeState.getActivePetTypes()}
                  petCount={getPetCount()}
                  onPetToggle={editor.handlePetToggle}
                  carpetVariant={editor.carpetVariant}
                  carpetColor={editor.carpetColor}
                  carpetAccentColor={editor.carpetAccentColor}
                  onCarpetVariantChange={editor.handleCarpetVariantChange}
                  onCarpetColorChange={editor.handleCarpetColorChange}
                  onCarpetAccentColorChange={editor.handleCarpetAccentColorChange}
                  areas={officeState.getLayout().areas ?? []}
                  selectedAreaLabel={editor.selectedAreaLabel}
                  directories={areaDirectories}
                  areasAvailable={areasAvailable}
                  areaMappings={areaMappings}
                  onSelectArea={editor.handleSelectArea}
                  onAddArea={editor.handleAddArea}
                  onRemoveArea={editor.handleRemoveArea}
                  onRenameArea={editor.handleRenameArea}
                  onAreaColorChange={editor.handleAreaColorChange}
                  onAreaMappingChange={handleAreaMappingChange}
                />
              );
            })()}

          {/* The office's own layer: the characters' labels and bubbles stack
              among themselves (OVERLAY_*_Z_INDEX) inside this box, which sits
              at z 0 — so every piece of UI over the office (zoom buttons,
              toolbar, cards, editor panels) always draws above them. */}
          <div className="absolute inset-0 z-0 pointer-events-none">
            <ToolOverlay
              officeState={officeState}
              agents={agents}
              agentTools={agentTools}
              subagentTools={subagentTools}
              subagentCharacters={subagentCharacters}
              containerRef={containerRef}
              zoom={editor.zoom}
              panRef={editor.panRef}
              onCloseAgent={handleCloseAgent}
              alwaysShowOverlay={alwaysShowOverlay}
              terminalAgentIds={terminalAvailable ? terminalAgentIds : null}
            />
          </div>
        </>
      ) : (
        <DebugView
          agents={agents}
          selectedAgent={selectedAgent}
          agentTools={agentTools}
          agentStatuses={agentStatuses}
          subagentTools={subagentTools}
          officeState={officeState}
          onSelectAgent={handleSelectAgent}
        />
      )}

      {officeReadOnly && (
        <div className="absolute mobile-safe-top left-1/2 -translate-x-1/2 z-10 text-sm text-text-muted pointer-events-none select-none whitespace-nowrap">
          僅檢視
        </div>
      )}

      {/* A read-only office gets no toolbar: launching, layout editing and every
          setting would be refused by the server anyway. */}
      {!isMobile && !officeReadOnly && (
        <BottomToolbar
          isEditMode={editor.isEditMode}
          onToggleEditMode={editor.handleToggleEditMode}
          isSettingsOpen={isSettingsOpen}
          onToggleSettings={toggleSettings}
          // Where there is a conversation sidebar, Settings lives only at its
          // foot (shut, it is one click away), never also in the toolbar.
          showSettings={!hasSidebar}
          isCharactersOpen={isCharactersOpen}
          onOpenCharacters={openCharacters}
          directories={directories}
          onAddDirectory={directoryEditor.add}
          onEditDirectory={directoryEditor.edit}
          terminalAvailable={terminalAvailable}
          terminalUnavailableReason={terminalUnavailableReason}
          onLaunch={launchIntoDirectory}
        />
      )}

      {/* Mobile: the menu button floats top-left; the menu holds the recent
            conversations and Settings (the layout editor stays desktop-only —
            its tools are drag/hover-driven). The roster opens from the arrow
            on the + card (MobileAgentBar). */}
      {isMobile && !isDebugMode && !officeReadOnly && (
        <MobileMenuButton active={menu.open} onClick={menu.show} />
      )}

      {/* The office radio: bottom-right, centred on a phone */}
      {!isDebugMode && <MusicPlayer mobile={isMobile} />}

      <ConnectionIndicator />
    </div>
  );

  // Desktop columns (index.css, "desktop columns"): the card bar sits left of the office, and an
  // open terminal takes the whole row. Each column carries a pa-col-* class; the workshop's
  // scripts read those and these two.
  const isTerminalFull = terminalAvailable && terminalAgentIds.length > 0 && terminalDrawer.isOpen;
  const desktopLayoutClass = isTerminalFull
    ? 'pa-avatars-left pa-terminal-full'
    : 'pa-avatars-left';

  return (
    // Desktop: split view — the office region flexes to fill the space left of
    // the terminal panel. Mobile: a column — the sliding office/terminal track
    // on top, the agent-card bar pinned along the bottom.
    <div
      className={`w-full h-full relative overflow-hidden flex ${isMobile ? 'flex-col' : desktopLayoutClass}`}
      style={
        isMobile && keyboard.clampHeight !== null ? { height: keyboard.clampHeight } : undefined
      }
    >
      {isMobile ? (
        <MobileShell
          office={officeRegion}
          shell={mobileShell}
          drawer={terminalDrawer}
          agentIds={cardAgents}
          terminalAgentIds={terminalAgentIds}
          focusedAgentId={focusedAgentId}
          terminalAvailable={terminalAvailable}
          terminalUnavailableReason={terminalUnavailableReason}
          directories={directories}
          onAddDirectory={directoryEditor.add}
          onEditDirectory={directoryEditor.edit}
          onCloseAgent={handleCloseAgent}
          onReorder={officeReadOnly ? undefined : saveCardOrder}
          onOpenCharacters={officeReadOnly ? undefined : openCharacters}
          keyboardOpen={keyboard.keyboardOpen}
          menuSwipe={officeReadOnly ? undefined : menu.swipe}
        />
      ) : (
        <>
          {hasSidebar && (
            <ConversationSidebar
              open={sidebar.open}
              onResume={resumeAndFocus}
              onOpenAgent={openAgentFromSidebar}
              statusFor={terminalDrawer.statusFor}
              isSettingsOpen={isSettingsOpen}
              onToggleSettings={toggleSettings}
              onSearch={setConversationSearch}
              folders={folderPanel}
            />
          )}

          {officeRegion}

          {/* The same cards, in the same order, as the phone's bar: every
              main agent, external sessions included. A card with a terminal
              pane is its tab (standalone); any other raises the agent's
              editor terminal where there is one (VS Code) and selects its
              character. */}
          {!(isDebugMode && !terminalAvailable) && (
            <AgentCardBar
              agentIds={cardAgents}
              activeAgentId={terminalAvailable ? terminalDrawer.shownAgentId : null}
              focusedAgentId={focusedAgentId}
              terminalAgentIds={terminalAvailable ? terminalAgentIds : null}
              usageLimited={usageLimited}
              getAppearance={terminalDrawer.getAppearance}
              statusFor={terminalDrawer.statusFor}
              onSelect={handleCardSelect}
              onClose={handleCloseAgent}
              onReorder={officeReadOnly ? undefined : saveCardOrder}
              trailing={
                terminalAvailable && terminalAgentIds.length > 0 ? (
                  <TerminalHideRibbon shown={terminalDrawer.isOpen} onHide={terminalDrawer.close} />
                ) : undefined
              }
            />
          )}

          {/* Standalone with a terminal: terminalAvailable is only ever true when
              the server reports a working PTY to a tokened session, which VS
              Code's surface never does. In flow as a flex sibling so the office
              region reflows beside it instead of being overlaid. */}
          {terminalAvailable && (
            <TerminalDrawer
              agentIds={terminalAgentIds}
              shownAgentId={terminalDrawer.shownAgentId}
              isOpen={terminalDrawer.isOpen}
              widthPx={terminalDrawer.widthPx}
              onResizeStart={terminalDrawer.onResizeStart}
              onStatusChange={terminalDrawer.onStatusChange}
            />
          )}
        </>
      )}

      {/* Rendered at the composition root, not inside a launch surface: the
          drawer that opens it lives in BottomToolbar on desktop and
          MobileAgentBar on mobile, and both close as soon as it appears. */}
      <DirectoryModal
        isOpen={directoryEditor.modal.open}
        editing={directoryEditor.modal.editing}
        error={directoryEditor.error}
        suggestions={directorySuggestions}
        areas={areaLabels}
        assignedAreas={directoryEditor.assignedAreas}
        onSubmit={directoryEditor.submit}
        onDelete={directoryEditor.remove}
        onClose={directoryEditor.close}
      />

      {isMobile && !officeReadOnly && (
        <MobileMenu
          open={menu.open}
          onOpen={menu.show}
          onClose={menu.close}
          swipeRef={menu.swipe}
          onOpenSettings={() => setIsSettingsOpen(true)}
          showConversations={terminalAvailable}
          onResume={resumeAndFocus}
          onOpenAgent={mobileShell.openAgent}
          statusFor={terminalDrawer.statusFor}
          onSearch={setConversationSearch}
        />
      )}

      {/* Every conversation, searched (the sidebar's search field, "See all"). */}
      <ConversationSearch
        scope={conversationSearch}
        onClose={() => setConversationSearch(null)}
        onResume={(sessionId, directoryPath) => {
          resumeAndFocus(sessionId, directoryPath);
          if (isMobile) menu.close();
        }}
        onOpenAgent={(agentId) => {
          if (isMobile) {
            mobileShell.openAgent(agentId);
            menu.close();
          } else {
            openAgentFromSidebar(agentId);
          }
        }}
        statusFor={terminalDrawer.statusFor}
        roomy={isMobile}
      />

      <LookPickerDialog
        isOpen={lookAgentId !== null}
        onAddNew={() => {
          setLookAgentId(null);
          openCharacters();
        }}
        current={
          lookAgentId === null
            ? null
            : (getOfficeState().characters.get(lookAgentId)?.palette ?? null)
        }
        onPick={applyLook}
        onClose={() => setLookAgentId(null)}
      />

      {isWorkshop && (
        <OfficeWindow
          onPick={handleClick}
          agentTools={agentTools}
          terminalAgentIds={terminalAvailable ? terminalAgentIds : null}
        />
      )}

      <LookPickerDialog
        isOpen={lookFolder !== undefined}
        title={`${lookFolder?.name ?? ''}：固定角色`}
        current={lookFolder?.characters?.[0] ?? null}
        onPick={(palette) => saveFolderLook([palette])}
        onAuto={() => saveFolderLook([])}
        onAddNew={() => {
          setLookFolderPath(null);
          openCharacters();
        }}
        onClose={() => setLookFolderPath(null)}
      />

      {isCharactersOpen && !officeReadOnly && (
        <CharactersView
          phone={isMobile}
          onClose={closeCharacters}
          images={{
            slots: {
              cards: (
                <ImageCards
                  directories={externalAssetDirectories}
                  selected={imageSelection}
                  onSelect={setImageSelection}
                />
              ),
              addCard: (build) => (
                <AddCharacterCard
                  onBuild={() => {
                    setImageSelection(null);
                    build();
                  }}
                />
              ),
              onPickProfile: () => setImageSelection(null),
              isImageSelected: imageSelection !== null,
            },
            view: <ImagePreview directories={externalAssetDirectories} selected={imageSelection} />,
          }}
        />
      )}

      <SettingsModal
        isOpen={isSettingsOpen}
        onClose={() => setIsSettingsOpen(false)}
        isDebugMode={isDebugMode}
        onToggleDebugMode={handleToggleDebugMode}
        alwaysShowOverlay={alwaysShowOverlay}
        onToggleAlwaysShowOverlay={handleToggleAlwaysShowOverlay}
        externalAssetDirectories={externalAssetDirectories}
        watchAllSessions={watchAllSessions}
        onToggleWatchAllSessions={() => {
          const newVal = !watchAllSessions;
          setWatchAllSessions(newVal);
          transport.send({ type: 'setWatchAllSessions', enabled: newVal });
        }}
        hooksInstalled={claudeHooksInstalled}
        onToggleHooksEnabled={() => {
          // Toggle the DISPLAYED state (actual install), not the preference: when the two disagree — preference on,
          // nothing installed while consent is pending — toggling the preference would turn hooks OFF for a user
          // asking for ON. No optimistic local update either; both backends answer with the truthful hooksStatus this
          // checkbox renders, so it lands correct instead of flickering when an install fails. The providerId is
          // ECHOED from that row (never originated here), so nothing sends until the row has arrived.
          const [rowProviderId] =
            Object.entries(hooksInstalled).find(([id]) => id === 'claude') ?? [];
          if (rowProviderId !== undefined) {
            transport.send({
              type: 'setHooksEnabled',
              providerId: rowProviderId,
              enabled: !claudeHooksInstalled,
            });
          }
        }}
        showAreas={showAreas}
        onToggleShowAreas={onToggleShowAreas}
        showAreasAvailable={areasAvailable}
        bypassPermissions={bypassPermissions}
        onToggleBypassPermissions={() => {
          const newVal = !bypassPermissions;
          setBypassPermissions(newVal);
          transport.send({ type: 'setBypassPermissions', enabled: newVal });
        }}
        projectRoots={projectRoots}
        showHostDirectories={showHostDirectories}
        onToggleShowHostDirectories={() => {
          const newVal = !showHostDirectories;
          setShowHostDirectories(newVal);
          transport.send({ type: 'setShowHostDirectories', enabled: newVal });
        }}
        onExportLayout={handleExportLayout}
        onImportLayout={handleImportLayout}
      />

      <OffWorkDialog
        isOpen={isLeaving}
        onStay={() => setIsLeaving(false)}
        onLeave={() => {
          setIsLeaving(false);
          turnLightsOff();
        }}
        officeState={officeState}
        agentTools={agentTools}
        directories={directories}
      />

      {showMigrationNotice && (
        <MigrationNotice onDismiss={() => setMigrationNoticeDismissed(true)} />
      )}
    </div>
  );
}

export default App;
