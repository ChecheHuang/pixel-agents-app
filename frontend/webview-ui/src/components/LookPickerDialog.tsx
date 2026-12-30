import { useSyncExternalStore } from 'react';

import {
  getCharacterTemplatesVersion,
  getLoadedCharacterCount,
  subscribeCharacterTemplates,
} from '../office/sprites/spriteData.js';
import { CharacterMugShot } from './CharacterMugShot.js';
import { Button } from './ui/Button.js';
import { Modal } from './ui/Modal.js';

interface LookPickerDialogProps {
  isOpen: boolean;
  /** 目前穿的那一個，框起來 */
  current: number | null;
  onPick: (palette: number) => void;
  onClose: () => void;
  onAddNew: () => void;
  title?: string;
  /** 給了才多一顆「自動」 */
  onAuto?: () => void;
}

/** 換造型：角色名單加上收下的圖片角色，點一個就換。 */
export function LookPickerDialog({
  isOpen,
  current,
  onPick,
  onClose,
  onAddNew,
  title = '換造型',
  onAuto,
}: LookPickerDialogProps) {
  // 角色清單到了或改了就重畫
  useSyncExternalStore(subscribeCharacterTemplates, getCharacterTemplatesVersion);
  return (
    <Modal isOpen={isOpen} onClose={onClose} title={title}>
      <div className="flex flex-wrap gap-4 p-8 max-w-[480px] max-h-[60vh] overflow-y-auto">
        {onAuto && (
          <Button variant={current === null ? 'active' : 'default'} onClick={onAuto}>
            自動
          </Button>
        )}
        {Array.from({ length: getLoadedCharacterCount() }, (_, palette) => (
          <Button
            key={palette}
            variant={palette === current ? 'active' : 'default'}
            aria-label={`角色 ${palette + 1}`}
            aria-pressed={palette === current}
            onClick={() => onPick(palette)}
          >
            <CharacterMugShot palette={palette} repeat={0} />
          </Button>
        ))}
      </div>
      <div className="px-8 pb-8">
        <Button onClick={onAddNew}>找不到想要的？新增角色</Button>
      </div>
    </Modal>
  );
}
