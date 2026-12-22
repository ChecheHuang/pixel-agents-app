#!/usr/bin/env python3
"""打包內建（Rust）server 要的檔案成 server-bundle.zip，給主程式內嵌（見 src/backend.rs、build.rs 的 PA_SERVER_BUNDLE_ZIP）。

用法：python scripts/build-server-bundle.py --dist <dist 資料夾> --hook <pixel-agents-hook(.exe)> --out <server-bundle.zip>

- --dist：pixel-agents 建好的 dist/（要有 webview/index.html 與 assets/）。只打包這兩個資料夾，cli.js 等 Node 的東西不要。
- --hook：`cargo build --release -p pixel-agents-server --bin pixel-agents-hook` 的成品。
- zip 內容：bundle-id.txt、dist/webview/**、dist/assets/**、bin/pixel-agents-hook(.exe)。
- bundle-id 是內容的雜湊：內容一變，使用者下次開就解到新資料夾，舊的被清掉（src/bundled_archive.rs）。

暫時的：Node 拿掉之前，內建 server 只在 PIXEL_AGENTS_BACKEND=rust 時用到（見 docs/takeover-node-removal.md）。
"""
import argparse
import hashlib
import stat
import sys
import zipfile
from pathlib import Path

DIST_PARTS = ("webview", "assets")
FILE_MODE = stat.S_IFREG | 0o644
EXECUTABLE_MODE = stat.S_IFREG | 0o755


def bundle_files(dist, hook):
    """(zip 裡的名稱, 本機路徑, 權限)，依名稱排序：雜湊才不會因為走訪順序不同而變"""
    entries = [
        (f"dist/{path.relative_to(dist).as_posix()}", path, FILE_MODE)
        for part in DIST_PARTS
        for path in (dist / part).rglob("*")
        if path.is_file()
    ]
    entries.append((f"bin/{hook.name}", hook, EXECUTABLE_MODE))
    return sorted(entries, key=lambda entry: entry[0])


def content_id(entries):
    digest = hashlib.sha256()
    for name, path, _ in entries:
        digest.update(name.encode("utf-8") + b"\0")
        digest.update(hashlib.sha256(path.read_bytes()).digest())
    return f"server-{digest.hexdigest()[:16]}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dist", required=True, type=Path)
    parser.add_argument("--hook", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    dist = args.dist.resolve()
    if not (dist / "webview" / "index.html").is_file() or not (dist / "assets").is_dir():
        sys.exit(f"{dist} 不是建好的 pixel-agents dist（要有 webview/index.html 與 assets/）")
    hook = args.hook.resolve()
    if not hook.is_file():
        sys.exit(f"找不到 hook 程式：{hook}")

    entries = bundle_files(dist, hook)
    bundle_id = content_id(entries)
    out = args.out.resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        zf.writestr("bundle-id.txt", bundle_id)
        for name, path, mode in entries:
            info = zipfile.ZipInfo.from_file(path, name)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = (mode & 0xFFFF) << 16
            zf.writestr(info, path.read_bytes(), compresslevel=9)
    print(f"寫出 {out}（{out.stat().st_size / 1e6:.1f} MB，{len(entries)} 個檔案）")
    print(f"bundle-id：{bundle_id}")


if __name__ == "__main__":
    main()
