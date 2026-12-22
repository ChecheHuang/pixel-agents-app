#!/usr/bin/env python3
"""打包「內附的 Node.js ＋ 已裝好的 pixel-agents」成一個 runtime.zip，給主程式內嵌（見 src/runtime.rs）。

用法：python scripts/build-runtime.py --platform win32-x64|darwin-arm64 --out <runtime.zip>

- Node 版本釘在下面的 NODE_VERSION，下載後比對官方 SHASUMS256.txt。
- pixel-agents 直接從子模組 pixel-agents/ 打包（npm pack）；子模組沒抓下來時才用 src/main.rs 的
  PIXEL_AGENTS_VERSION、PIXEL_AGENTS_PACKAGE 指的那一版 GitHub Release。
- 只能在目標平台本機打包：node-pty 的預編譯檔（@lydell/node-pty-<平台>）由 npm 依本機平台挑。
- zip 內容：node.exe／node、server/node_modules/**、bundle-id.txt（主程式靠它判斷解壓縮過沒有）。
"""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

# 22 是 LTS（Jod），pixel-agents 要求 >=20。升級時改這裡，bundle-id 會跟著變，使用者下次開啟會重新解壓縮
NODE_VERSION = "22.24.0"
# zip 內容的排法有變（不是 Node／pixel-agents 版本變）時加一，讓已解壓縮的舊資料夾失效
LAYOUT_REVISION = 1

ROOT = Path(__file__).resolve().parent.parent

PLATFORMS = {
    "win32-x64": {
        "archive": "node-v{v}-win-x64.zip",
        "host": ("win32", {"AMD64", "x86_64"}),
        "node_in_archive": "node-v{v}-win-x64/node.exe",
        "node_name": "node.exe",
    },
    "darwin-arm64": {
        "archive": "node-v{v}-darwin-arm64.tar.gz",
        "host": ("darwin", {"arm64"}),
        "node_in_archive": "node-v{v}-darwin-arm64/bin/node",
        "node_name": "node",
    },
}

EXECUTABLE_MODE = 0o100755


def main_rs_constant(name):
    source = (ROOT / "src" / "main.rs").read_text(encoding="utf-8")
    match = re.search(rf'const {name}: &str = "([^"]+)"', source)
    if not match:
        sys.exit(f"src/main.rs 找不到 {name}")
    return match.group(1)


def pixel_agents_version():
    return main_rs_constant("PIXEL_AGENTS_VERSION")


def pixel_agents_package(version):
    return main_rs_constant("PIXEL_AGENTS_PACKAGE").replace("{version}", version)


FORK = ROOT / "pixel-agents"


def fork_is_checked_out():
    """子模組有抓下來就直接從它打包，不必先把 fork 發成 GitHub Release；沒抓（例如只 clone 了工坊）才用 Release 的檔案"""
    return (FORK / "package.json").is_file()


def fork_identity():
    """版本加 commit：fork 改了但沒升版本號時，bundle-id 也要變，使用者下次開啟才會換成新的"""
    version = json.loads((FORK / "package.json").read_text(encoding="utf-8"))["version"]
    revision = subprocess.run(
        ["git", "-C", str(FORK), "rev-parse", "--short", "HEAD"], check=True, capture_output=True, text=True
    ).stdout.strip()
    return f"{version}-{revision}"


def pack_fork(npm, target_dir):
    """把子模組建成 .tgz（npm pack 會先跑它的 prepack：型別檢查、lint、建置）"""
    env = {**os.environ, "npm_config_update_notifier": "false"}
    if not (FORK / "node_modules").is_dir():
        subprocess.run([npm, "ci", "--no-audit", "--no-fund", "--loglevel=error"], cwd=FORK, check=True, env=env)
    subprocess.run([npm, "pack", "--pack-destination", str(target_dir), "--loglevel=error"], cwd=FORK, check=True, env=env)
    return next(target_dir.glob("pixel-agents-*.tgz"))


def download(url, target):
    print(f"下載 {url}")
    with urllib.request.urlopen(url, timeout=120) as response, open(target, "wb") as out:
        shutil.copyfileobj(response, out)


def sha256_of(path):
    digest = hashlib.sha256()
    with open(path, "rb") as file:
        for chunk in iter(lambda: file.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def fetch_node_archive(spec, cache_dir):
    name = spec["archive"].format(v=NODE_VERSION)
    base = f"https://nodejs.org/dist/v{NODE_VERSION}"
    cache_dir.mkdir(parents=True, exist_ok=True)
    sums = cache_dir / f"SHASUMS256-v{NODE_VERSION}.txt"
    if not sums.is_file():
        download(f"{base}/SHASUMS256.txt", sums)
    expected = next(
        (line.split()[0] for line in sums.read_text(encoding="utf-8").splitlines() if line.endswith(f"  {name}")),
        None,
    )
    if not expected:
        sys.exit(f"SHASUMS256.txt 裡找不到 {name}")
    archive = cache_dir / name
    if not archive.is_file() or sha256_of(archive) != expected:
        download(f"{base}/{name}", archive)
    if sha256_of(archive) != expected:
        sys.exit(f"{name} 的 SHA-256 跟官方公布的不一樣，不使用")
    return archive


def extract_node(spec, archive, target_file):
    member = spec["node_in_archive"].format(v=NODE_VERSION)
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as zf, zf.open(member) as src, open(target_file, "wb") as out:
            shutil.copyfileobj(src, out)
    else:
        with tarfile.open(archive) as tf:
            src = tf.extractfile(member)
            if src is None:
                sys.exit(f"{archive.name} 裡找不到 {member}")
            with src, open(target_file, "wb") as out:
                shutil.copyfileobj(src, out)
    target_file.chmod(0o755)


def install_server(staging, package):
    """package：npm 認得的套件位置（網址或本機的 .tgz）"""
    npm = shutil.which("npm")
    if not npm:
        sys.exit("找不到 npm：打包 runtime 的這台機器需要 Node.js")
    server_dir = staging / "server"
    server_dir.mkdir()
    subprocess.run(
        [npm, "install", str(package), "--prefix", str(server_dir),
         "--omit=dev", "--no-audit", "--no-fund", "--loglevel=error"],
        check=True,
        env={**os.environ, "npm_config_update_notifier": "false"},
    )
    # npm install 會順手留下 package.json／lock，跑 server 用不到
    for leftover in ("package.json", "package-lock.json"):
        (server_dir / leftover).unlink(missing_ok=True)


def entry_mode(path, is_node):
    """zip 內的檔案權限。Mac 的 node、node-pty 的 spawn-helper 沒有執行位元就跑不起來，所以 Unix 上照原檔保留"""
    if is_node:
        return EXECUTABLE_MODE
    if platform.system() == "Windows":
        return stat.S_IFREG | 0o644
    return stat.S_IFREG | (path.stat().st_mode & 0o777)


def write_zip(staging, out_path, bundle_id):
    out_path.parent.mkdir(parents=True, exist_ok=True)
    files = sorted(p for p in staging.rglob("*") if p.is_file())
    with zipfile.ZipFile(out_path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        zf.writestr("bundle-id.txt", bundle_id)
        for path in files:
            info = zipfile.ZipInfo.from_file(path, path.relative_to(staging).as_posix())
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = (entry_mode(path, is_node=path.parent == staging and path.name in ("node", "node.exe")) & 0xFFFF) << 16
            with open(path, "rb") as src:
                zf.writestr(info, src.read(), compresslevel=9)
    print(f"寫出 {out_path}（{out_path.stat().st_size / 1e6:.1f} MB，{len(files)} 個檔案）")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--platform", required=True, choices=sorted(PLATFORMS))
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cache-dir", type=Path, default=ROOT / "target" / "runtime-cache")
    args = parser.parse_args()

    spec = PLATFORMS[args.platform]
    host_os, host_machines = spec["host"]
    if sys.platform != host_os or platform.machine() not in host_machines:
        sys.exit(f"{args.platform} 的 runtime 要在該平台本機打包（目前是 {sys.platform}/{platform.machine()}）")

    is_from_fork = fork_is_checked_out()
    pa_version = fork_identity() if is_from_fork else pixel_agents_version()
    bundle_id = f"node{NODE_VERSION}-pa{pa_version}-{args.platform}-r{LAYOUT_REVISION}"
    archive = fetch_node_archive(spec, args.cache_dir)
    with tempfile.TemporaryDirectory(prefix="pa-runtime-") as tmp, tempfile.TemporaryDirectory(prefix="pa-pack-") as pack:
        staging = Path(tmp)
        extract_node(spec, archive, staging / spec["node_name"])
        package = pack_fork(shutil.which("npm"), Path(pack)) if is_from_fork else pixel_agents_package(pa_version)
        install_server(staging, package)
        write_zip(staging, args.out.resolve(), bundle_id)
    print(f"bundle-id：{bundle_id}")


if __name__ == "__main__":
    main()
