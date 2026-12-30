import { aboveRadio, RIDE_ABOVE_RADIO } from '../music/radioLift.js';
import { Button } from './ui/Button.js';
import { PixelIcon } from './ui/PixelIcon.js';

/** 離辦公室底邊多遠：桌面版疊在縮放鈕上面，手機沒有縮放鈕（收音機會再往上推，見 radioLift.ts）。 */
const BOTTOM_PX = { desktop: 106, mobile: 10 } as const;

/** 辦公室的燈：開著時按下先看一眼清單再關，關著時按下直接開。id 給指令面板認（command-palette.js）。 */
export function LightSwitch({
  isOff,
  mobile,
  onToggle,
}: {
  isOff: boolean;
  mobile: boolean;
  onToggle: () => void;
}) {
  const label = isOff ? '開燈' : '關燈下班';
  return (
    <div
      className="absolute right-8 z-10"
      style={{
        bottom: aboveRadio(mobile ? BOTTOM_PX.mobile : BOTTOM_PX.desktop),
        transition: RIDE_ABOVE_RADIO,
      }}
    >
      <Button
        id="pa-light-switch"
        size="icon_lg"
        onClick={onToggle}
        className="border-border! shadow-pixel"
        title={label}
        aria-label={label}
      >
        <PixelIcon name={isOff ? 'moon' : 'bulb'} />
      </Button>
    </div>
  );
}
