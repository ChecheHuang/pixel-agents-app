/**
 * 辦公室的畫面多半是靜止的（坐著打字的角色每 0.3 秒才換一格），可是迴圈每一格都把整張地圖
 * 重畫一次。這裡把 renderer 下的繪圖指令先記下來：跟上一格一模一樣就不碰畫布，瀏覽器也就
 * 不必重新合成那一層；有任何一個指令不同才照順序真的畫出來。
 *
 * 比的是「實際要畫的指令」，不是「哪些輸入變了」，所以 renderer 之後多讀什麼狀態都不會漏。
 */

/**
 * renderer 會用到的 2D context：只寫不讀，才能先記下來再重放。有多種參數寫法的方法只留 renderer
 * 用的那一種，別的寫法在這裡編譯不過，不會被默默記漏。
 */
export type DrawTarget = Pick<
  CanvasRenderingContext2D,
  | 'clearRect'
  | 'fillRect'
  | 'strokeRect'
  | 'save'
  | 'restore'
  | 'translate'
  | 'scale'
  | 'beginPath'
  | 'moveTo'
  | 'lineTo'
  | 'globalAlpha'
  | 'fillStyle'
  | 'strokeStyle'
  | 'lineWidth'
  | 'font'
  | 'textAlign'
  | 'textBaseline'
> & {
  /** 整張圖畫在 (x, y)。 */
  drawImage(image: CanvasImageSource, x: number, y: number): void;
  stroke(): void;
  setLineDash(segments: number[]): void;
  fillText(text: string, x: number, y: number): void;
};

const Op = {
  ClearRect: 0,
  FillRect: 1,
  StrokeRect: 2,
  DrawImage: 3,
  Save: 4,
  Restore: 5,
  Translate: 6,
  Scale: 7,
  BeginPath: 8,
  MoveTo: 9,
  LineTo: 10,
  Stroke: 11,
  SetLineDash: 12,
  FillText: 13,
  GlobalAlpha: 14,
  FillStyle: 15,
  StrokeStyle: 16,
  LineWidth: 17,
  Font: 18,
  TextAlign: 19,
  TextBaseline: 20,
} as const;

type Paint = CanvasRenderingContext2D['fillStyle'];

/** 一格的繪圖指令：攤平成 [指令, 參數…, 指令, 參數…]，每格重用同一個陣列，不產生垃圾。 */
export class FrameRecorder implements DrawTarget {
  private ops: unknown[] = [];
  private drawn: unknown[] = [];
  /** 畫布上還留著 `drawn` 那一格（沒被清掉）。 */
  private isCanvasCurrent = false;

  /** 畫布被清掉了（改大小、繪圖環境重建）：下一格一定要畫。 */
  invalidate(): void {
    this.isCanvasCurrent = false;
  }

  /** 開始記新的一格。 */
  begin(): void {
    this.ops.length = 0;
  }

  /** 這一格跟畫布上的不一樣就畫上去；回傳有沒有畫。 */
  flush(ctx: CanvasRenderingContext2D): boolean {
    if (this.isCanvasCurrent && sameOps(this.ops, this.drawn)) return false;
    replay(this.ops, ctx);
    [this.ops, this.drawn] = [this.drawn, this.ops];
    this.isCanvasCurrent = true;
    return true;
  }

  clearRect(x: number, y: number, w: number, h: number): void {
    this.ops.push(Op.ClearRect, x, y, w, h);
  }
  fillRect(x: number, y: number, w: number, h: number): void {
    this.ops.push(Op.FillRect, x, y, w, h);
  }
  strokeRect(x: number, y: number, w: number, h: number): void {
    this.ops.push(Op.StrokeRect, x, y, w, h);
  }
  drawImage(image: CanvasImageSource, x: number, y: number): void {
    this.ops.push(Op.DrawImage, image, x, y);
  }
  save(): void {
    this.ops.push(Op.Save);
  }
  restore(): void {
    this.ops.push(Op.Restore);
  }
  translate(x: number, y: number): void {
    this.ops.push(Op.Translate, x, y);
  }
  scale(x: number, y: number): void {
    this.ops.push(Op.Scale, x, y);
  }
  beginPath(): void {
    this.ops.push(Op.BeginPath);
  }
  moveTo(x: number, y: number): void {
    this.ops.push(Op.MoveTo, x, y);
  }
  lineTo(x: number, y: number): void {
    this.ops.push(Op.LineTo, x, y);
  }
  stroke(): void {
    this.ops.push(Op.Stroke);
  }
  setLineDash(segments: number[]): void {
    this.ops.push(Op.SetLineDash, segments);
  }
  fillText(text: string, x: number, y: number): void {
    this.ops.push(Op.FillText, text, x, y);
  }
  set globalAlpha(value: number) {
    this.ops.push(Op.GlobalAlpha, value);
  }
  set fillStyle(value: Paint) {
    this.ops.push(Op.FillStyle, value);
  }
  set strokeStyle(value: Paint) {
    this.ops.push(Op.StrokeStyle, value);
  }
  set lineWidth(value: number) {
    this.ops.push(Op.LineWidth, value);
  }
  set font(value: string) {
    this.ops.push(Op.Font, value);
  }
  set textAlign(value: CanvasTextAlign) {
    this.ops.push(Op.TextAlign, value);
  }
  set textBaseline(value: CanvasTextBaseline) {
    this.ops.push(Op.TextBaseline, value);
  }
}

function sameOps(a: readonly unknown[], b: readonly unknown[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function replay(ops: readonly unknown[], ctx: CanvasRenderingContext2D): void {
  // 參數的型別在記錄時就由各方法的簽章把關，這裡照記下來的順序取回。
  let i = 0;
  const num = () => ops[i++] as number;
  while (i < ops.length) {
    switch (ops[i++]) {
      case Op.ClearRect:
        ctx.clearRect(num(), num(), num(), num());
        break;
      case Op.FillRect:
        ctx.fillRect(num(), num(), num(), num());
        break;
      case Op.StrokeRect:
        ctx.strokeRect(num(), num(), num(), num());
        break;
      case Op.DrawImage:
        ctx.drawImage(ops[i++] as CanvasImageSource, num(), num());
        break;
      case Op.Save:
        ctx.save();
        break;
      case Op.Restore:
        ctx.restore();
        break;
      case Op.Translate:
        ctx.translate(num(), num());
        break;
      case Op.Scale:
        ctx.scale(num(), num());
        break;
      case Op.BeginPath:
        ctx.beginPath();
        break;
      case Op.MoveTo:
        ctx.moveTo(num(), num());
        break;
      case Op.LineTo:
        ctx.lineTo(num(), num());
        break;
      case Op.Stroke:
        ctx.stroke();
        break;
      case Op.SetLineDash:
        ctx.setLineDash(ops[i++] as number[]);
        break;
      case Op.FillText:
        ctx.fillText(ops[i++] as string, num(), num());
        break;
      case Op.GlobalAlpha:
        ctx.globalAlpha = num();
        break;
      case Op.FillStyle:
        ctx.fillStyle = ops[i++] as Paint;
        break;
      case Op.StrokeStyle:
        ctx.strokeStyle = ops[i++] as Paint;
        break;
      case Op.LineWidth:
        ctx.lineWidth = num();
        break;
      case Op.Font:
        ctx.font = ops[i++] as string;
        break;
      case Op.TextAlign:
        ctx.textAlign = ops[i++] as CanvasTextAlign;
        break;
      case Op.TextBaseline:
        ctx.textBaseline = ops[i++] as CanvasTextBaseline;
        break;
    }
  }
}
