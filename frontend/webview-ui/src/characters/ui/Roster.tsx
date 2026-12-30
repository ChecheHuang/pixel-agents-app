/**
 * The roster: every character, the one being edited highlighted. Desktop: a pane of
 * cards with the actions under them. Phones: a dock pinned to the bottom with small
 * cards, New, Edit/Done and a More sheet.
 */

import type { ReactNode } from 'react';
import { useEffect, useRef, useState } from 'react';

import { PixelIcon } from '../../components/ui/PixelIcon.js';
import { castStore } from '../castStore.js';
import { ArmedButton } from './ArmedButton.js';
import { type CastActions, useCastActions } from './castActions.js';
import type { SpriteView } from './pixelCanvas.js';
import { useRosterDrag } from './rosterDrag.js';
import { SpriteCanvas } from './SpriteCanvas.js';
import { useStudio } from './studio.js';
import { ViewButton } from './ViewButton.js';
import { nameZh } from './zh.js';

const FRONT: SpriteView = { kind: 'frame', facing: 'down', frame: 0 };

/** The roster's actions on the cast, as both rosters list them. */
const ROSTER_ACTIONS: { label: string; title?: string; run: (a: CastActions) => void }[] = [
  { label: '複製一份', run: (a) => a.duplicate() },
  {
    label: '隨機產生',
    title: '新增一個隨機服裝、髮型和顏色的角色',
    run: (a) => a.addRandom(),
  },
  {
    label: '隨機',
    title: '重新隨機產生正在編輯的角色',
    run: (a) => a.randomizeCurrent(),
  },
  {
    label: '儲存 PNG',
    title: '把正在編輯的角色存成一張精靈圖',
    run: (a) => void a.savePng(),
  },
  {
    label: '儲存設定',
    title: '把這個角色的設定（部件、顏色、像素編輯）存成 .json，之後可以再載入',
    run: (a) => void a.saveConfig(),
  },
  {
    label: '載入設定',
    title: '從存好的 .json 設定檔加入角色',
    run: (a) => a.loadConfigs(),
  },
];

/** Undo and Redo, for the desktop header and the phone's More sheet. */
export function HistoryButtons() {
  const { cast, undo, redo } = useStudio();
  return (
    <>
      <ViewButton title="復原（⌘Z）" icon="undo" disabled={!cast.canUndo} onClick={undo}>
        復原
      </ViewButton>
      <ViewButton title="重做（⇧⌘Z）" icon="redo" disabled={!cast.canRedo} onClick={redo}>
        重做
      </ViewButton>
    </>
  );
}

/** 工坊加進名單的東西：圖片角色的卡片、自己的「新增」卡片 */
export interface RosterSlots {
  cards: ReactNode;
  addCard: (build: () => void) => ReactNode;
  /** 選了一般角色：取消圖片角色的選取 */
  onPickProfile: () => void;
  /** 正在看圖片角色：一般角色不框起來 */
  isImageSelected: boolean;
}

export function RosterPane({ slots }: { slots?: RosterSlots }) {
  const { renderer, cast, dpr } = useStudio();
  const actions = useCastActions();
  const dragCard = useRosterDrag();
  return (
    <section className="chv-box chv-roster" aria-label="角色名單">
      <h2>角色名單</h2>
      <div className="chv-rail">
        {cast.profiles.map((p, i) => (
          <div
            key={p.id ?? i}
            className="chv-card"
            aria-current={!slots?.isImageSelected && i === cast.current}
            title="拖曳可以換順序"
            {...dragCard(i)}
          >
            <button
              type="button"
              className="chv-card-pick"
              aria-label={`編輯 ${p.name || `character ${i}`}`}
              onClick={() => {
                slots?.onPickProfile();
                castStore.select(i);
              }}
            >
              <SpriteCanvas sheet={renderer.sheet(p)} view={FRONT} scale={2} dpr={dpr} />
              <span className="chv-card-file">角色 {i + 1}</span>
            </button>
            <input
              value={nameZh(p.name)}
              placeholder="名稱"
              aria-label={`角色 ${i + 1} 的名稱`}
              onChange={(e) => {
                const name = e.target.value;
                castStore.updateAt(i, (draft) => {
                  draft.name = name;
                });
              }}
            />
            {cast.profiles.length > 1 && (
              <button
                type="button"
                className="chv-card-x"
                aria-label={`移除角色 ${i + 1}`}
                onClick={() => actions.remove(i)}
              >
                <PixelIcon name="close" scale={1} />
              </button>
            )}
          </div>
        ))}
        {slots?.cards}
        {slots ? (
          slots.addCard(actions.add)
        ) : (
          <button type="button" className="chv-card chv-card-add" onClick={actions.add}>
            + 新增角色
          </button>
        )}
      </div>
      <div className="chv-roster-actions">
        {ROSTER_ACTIONS.map((action) => (
          <ViewButton key={action.label} title={action.title} onClick={() => action.run(actions)}>
            {action.label}
          </ViewButton>
        ))}
        <ViewButton
          className="chv-roster-zip"
          title="把每個角色的精靈圖和設定存成一個 .zip"
          onClick={() => void actions.saveRoster()}
        >
          儲存角色名單 .zip
        </ViewButton>
      </div>
    </section>
  );
}

/** The phone's More sheet: the current character's name and every roster action. */
function MoreSheet({ onClose }: { onClose: () => void }) {
  const { profile, cast } = useStudio();
  const actions = useCastActions();
  const run = (action: () => void) => () => {
    onClose();
    action();
  };
  return (
    <div className="chv-box chv-more" role="dialog" aria-label="角色動作">
      <label className="chv-more-name">
        <span>名稱</span>
        <input
          value={nameZh(profile.name)}
          placeholder="名稱"
          onChange={(e) => {
            const name = e.target.value;
            castStore.update((draft) => {
              draft.name = name;
            });
          }}
        />
      </label>
      <div className="chv-more-grid">
        <HistoryButtons />
        {ROSTER_ACTIONS.map((action) => (
          <ViewButton key={action.label} onClick={run(() => action.run(actions))}>
            {action.label}
          </ViewButton>
        ))}
        <ArmedButton
          as={ViewButton}
          label="移除"
          confirmLabel="點一下確認"
          disabled={cast.profiles.length < 2}
          onConfirm={run(() => actions.remove(cast.current))}
        />
        <ViewButton primary onClick={run(() => void actions.saveRoster())}>
          儲存角色名單 .zip
        </ViewButton>
      </div>
    </div>
  );
}

export function PhoneDock() {
  const { renderer, cast, dpr, phoneMode, setPhoneMode, editor, closeEditor } = useStudio();
  const actions = useCastActions();
  const [moreOpen, setMoreOpen] = useState(false);
  const rail = useRef<HTMLDivElement>(null);
  const dock = useRef<HTMLElement>(null);

  // keep the current card in view
  const current = cast.current;
  useEffect(() => {
    const card = rail.current?.children[current] as HTMLElement | undefined;
    if (!card || !rail.current) return;
    const r = card.getBoundingClientRect();
    const m = rail.current.getBoundingClientRect();
    if (r.left < m.left || r.right > m.right) rail.current.scrollLeft += r.left - m.left - 8;
  }, [current]);

  // the page leaves room for the dock (and the More sheet sits above it)
  useEffect(() => {
    const el = dock.current;
    if (!el) return;
    const sync = () =>
      el.closest<HTMLElement>('.chv-root')?.style.setProperty('--dock-h', `${el.offsetHeight}px`);
    sync();
    const observer = new ResizeObserver(sync);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // a press outside the More sheet closes it
  useEffect(() => {
    if (!moreOpen) return;
    const onPress = (e: PointerEvent) => {
      if (!(e.target as Element).closest('.chv-more, .chv-dock-more')) setMoreOpen(false);
    };
    document.addEventListener('pointerdown', onPress);
    return () => document.removeEventListener('pointerdown', onPress);
  }, [moreOpen]);

  const editing = phoneMode !== 'wardrobe';
  return (
    <>
      <nav ref={dock} className="chv-dock" aria-label="角色名單">
        <div className="chv-dock-rail" ref={rail}>
          {cast.profiles.map((p, i) => (
            <button
              key={i}
              type="button"
              className="chv-mcard"
              aria-current={i === cast.current}
              aria-label={`編輯 ${nameZh(p.name) || `角色 ${i + 1}`}`}
              onClick={() => {
                if (i === cast.current) return;
                castStore.select(i);
                if (editor) closeEditor();
              }}
            >
              <SpriteCanvas sheet={renderer.sheet(p)} view={FRONT} scale={1.5} dpr={dpr} />
              <span>{nameZh(p.name) || `角色 ${i + 1}`}</span>
            </button>
          ))}
        </div>
        <div className="chv-dock-actions">
          <button
            type="button"
            className="chv-dbtn"
            title="新增角色"
            onClick={() => {
              if (editor) closeEditor();
              setPhoneMode('wardrobe');
              actions.add();
            }}
          >
            <PixelIcon name="plus" />
            <span>新增</span>
          </button>
          <button
            type="button"
            className="chv-dbtn chv-dbtn-primary"
            title="逐格編輯這個角色的精靈圖"
            onClick={() => {
              setMoreOpen(false);
              if (editor) closeEditor();
              setPhoneMode(editing ? 'wardrobe' : 'sheet');
            }}
          >
            <PixelIcon name={editing ? 'check' : 'pencil'} />
            <span>{editing ? '完成' : '編輯'}</span>
          </button>
          <button
            type="button"
            className="chv-dbtn chv-dock-more"
            aria-expanded={moreOpen}
            title="更多動作"
            onClick={() => setMoreOpen((open) => !open)}
          >
            <PixelIcon name="more" />
            <span>更多</span>
          </button>
        </div>
      </nav>
      {moreOpen && <MoreSheet onClose={() => setMoreOpen(false)} />}
    </>
  );
}
