import type { Terminal } from '@xterm/xterm';

type SelectionPoint = [number, number] | undefined;

/** xterm RenderService 裡這裡會碰的內部欄位（5.5.0）。 */
interface RenderServiceInternals {
  _isPaused: boolean;
  _needsFullRefresh: boolean;
  _needsSelectionRefresh: boolean;
  _selectionState: { start: SelectionPoint; end: SelectionPoint; columnSelectMode: boolean };
  handleSelectionChanged: (
    start: SelectionPoint,
    end: SelectionPoint,
    columnSelectMode: boolean,
  ) => void;
}

function renderServiceOf(term: Terminal): RenderServiceInternals | null {
  const service = (
    term as unknown as { _core?: { _renderService?: Partial<RenderServiceInternals> } }
  )._core?._renderService;
  const isAsExpected =
    service !== undefined &&
    typeof service._isPaused === 'boolean' &&
    typeof service._needsFullRefresh === 'boolean' &&
    typeof service._needsSelectionRefresh === 'boolean' &&
    typeof service._selectionState === 'object' &&
    typeof service.handleSelectionChanged === 'function';
  return isAsExpected ? (service as RenderServiceInternals) : null;
}

/**
 * 看不到的終端機不要重畫選取範圍。`term.open()` 之後呼叫一次。
 *
 * xterm 每捲一列就要求「重畫選取範圍」（沒有選取也一樣），DOM renderer 的做法是把整個畫面的列全部
 * 重建。其他的重畫在終端機看不到時都會暫停（RenderService 的 `_isPaused`），只有這一條不會：收起來的
 * 終端機（這時是 DOM renderer，見 gpuRenderer.ts）每印一列就白白重建 50 列，而且藏起來時量不到字寬，
 * 每個字每次都重量。這裡補上同一個暫停：看不到時只記下選取範圍，等它回到畫面上那次完整重畫再一起畫
 * （xterm 自己換 renderer 時也是這樣記的）。
 *
 * 碰的是 xterm 的內部欄位（它的 addon 也是這樣接）：欄位對不上（換了版本）就什麼都不做，行為跟沒有
 * 這個函式一樣。
 */
export function skipSelectionRedrawWhileHidden(term: Terminal): void {
  const service = renderServiceOf(term);
  if (!service) return;
  const redrawSelection = service.handleSelectionChanged.bind(service);
  service.handleSelectionChanged = (start, end, columnSelectMode) => {
    if (!service._isPaused) {
      redrawSelection(start, end, columnSelectMode);
      return;
    }
    service._selectionState = { start, end, columnSelectMode };
    service._needsSelectionRefresh = true;
    service._needsFullRefresh = true;
  };
}
