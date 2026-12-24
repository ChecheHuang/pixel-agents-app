"""把 raw/<name>/＋.json（鏡頭、字幕、快轉的時間點）做成成品：out/<name>.<lang>.mp4 與 .gif
用法：python render.py <name> [zh en]"""
import json, os, subprocess, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = 'C:/demo'
SRC_W, SRC_H = 1600, 1000
OUT_W, OUT_H, OUT_FPS = 1280, 800, 30
GIF_W, GIF_FPS, GIF_LIMIT = 800, 12, 2_300_000
FONTS = {'zh': ('C:/Windows/Fonts/msjhbd.ttc', 40), 'en': ('C:/Windows/Fonts/segoeuib.ttf', 40)}


class Track:
    """一個頁面錄到的畫面：給時間就拿當時的那一格（畫面沒變時不會有新的一格）"""

    def __init__(self, name, data):
        self.folder, self.rect, self.frames = f'{ROOT}/raw/{name}/{data["label"]}', data['rect'], data['frames']
        self.phone = data['label'] == 'phone'
        self.index, self.loaded, self.image = 0, -1, None

    def at(self, t):
        while self.index + 1 < len(self.frames) and self.frames[self.index + 1]['t'] <= t:
            self.index += 1
        # 主畫面沒動時不會有新的一格：第一格之前就用第一格；疊上去的頁面（內建瀏覽器）則是還沒出現（剛接上到吐出第一格會慢一兩秒，這段先用第一格）
        if not self.frames or (self.rect and not self.phone and self.frames[self.index]['t'] > t + 3):
            return None
        if self.loaded != self.index:
            self.image = Image.open(f'{self.folder}/{self.frames[self.index]["file"]}').convert('RGB')
            self.loaded = self.index
        return self.image


def draw_phone(base, screen, rect):
    """手機：右半邊鋪底色，畫黑色圓角機身，螢幕貼進去"""
    x, y, w, h = rect
    draw = ImageDraw.Draw(base)
    draw.rectangle((SRC_W - 648, 0, SRC_W, SRC_H), fill=(38, 34, 74))
    draw.rounded_rectangle((x - 16, y - 16, x + w + 16, y + h + 16), 54, fill=(8, 8, 14), outline=(120, 118, 150), width=3)
    mask = Image.new('L', (w, h), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, w - 1, h - 1), 38, fill=255)
    base.paste(screen.resize((w, h), Image.LANCZOS), (x, y), mask)


def compose(tracks, t, has_overlays=True):
    base = tracks[0].at(t)
    if base.size != (SRC_W, SRC_H):
        base = base.resize((SRC_W, SRC_H), Image.LANCZOS)
    for track in tracks[1:] if has_overlays else []:
        image = track.at(t)
        if image is None:
            continue
        x, y, w, h = (round(v) for v in track.rect)
        base = base.copy()
        if track.phone:
            draw_phone(base, image, (x, y, w, h))
            continue
        base.paste(image.resize((w, h), Image.LANCZOS) if image.size != (w, h) else image, (x, y))
    return base


def build_timeline(events):
    """輸出時間 → 原始時間：每段 (輸出起點, 原始起點, 倍速)"""
    end = next(e['t'] for e in events if e['kind'] == 'end')
    points = [(0.0, 1.0)] + [(e['t'], e['rate']) for e in events if e['kind'] == 'speed'] + [(end, 0)]
    pieces, out = [], 0.0
    for (start, rate), (stop, _) in zip(points, points[1:]):
        if rate > 0 and stop > start:
            pieces.append((out, start, stop, rate))
            out += (stop - start) / rate
    return pieces, out


def raw_time(pieces, t):
    for out, start, stop, rate in reversed(pieces):
        if t >= out - 1e-9:
            return min(stop, start + (t - out) * rate)
    return pieces[0][1]


def out_time(pieces, raw):
    best = 0.0
    for out, start, stop, rate in pieces:
        if raw >= start:
            best = out + (min(raw, stop) - start) / rate
    return best


def ease(p):
    p = max(0.0, min(1.0, p))
    return 4 * p ** 3 if p < 0.5 else 1 - (-2 * p + 2) ** 3 / 2


def camera_at(cams, t):
    x, y, zoom = 800.0, 500.0, 1.0
    for at, cx, cy, cz, dur in cams:
        if t < at:
            break
        p = ease((t - at) / dur)
        x, y, zoom = x + (cx - x) * p, y + (cy - y) * p, zoom + (cz - zoom) * p
    return x, y, zoom


def crop_box(x, y, zoom):
    w, h = SRC_W / zoom, SRC_H / zoom
    left = min(max(0, x - w / 2), SRC_W - w)
    top = min(max(0, y - h / 2), SRC_H - h)
    return left, top, left + w, top + h


def caption_image(text, lang):
    path, size = FONTS[lang]
    font = ImageFont.truetype(path, size)
    probe = ImageDraw.Draw(Image.new('RGB', (1, 1)))
    while probe.textlength(text, font=font) > OUT_W - 120:
        size -= 2
        font = ImageFont.truetype(path, size)
    width = int(probe.textlength(text, font=font)) + 64
    image = Image.new('RGBA', (width, 76), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    draw.rounded_rectangle((0, 0, width - 1, 75), 16, fill=(18, 16, 34, 235), outline=(139, 123, 255, 255), width=3)
    draw.text((width / 2, 37), text, font=font, fill=(255, 255, 255, 255), anchor='mm')
    return image


def small_label(text, lang):
    font = ImageFont.truetype(FONTS[lang][0], 20)
    width = int(ImageDraw.Draw(Image.new('RGB', (1, 1))).textlength(text, font=font)) + 24
    image = Image.new('RGBA', (width, 34), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    draw.rounded_rectangle((0, 0, width - 1, 33), 8, fill=(0, 0, 0, 170))
    draw.text((width / 2, 16), text, font=font, fill=(255, 255, 255, 230), anchor='mm')
    return image


def render(name, langs):
    recorded = json.load(open(f'{ROOT}/raw/{name}.json', encoding='utf-8'))
    # 別的程式的視窗（ffmpeg 錄的）：固定張數，換算成每格的時間
    windows = [
        {**data, 'frames': [{'file': file, 't': data['from'] + i / data['fps']} for i, file in enumerate(sorted(os.listdir(f'{ROOT}/raw/{name}/{data["label"]}')))]}
        for data in recorded.get('windowTracks', [])
    ]
    events, tracks = recorded['events'], [Track(name, data) for data in recorded['tracks'] + windows]
    pieces, total = build_timeline(events)
    cams = [(out_time(pieces, e['t']), e['x'], e['y'], e['zoom'], e['ms'] / 1000) for e in events if e['kind'] == 'cam']
    says = [(out_time(pieces, e['t']), e) for e in events if e['kind'] == 'say']
    images = {(i, lang): caption_image(e[lang], lang) for i, (_, e) in enumerate(says) for lang in langs if e[lang]}
    writers = {lang: subprocess.Popen(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', f'{OUT_W}x{OUT_H}', '-r', str(OUT_FPS), '-i', '-', '-c:v', 'libx264', '-crf', '20', '-preset', 'slow', '-pix_fmt', 'yuv420p', '-movflags', '+faststart', f'{ROOT}/out/{name}.{lang}.mp4'], stdin=subprocess.PIPE) for lang in langs}

    # 示意畫面的註明：從那一刻起一直顯示在左上角
    noted = next((e for e in events if e['kind'] == 'mark'), None)
    marks = {lang: small_label(noted[lang], lang) for lang in langs} if noted else {}
    mark_from = out_time(pieces, noted['t']) if noted else 0
    count = int(total * OUT_FPS)
    for n in range(count):
        t = n / OUT_FPS
        now = raw_time(pieces, t)
        has_overlays = next((e['isShown'] for e in reversed(events) if e['kind'] == 'overlays' and e['t'] <= now), True)
        view = compose(tracks, now, has_overlays).resize((OUT_W, OUT_H), Image.LANCZOS, box=crop_box(*camera_at(cams, t)))
        active = max((i for i, (at, _) in enumerate(says) if at <= t), default=None)
        for lang, writer in writers.items():
            shown = view
            caption = images.get((active, lang))
            if caption is not None:
                rise = 1 if active == 0 else ease((t - says[active][0]) / 0.3)
                shown = view.copy()
                faded = caption.copy()
                faded.putalpha(faded.getchannel('A').point(lambda a: int(a * rise)))
                shown.paste(faded, ((OUT_W - caption.width) // 2, 28 if says[active][1].get('pos') == 'top' else OUT_H - 104 + int((1 - rise) * 16)), faded)
            mark = marks.get(lang)
            if mark is not None and mark_from <= t:
                shown = shown.copy() if shown is view else shown
                shown.paste(mark, (16, 16), mark)
            writer.stdin.write(np.asarray(shown).tobytes())
    for writer in writers.values():
        writer.stdin.close()
        writer.wait()


def make_gif(name, lang):
    """從 mp4 轉 gif：太大就依序降張數、顏色、寬度"""
    source, target = f'{ROOT}/out/{name}.{lang}.mp4', f'{ROOT}/out/{name}.{lang}.gif'
    for width, fps, colors in ((GIF_W, GIF_FPS, 160), (GIF_W, 10, 128), (720, 10, 96), (720, 8, 64), (640, 8, 64)):
        graph = f'fps={fps},scale={width}:-2:flags=lanczos,split[a][b];[a]palettegen=max_colors={colors}:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle'
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', '-i', source, '-filter_complex', graph, target], check=True)
        if os.path.getsize(target) <= GIF_LIMIT:
            break
    print(f'{name}.{lang}: mp4 {os.path.getsize(source) / 1e6:.2f} MB，gif {os.path.getsize(target) / 1e6:.2f} MB（{width} 寬 {fps} fps {colors} 色）')


def sheet(name, lang, picks=9):
    """把成品抽成一張總覽圖，方便檢查"""
    total = float(subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', f'{ROOT}/out/{name}.{lang}.mp4'], capture_output=True, text=True).stdout)
    subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', '-i', f'{ROOT}/out/{name}.{lang}.mp4', '-vf', f'fps={picks / total:.5f},scale=640:-1,tile=3x{-(-picks // 3)}', '-frames:v', '1', f'{ROOT}/out/{name}.{lang}.sheet.png'], check=True)


if __name__ == '__main__':
    os.makedirs(f'{ROOT}/out', exist_ok=True)
    chosen = sys.argv[2:] or ['zh', 'en']
    render(sys.argv[1], chosen)
    for lang in chosen:
        make_gif(sys.argv[1], lang)
        sheet(sys.argv[1], lang)
