/** 角色名單裡的圖片角色（收下的圖、素材資料夾的 char_N.png）。只在工坊出現。 */
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';

import { CharacterMugShot } from '../../components/CharacterMugShot.js';
import { PixelIcon } from '../../components/ui/PixelIcon.js';
import { getCachedSprite } from '../../office/sprites/spriteCache.js';
import {
  getCharacterSprites,
  getCharacterTemplatesVersion,
  getLoadedCharacterCount,
  subscribeCharacterTemplates,
} from '../../office/sprites/spriteData.js';
import { Direction } from '../../office/types.js';
import { transport } from '../../transport/index.js';
import { characterMaker, exportImageCharacter } from '../../workshopHost.js';
import { useCast } from '../castStore.js';
import { saveFile } from './files.js';
import { ViewButton } from './ViewButton.js';

/** 選到第幾張圖片角色；'newest' 是剛收下的那張 */
export type ImageSelection = number | 'newest' | null;

const NAMES_KEY = 'pixel-agents-app:image-character-names';
const ZOOM = 5;
const FRAME_MS = 180;
const VIEWS = [
  { title: '正面走', frames: (s: Sprites) => s.walk[Direction.DOWN] },
  { title: '右側走', frames: (s: Sprites) => s.walk[Direction.RIGHT] },
  { title: '背面走', frames: (s: Sprites) => s.walk[Direction.UP] },
  { title: '打字', frames: (s: Sprites) => s.typing[Direction.DOWN] },
];
type Sprites = ReturnType<typeof getCharacterSprites>;

function readNames(): Record<string, string> {
  try {
    return JSON.parse(localStorage.getItem(NAMES_KEY) ?? '{}') as Record<string, string>;
  } catch {
    return {};
  }
}

interface ImageProps {
  /** 素材資料夾清單；收下的角色一個資料夾一隻 */
  directories: readonly string[];
  selected: ImageSelection;
  onSelect: (selected: ImageSelection) => void;
}

/** 圖片角色有幾張、排在第幾個 palette、選到哪一張 */
function useImages({ directories, selected }: Pick<ImageProps, 'directories' | 'selected'>) {
  const { profiles } = useCast();
  useSyncExternalStore(subscribeCharacterTemplates, getCharacterTemplatesVersion);
  const count = Math.max(0, getLoadedCharacterCount() - profiles.length);
  const index = selected === 'newest' ? count - 1 : selected;
  return {
    count,
    first: profiles.length,
    index: index !== null && index >= 0 && index < count ? index : null,
    // 一個資料夾剛好一張圖時才知道哪張是哪個資料夾的
    directoryOf: (i: number) => (count === directories.length ? directories[i] : null),
  };
}

// 剛收下的那張排在名單最下面，選到時捲過去
const scrollToCard = (card: HTMLDivElement | null) => card?.scrollIntoView({ block: 'nearest' });

export function ImageCards(props: ImageProps) {
  const { count, first, index, directoryOf } = useImages(props);
  const [names, setNames] = useState(readNames);
  const rename = (key: string, name: string) => {
    const next = { ...names, [key]: name };
    localStorage.setItem(NAMES_KEY, JSON.stringify(next));
    setNames(next);
  };
  return Array.from({ length: count }, (_, i) => {
    const directory = directoryOf(i);
    const key = directory ?? `#${i}`;
    const label = `角色 ${first + i + 1}`;
    return (
      <div
        key={key}
        ref={i === index ? scrollToCard : undefined}
        className="chv-card"
        aria-current={i === index}
      >
        <button
          type="button"
          className="chv-card-pick"
          aria-label={`看 ${names[key] || label}`}
          onClick={() => props.onSelect(i)}
        >
          <CharacterMugShot palette={first + i} repeat={0} />
          <span className="chv-card-file">{label} · 圖片</span>
        </button>
        <input
          value={names[key] ?? ''}
          placeholder="名稱"
          aria-label={`${label} 的名稱`}
          onChange={(e) => rename(key, e.target.value)}
        />
        {directory && (
          <button
            type="button"
            className="chv-card-x"
            aria-label={`移除${label}`}
            onClick={() => {
              if (!window.confirm(`移除${names[key] || label}？`)) return;
              props.onSelect(null);
              transport.send({ type: 'removeExternalAssetDirectory', path: directory });
            }}
          >
            <PixelIcon name="close" scale={1} />
          </button>
        )}
      </div>
    );
  });
}

/** 「＋ 新增角色」：按了先問要怎麼做 */
export function AddCharacterCard({
  onBuild,
  onLeave,
}: {
  onBuild: () => void;
  onLeave: () => void;
}) {
  const [isOpen, setIsOpen] = useState(false);
  const maker = characterMaker;
  const leaveFor = (action: () => void) => () => {
    onLeave();
    action();
  };
  if (!isOpen || !maker)
    return (
      <button
        type="button"
        className="chv-card chv-card-add"
        onClick={maker ? () => setIsOpen(true) : onBuild}
      >
        + 新增角色
      </button>
    );
  const choose = (action: () => void) => () => {
    setIsOpen(false);
    action();
  };
  return (
    <div className="chv-add-menu" role="group" aria-label="新增角色的方式">
      <ViewButton title="用衣櫥的部件自己組" onClick={choose(onBuild)}>
        自己捏
      </ViewButton>
      <ViewButton title="打一句描述，請 Claude 畫（會用到 token）" onClick={leaveFor(maker.draw)}>
        請 Claude 畫
      </ViewButton>
      <ViewButton title="選一張本機圖片轉成小人（不花 token）" onClick={leaveFor(maker.fromImage)}>
        從圖片轉
      </ViewButton>
    </div>
  );
}

/** 存成 PNG 傳給別人；對方在「從圖片轉」選它就能收下 */
async function exportImage(directory: string) {
  try {
    const url = await exportImageCharacter!(directory);
    await saveFile('pixel-character.png', await (await fetch(url)).blob());
  } catch (error) {
    window.alert(`匯出不了：${String(error)}`);
  }
}

/** 選到圖片角色時，蓋住預覽與衣櫥的那一塊 */
export function ImagePreview(props: Pick<ImageProps, 'directories' | 'selected'>) {
  const { first, index, directoryOf } = useImages(props);
  const canvases = useRef<(HTMLCanvasElement | null)[]>([]);
  useEffect(() => {
    if (index === null) return;
    let tick = 0;
    const draw = () => {
      const sprites = getCharacterSprites(first + index, 0);
      VIEWS.forEach((view, v) => {
        const canvas = canvases.current[v];
        const frames = view.frames(sprites);
        const image = getCachedSprite(frames[tick % frames.length], ZOOM);
        if (!canvas) return;
        canvas.width = image.width;
        canvas.height = image.height;
        canvas.getContext('2d')?.drawImage(image, 0, 0);
      });
      tick += 1;
    };
    draw();
    const timer = setInterval(draw, FRAME_MS);
    return () => clearInterval(timer);
  }, [first, index]);
  if (index === null) return null;
  const directory = directoryOf(index);
  return (
    <section className="chv-box chv-imageview" aria-label="圖片角色預覽">
      <div className="chv-imageview-row">
        {VIEWS.map((view, v) => (
          <figure key={view.title}>
            <canvas
              ref={(canvas) => {
                canvases.current[v] = canvas;
              }}
            />
            <figcaption>{view.title}</figcaption>
          </figure>
        ))}
      </div>
      <p>圖片角色不能換裝。不喜歡就按卡片上的 × 移除，再做一個。</p>
      {directory && exportImageCharacter && (
        <div>
          <ViewButton
            title="存成 PNG 傳給別人，對方用「從圖片轉」選它就能收下"
            onClick={() => void exportImage(directory)}
          >
            匯出分享
          </ViewButton>
        </div>
      )}
    </section>
  );
}
