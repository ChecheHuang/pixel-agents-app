"""把各段成品剪成總覽影片：痛點開頭 → 七段功能 → 結尾（名稱、支援系統、下載位置）。
用法：python -X utf8 overview.py [zh en]，產出 C:/demo/out/overview.<lang>.mp4 與總覽圖。先跑過各段的 render.py。
只取每段的重點，等待的部分剪掉；片段的秒數對著 out/<name>.<lang>.mp4，重錄之後要重新對。
要放得進 GitHub 的附件（免費帳號影片上限 10 MB），太大就自動降畫質。"""
import os, subprocess, sys
from PIL import Image, ImageDraw, ImageEnhance, ImageFilter, ImageFont
import numpy as np
from render import OUT_FPS, OUT_H, OUT_W, ROOT, caption_image, ease, sheet

SIZE_LIMIT = 9_500_000
# (片段, [(起, 迄)…])；None＝整段
CLIPS = [
    ('office', None),
    ('team', None),
    ('worktree', [(0.5, 4.0), (4.9, 6.3), (7.0, 9.0), (10.0, 11.8), (13.0, 14.9), (16.0, 18.3)]),
    ('browser', None),
    ('desktop', [(0.6, 2.0), (4.4, 6.4), (8.0, 10.5), (14.6, 18.6), (22.3, 23.9), (24.5, 26.3)]),
    ('phone', None),
    ('share', [(1.0, 4.4), (7.0, 14.9), (15.0, 17.2)]),
]
TEXT = {
    'zh': {
        'ask': '同時開五個 Claude，現在是誰在等你？',
        'answer': '讓它們坐進同一間辦公室',
        'name': '工坊',
        'tagline': '一個畫面，看顧所有 Claude Code agent',
        'systems': 'Windows 10／11　·　macOS（Apple 晶片）',
        'where': '免費開源，到 GitHub 下載',
    },
    'en': {
        'ask': 'Five Claudes running. Which one is waiting for you?',
        'answer': 'Put them all in one office',
        'name': 'Workshop',
        'tagline': 'Every Claude Code agent, in one view',
        'systems': 'Windows 10 / 11  ·  macOS (Apple silicon)',
        'where': 'Free and open source. Get it on GitHub',
    },
}
URL = 'github.com/ChecheHuang/pixel-agents-app'
BOLD = {'zh': 'C:/Windows/Fonts/msjhbd.ttc', 'en': 'C:/Windows/Fonts/segoeuib.ttf'}
MONO = 'C:/Windows/Fonts/consola.ttf'
INK, PANEL, LINE, ACCENT = (18, 16, 34), (30, 30, 46), (74, 74, 106), (139, 123, 255)

INTRO_SECONDS, ANSWER_AT = 5.6, 3.6
OUTRO_SECONDS = 5.5
# 開頭的五個終端機（示意）：位置、標題、內容。只有一個停在問題上，混在裡面看不出來
WINDOWS = [
    ((60, 60), 'claude - shop', ['> add a coupon field', '', '* Reading checkout.ts', '* Editing cart.ts  +24 -3', '* Running tests...']),
    ((690, 40), 'claude - api', ['> count orders', '', '* Reading server.js', '* Thinking... (41s)']),
    ((330, 200), 'claude - blog', ['> fix the typos', '', '* Editing post.md  +6 -6', '* Searching for "teh"', '* Editing about.md  +1 -1']),
    ((770, 330), 'claude - weather', ['> show the temperature', '', 'Celsius or Fahrenheit?', '> 1. Celsius', '  2. Fahrenheit']),
    ((110, 390), 'claude - notes', ['> add dark mode', '', '* Editing style.css  +18 -2', '* Running build...']),
]
WINDOW_SIZE = (450, 270)


def font(path, size):
    return ImageFont.truetype(path, size)


def terminal_window(title, lines):
    width, height = WINDOW_SIZE
    image = Image.new('RGB', WINDOW_SIZE, PANEL)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, width, 34), fill=(44, 44, 66))
    for index, color in enumerate(((255, 95, 87), (254, 188, 46), (40, 200, 64))):
        draw.ellipse((14 + index * 20, 12, 25 + index * 20, 23), fill=color)
    draw.text((width / 2, 17), title, font=font(MONO, 17), fill=(200, 200, 220), anchor='mm')
    for row, line in enumerate(lines):
        draw.text((18, 54 + row * 32), line, font=font(MONO, 21), fill=(235, 235, 245) if line[:1] in ('>', 'C', ' ') else (150, 150, 180))
    draw.rectangle((0, 0, width - 1, height - 1), outline=LINE, width=2)
    return image


def with_alpha(image, alpha):
    faded = image.copy()
    faded.putalpha(faded.getchannel('A').point(lambda value: int(value * alpha)))
    return faded


def paste_center(base, image, y, alpha=1.0):
    base.paste(image, ((OUT_W - image.width) // 2, y), with_alpha(image, alpha))


def intro_frames(lang):
    windows = [(position, terminal_window(title, lines)) for position, title, lines in WINDOWS]
    ask, answer = caption_image(TEXT[lang]['ask'], lang), caption_image(TEXT[lang]['answer'], lang)
    for n in range(int(INTRO_SECONDS * OUT_FPS)):
        t = n / OUT_FPS
        frame = Image.new('RGB', (OUT_W, OUT_H), INK)
        for index, ((x, y), window) in enumerate(windows):
            shown = ease((t - index * 0.28) / 0.35)
            if shown > 0:
                frame.paste(window, (x, y + int((1 - shown) * 40)), Image.new('L', window.size, int(255 * shown)))
        # 答案出現時窗戶退到後面
        fade = ease((t - ANSWER_AT) / 0.5)
        if fade > 0:
            frame = Image.blend(frame, Image.new('RGB', frame.size, INK), 0.8 * fade)
        paste_center(frame, ask, OUT_H - 104, ease((t - 1.2) / 0.3) * (1 - fade))
        if fade > 0:
            paste_center(frame, answer, OUT_H // 2 - 38, fade)
        yield frame


def text_line(text, path, size, color):
    face = font(path, size)
    width = int(ImageDraw.Draw(Image.new('RGB', (1, 1))).textlength(text, font=face)) + 8
    image = Image.new('RGBA', (width, int(size * 1.5)), (0, 0, 0, 0))
    ImageDraw.Draw(image).text((width / 2, size * 0.75), text, font=face, fill=(*color, 255), anchor='mm')
    return image


def outro_frames(lang):
    """背景是辦公室開場的那一格，壓暗、模糊"""
    first = subprocess.run(['ffmpeg', '-loglevel', 'error', '-i', f'{ROOT}/out/office.{lang}.mp4', '-frames:v', '1', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-'], capture_output=True, check=True).stdout
    # 裁掉底下的字幕再放大，不然糊掉的字幕框還看得到
    office = Image.frombytes('RGB', (OUT_W, OUT_H), first).crop((80, 0, 80 + 1088, 680)).resize((OUT_W, OUT_H), Image.LANCZOS)
    back = ImageEnhance.Brightness(office.filter(ImageFilter.GaussianBlur(6))).enhance(0.32)
    text = TEXT[lang]
    lines = [
        (150, 0.1, text_line(text['name'], BOLD[lang], 120, (255, 255, 255))),
        (345, 0.4, text_line(text['tagline'], BOLD[lang], 40, (225, 222, 255))),
        (450, 0.7, text_line(text['systems'], BOLD[lang], 28, (180, 178, 210))),
        (560, 1.0, text_line(text['where'], BOLD[lang], 30, (225, 222, 255))),
        (610, 1.0, text_line(URL, BOLD['en'], 40, ACCENT)),
    ]
    for n in range(int(OUTRO_SECONDS * OUT_FPS)):
        t = n / OUT_FPS
        frame = back.copy()
        for y, start, line in lines:
            shown = ease((t - start) / 0.5)
            if shown > 0:
                paste_center(frame, line, y + int((1 - shown) * 16), shown)
        yield frame


def encoder(target, crf):
    return ['-c:v', 'libx264', '-crf', str(crf), '-preset', 'slow', '-pix_fmt', 'yuv420p', '-r', str(OUT_FPS), '-movflags', '+faststart', target]


def write_frames(frames, target):
    writer = subprocess.Popen(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', f'{OUT_W}x{OUT_H}', '-r', str(OUT_FPS), '-i', '-', *encoder(target, 12)], stdin=subprocess.PIPE)
    for frame in frames:
        writer.stdin.write(np.asarray(frame).tobytes())
    writer.stdin.close()
    if writer.wait() != 0:
        raise RuntimeError(f'寫不出 {target}')


def build(lang):
    out = f'{ROOT}/out'
    intro, outro, target = f'{out}/intro.{lang}.mp4', f'{out}/outro.{lang}.mp4', f'{out}/overview.{lang}.mp4'
    write_frames(intro_frames(lang), intro)
    write_frames(outro_frames(lang), outro)
    pieces = [(intro, None)] + [(f'{out}/{name}.{lang}.mp4', cut) for name, cuts in CLIPS for cut in (cuts or [None])] + [(outro, None)]
    inputs = [part for path, _ in pieces for part in ('-i', path)]
    trims = [f'[{i}:v]' + (f'trim={cut[0]}:{cut[1]},' if cut else '') + f'setpts=PTS-STARTPTS,fps={OUT_FPS},setsar=1[v{i}]' for i, (_, cut) in enumerate(pieces)]
    graph = ';'.join(trims) + ';' + ''.join(f'[v{i}]' for i in range(len(pieces))) + f'concat=n={len(pieces)}:v=1:a=0[out]'
    for crf in (21, 23, 25, 27, 29):
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', *inputs, '-filter_complex', graph, '-map', '[out]', *encoder(target, crf)], check=True)
        if os.path.getsize(target) <= SIZE_LIMIT:
            break
    print(f'overview.{lang}: {os.path.getsize(target) / 1e6:.2f} MB（crf {crf}）')
    sheet('overview', lang, 45)


if __name__ == '__main__':
    for lang in sys.argv[1:] or ['zh', 'en']:
        build(lang)
