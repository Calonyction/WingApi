#!/usr/bin/env python3
"""构建 Windows 和 Linux 桌面端及同版本 CLI。只打包指定的程序、图标与许可证。"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

from release_build import OUT, ROOT, build, licenses


def deb(stage, version, arch):
    tree = stage.parent / "deb"
    (tree / "DEBIAN").mkdir(parents=True)
    (tree / "DEBIAN/control").write_text(f"""Package: wapi
Version: {version}
Architecture: {arch}
Maintainer: Wapi
Description: Wapi desktop API client and CLI
Depends: libc6, libgcc-s1, libfontconfig1, libx11-6, libx11-xcb1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libxi6, libxcursor1, libxrandr2, libwayland-client0
Recommends: ca-certificates, git, openssl, xdg-utils
""")
    for name in ["wapi", "wapi-desktop"]:
        (tree / "usr/bin").mkdir(parents=True, exist_ok=True)
        shutil.copy2(stage / name, tree / "usr/bin")
    shutil.copytree(stage / "Licenses", tree / "usr/share/doc/wapi")
    icons = tree / "usr/share/icons/hicolor/scalable/apps"
    icons.mkdir(parents=True)
    shutil.copy2(stage / "Wapi.svg", icons / "wapi.svg")
    apps = tree / "usr/share/applications"
    apps.mkdir(parents=True)
    (apps / "wapi.desktop").write_text("""[Desktop Entry]
Type=Application
Name=Wapi
Exec=wapi-desktop
Icon=wapi
Terminal=false
Categories=Development;Network;
""")
    subprocess.run(["dpkg-deb", "--root-owner-group", "--build", tree,
                    OUT / f"wapi_{version}_{arch}.deb"], check=True)


def portable_owner(info):
    # 保留文件权限，移除打包机的用户和组标识。
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    return info


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Rust 目标三元组，默认使用本机平台")
    args = parser.parse_args()
    host = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True).split("host: ")[1].splitlines()[0]
    target = args.target or host
    arch = target.split("-")[0]
    windows = "-windows-" in target
    if arch not in ("x86_64", "aarch64") or not (windows or "-linux-gnu" in target):
        parser.error("仅支持 Windows 和 Linux GNU 的 x86_64 或 aarch64")
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps",
                          "--format-version=1"], cwd=ROOT))
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "wapi-desktop")
    binaries = build(args.target)
    name = f"Wapi-{version}-{'Windows' if windows else 'Linux'}-{arch}"
    OUT.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        stage = Path(tmp) / "Wapi"
        licenses(stage / "Licenses")
        for binary in ("wapi", "wapi-desktop"):
            shutil.copyfile(binaries[binary], stage / binaries[binary].name)
            (stage / binaries[binary].name).chmod(0o755)
        if windows:
            with zipfile.ZipFile(OUT / (name + ".zip"), "w", zipfile.ZIP_DEFLATED) as archive:
                for file in stage.rglob("*"):
                    if file.is_file():
                        archive.write(file, file.relative_to(tmp))
            if host == target and arch == "x86_64" and shutil.which("iscc"):
                subprocess.run(["iscc", f"/DStage={stage}", f"/DVersion={version}", f"/O{OUT}",
                                f"/F{name}-Setup", ROOT / "scripts/windows.iss"], check=True)
        else:
            shutil.copy2(ROOT / "crates/wapi-desktop/assets/Wapi.svg", stage)
            with tarfile.open(OUT / (name + ".tar.gz"), "w:gz", compresslevel=6) as archive:
                archive.add(stage, arcname="Wapi", filter=portable_owner)
            if shutil.which("dpkg-deb"):
                deb(stage, version, {"x86_64": "amd64", "aarch64": "arm64"}[arch])
    print(OUT / (name + (".zip" if windows else ".tar.gz")))


if __name__ == "__main__":
    main()
