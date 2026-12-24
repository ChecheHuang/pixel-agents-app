// 手機取景的「行車記錄器」：把一段畫面變成 Claude 看得懂的連拍拼圖（contact sheet，每格標秒數）。Claude 只能看圖片，不能看影片。
// 電腦主視窗（phone-camera.js，一直留著最近 30 秒）與手機頁（lan-page.html 的「錄一段」，經 /vendor/phone-clip.js 載入）共用。
// 存法是每秒 10 張縮小的 JPEG：要哪一格直接拿，不必像 MediaRecorder 的分段影片那樣再解碼、跳到關鍵影格。
// 上半是純計算（phone-clip.test.js），下半碰畫布。這支只有定義，沒人呼叫就沒有任何成本。掛在 window.__paPhoneClip。
// 整支包成有名字的函式，是為了在 Worker 裡再跑一份同樣的程式（見 recordTrack），不必另外放一個檔案。
(function phoneClip(root) {
  const KEEP_MS = 30_000;
  const FRAME_INTERVAL_MS = 100;
  // 拼圖一格最大就這麼大（格數少的時候），存更大的用不到
  const FRAME_MAX_SIDE_PX = 720;
  const FRAME_JPEG_QUALITY = 0.8;
  // Claude 會把更大的圖縮小，超過只是浪費
  const SHEET_MAX_SIDE_PX = 1568;
  const LABEL_HEIGHT_PX = 30;
  const GAP_PX = 6;
  const MAX_CELLS = 24;
  const DEFAULT_CELLS = 12;
  const RECORDED_CELLS_PER_SECOND = 3;
  const DAY_MS = 24 * 60 * 60 * 1000;

  // ---- 純計算（一格＝{ at: 拍到的時間（毫秒）, blob, width, height }，依時間排好）----

  const keepRecent = ({ frames, now }) => frames.filter(({ at }) => at >= now - KEEP_MS);

  // 下一張最早什麼時候拍：照固定節拍走，平均才會是每秒 10 張；落後超過一拍就從現在重新起算
  const nextDue = ({ due, at }) => (at - due > FRAME_INTERVAL_MS ? at : due) + FRAME_INTERVAL_MS;

  const framesBetween = ({ frames, from, to }) => frames.filter(({ at }) => at >= from && at <= to);

  // 平均挑 count 格，頭尾一定在；不夠就全部
  const pickFrames = ({ frames, count }) => {
    if (frames.length <= count) return frames;
    const first = frames[0].at;
    const step = (frames.at(-1).at - first) / (count - 1);
    const nearest = (target) => frames.reduce((best, frame) => (Math.abs(frame.at - target) < Math.abs(best.at - target) ? frame : best));
    return [...new Set(Array.from({ length: count }, (_, index) => nearest(first + step * index)))];
  };

  // 使用者自己錄的一段要幾格：越長越多，短的也至少有預設的格數
  const cellsForRecording = (durationMs) => Math.min(MAX_CELLS, Math.max(DEFAULT_CELLS, Math.round((durationMs / 1000) * RECORDED_CELLS_PER_SECOND)));

  const fitWithin = ({ width, height, maxSide }) => {
    const scale = Math.min(1, maxSide / Math.max(width, height));
    return { width: Math.round(width * scale), height: Math.round(height * scale) };
  };

  // 幾欄排起來每格最大就用幾欄；一樣大時選空格少的
  const layoutOf = ({ count, width, height }) => {
    const candidates = Array.from({ length: count }, (_, index) => {
      const columns = index + 1;
      const rows = Math.ceil(count / columns);
      const scale = Math.min(
        1,
        (SHEET_MAX_SIDE_PX - GAP_PX * (columns + 1)) / (columns * width),
        (SHEET_MAX_SIDE_PX - GAP_PX * (rows + 1) - LABEL_HEIGHT_PX * rows) / (rows * height),
      );
      return { columns, rows, scale, empty: columns * rows - count };
    });
    const { columns, rows, scale } = candidates.reduce((best, layout) => (layout.scale > best.scale || (layout.scale === best.scale && layout.empty < best.empty) ? layout : best));
    const cell = { width: Math.floor(width * scale), height: Math.floor(height * scale) };
    return {
      columns,
      rows,
      cell,
      width: columns * cell.width + GAP_PX * (columns + 1),
      height: rows * (cell.height + LABEL_HEIGHT_PX) + GAP_PX * (rows + 1),
      cells: Array.from({ length: count }, (_, index) => ({
        x: GAP_PX + (index % columns) * (cell.width + GAP_PX),
        y: GAP_PX + Math.floor(index / columns) * (cell.height + LABEL_HEIGHT_PX + GAP_PX),
      })),
    };
  };

  const secondsLabel = (ms) => `${(ms / 1000).toFixed(1)}s`;

  const pad = (value) => String(value).padStart(2, '0');
  // 捨去而不是四捨五入：59.96 秒不能變成 60.0
  const clockLabel = (at) => {
    const date = new Date(at);
    return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}.${Math.floor(date.getMilliseconds() / 100)}`;
  };

  // 「14:03:22.4」→ 最近一次的那個時間；剛過午夜時指的是昨天。看不懂回 null
  const parseClock = ({ clock, now }) => {
    const match = /^([01]?\d|2[0-3]):([0-5]\d):([0-5]\d)(?:\.(\d{1,3}))?$/.exec(clock.trim());
    if (!match) return null;
    const [, hours, minutes, seconds, fraction = '0'] = match;
    const at = new Date(now).setHours(Number(hours), Number(minutes), Number(seconds), Number(fraction.padEnd(3, '0')));
    return at > now ? at - DAY_MS : at;
  };

  // 跟著拼圖一起給 Claude 的說明
  const describeClip = ({ picked, available, layout }) => {
    const first = picked[0].at;
    const last = picked.at(-1).at;
    return [
      `這段是 ${clockLabel(first)}～${clockLabel(last)}（${secondsLabel(last - first)}），挑了 ${picked.length} 格，${layout.columns} 欄 × ${layout.rows} 列，由左到右、由上到下。`,
      '每格上方左邊是從第一格起算的秒數，右邊是拍到的時刻。',
      picked.length === available
        ? '這段留下的畫面已經全部在圖上，再細也沒有了。'
        : `這段其實留了 ${available} 格；要細看某一小段，用 start_at 填那一格的時刻、seconds 填短一點（例如 1）再要一次（2 分鐘內有效）。`,
    ].join('\n');
  };

  // ---- 畫布 ----

  // draw({ context, size })：把畫面畫滿 size；回傳壓好的一格
  const makeEncoder = () => {
    const canvas = new OffscreenCanvas(1, 1);
    // 每張都要讀回來壓成 JPEG，放在一般記憶體比在顯示卡來回搬便宜
    const context = canvas.getContext('2d', { willReadFrequently: true });
    return async ({ width, height, draw }) => {
      const size = fitWithin({ width, height, maxSide: FRAME_MAX_SIDE_PX });
      if (canvas.width !== size.width || canvas.height !== size.height) Object.assign(canvas, size);
      draw({ context, size });
      return { blob: await canvas.convertToBlob({ type: 'image/jpeg', quality: FRAME_JPEG_QUALITY }), ...size };
    };
  };

  // 影格 → 壓好的一格（影格用完會關掉）。不直接 drawImage(影格)：那會繞到顯示卡轉色彩，實測 GPU 程序會一路快取到多 1 GB
  const makeFrameGrabber = () => {
    const encode = makeEncoder();
    const buffer = { pixels: null };
    return async (frame) => {
      const { visibleRect, displayWidth, displayHeight, rotation = 0 } = frame;
      if (buffer.pixels?.width !== visibleRect.width || buffer.pixels?.height !== visibleRect.height) buffer.pixels = new ImageData(visibleRect.width, visibleRect.height);
      await frame.copyTo(buffer.pixels.data, { format: 'RGBA' }).finally(() => frame.close());
      // copyTo 拿到的是沒轉過的畫素；有些手機（iPhone）把轉向另外記在影格上，要自己轉正
      const isSideways = rotation % 180 !== 0;
      const upright = fitWithin({ width: displayWidth, height: displayHeight, maxSide: FRAME_MAX_SIDE_PX });
      const raw = isSideways ? { width: upright.height, height: upright.width } : upright;
      const image = await createImageBitmap(buffer.pixels, { resizeWidth: raw.width, resizeHeight: raw.height });
      const draw = ({ context, size }) => {
        context.setTransform(1, 0, 0, 1, size.width / 2, size.height / 2);
        context.rotate((rotation * Math.PI) / 180);
        context.drawImage(image, -raw.width / 2, -raw.height / 2);
        image.close();
      };
      return encode({ width: displayWidth, height: displayHeight, draw });
    };
  };

  // 在 Worker 裡跑：一格一格拿，拍到的交給 onFrame
  const recordStream = async ({ readable, onFrame }) => {
    const reader = readable.getReader();
    const grab = makeFrameGrabber();
    let due = 0;
    for (;;) {
      const { done, value: frame } = await reader.read();
      if (done) return;
      const at = Date.now();
      if (at < due) {
        frame.close();
        continue;
      }
      due = nextDue({ due, at });
      onFrame({ at, ...(await grab(frame)) });
    }
  };

  // 放在 Worker：工坊縮到最小或被別的視窗蓋住時（手拿著手機常常就是這樣），頁面上壓 JPEG 會被瀏覽器限到每秒一次，Worker 不會；也不佔主執行緒
  const WORKER_MAIN = `
    onmessage = ({ data: readable }) =>
      self.__paPhoneClip.recordStream({ readable, onFrame: (frame) => postMessage({ frame }) }).catch((error) => postMessage({ error: String(error) }));`;
  const recordTrack = ({ track, signal, onFrame }) =>
    new Promise((resolve, reject) => {
      const url = URL.createObjectURL(new Blob([`(${phoneClip})(self);${WORKER_MAIN}`], { type: 'text/javascript' }));
      const worker = new Worker(url);
      URL.revokeObjectURL(url);
      const fail = (message) => {
        worker.terminate();
        reject(new Error(message));
      };
      worker.onmessage = ({ data: { frame, error } }) => {
        if (signal.aborted) return;
        if (error) fail(error);
        else onFrame(frame);
      };
      worker.onerror = (event) => fail(event.message);
      signal.addEventListener('abort', () => {
        worker.terminate();
        resolve();
      });
      const { readable } = new MediaStreamTrackProcessor({ track });
      worker.postMessage(readable, [readable]);
    });

  const recordVideo = async ({ video, signal, onFrame }) => {
    const encode = makeEncoder();
    while (!signal.aborted) {
      const at = Date.now();
      if (video.videoWidth) {
        const image = await encode({ width: video.videoWidth, height: video.videoHeight, draw: ({ context, size }) => context.drawImage(video, 0, 0, size.width, size.height) });
        if (signal.aborted) return;
        onFrame({ at, ...image });
      }
      await new Promise((resolve) => setTimeout(resolve, Math.max(0, at + FRAME_INTERVAL_MS - Date.now())));
    }
  };

  // 一直拍到 signal 中止；每拍到一格呼叫 onFrame。手機頁（換鏡頭時影像軌會換掉）與 Mac 的 WebView（沒有 MediaStreamTrackProcessor）改從 <video> 定時擷取
  const record = ({ video, track, signal, onFrame }) =>
    track && 'MediaStreamTrackProcessor' in root ? recordTrack({ track, signal, onFrame }) : recordVideo({ video, signal, onFrame });

  const composeSheet = async (picked) => {
    const layout = layoutOf({ count: picked.length, width: picked[0].width, height: picked[0].height });
    const canvas = new OffscreenCanvas(layout.width, layout.height);
    const context = canvas.getContext('2d');
    context.fillStyle = '#000';
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.textBaseline = 'middle';
    const images = await Promise.all(picked.map(({ blob }) => createImageBitmap(blob)));
    images.forEach((image, index) => {
      const { x, y } = layout.cells[index];
      const labelY = y + LABEL_HEIGHT_PX / 2;
      context.fillStyle = '#ffd75e';
      context.font = 'bold 22px sans-serif';
      context.textAlign = 'left';
      context.fillText(secondsLabel(picked[index].at - picked[0].at), x + 4, labelY);
      context.fillStyle = '#ccc';
      context.font = '16px sans-serif';
      context.textAlign = 'right';
      context.fillText(clockLabel(picked[index].at), x + layout.cell.width - 4, labelY);
      // 中途換鏡頭或轉手機，長寬比會跟第一格不同：等比縮放置中，不要拉扁
      const scale = Math.min(layout.cell.width / image.width, layout.cell.height / image.height);
      const size = { width: image.width * scale, height: image.height * scale };
      context.drawImage(image, x + (layout.cell.width - size.width) / 2, y + LABEL_HEIGHT_PX + (layout.cell.height - size.height) / 2, size.width, size.height);
      image.close();
    });
    return { blob: await canvas.convertToBlob({ type: 'image/png' }), layout };
  };

  root.__paPhoneClip = {
    KEEP_MS, DEFAULT_CELLS, MAX_CELLS,
    keepRecent, nextDue, framesBetween, pickFrames, cellsForRecording, fitWithin, layoutOf, secondsLabel, clockLabel, parseClock, describeClip,
    record, recordStream, composeSheet,
  };
})(window);
