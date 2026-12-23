import { useStudio } from './studio.js';
import { ViewButton } from './ViewButton.js';

/**
 * Save: what the view changed becomes the roster agents wear. Floats at the bottom right
 * (over the wardrobe's corner on desktop, above the dock on phones); lit while there is
 * something to save.
 */
export function SaveButton() {
  const { cast, save } = useStudio();
  return (
    <ViewButton
      primary={cast.dirty}
      disabled={!cast.dirty}
      icon="save"
      className="chv-save"
      title={cast.dirty ? '把變更存進角色名單（⌘S）' : '沒有未儲存的變更'}
      onClick={save}
    >
      {cast.dirty ? '儲存' : 'Saved'}
    </ViewButton>
  );
}
