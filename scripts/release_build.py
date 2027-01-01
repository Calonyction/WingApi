"""统一桌面端和 CLI 的发行构建，并检查构建机路径。"""
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target"
# Linux 的 /tmp 也用于 X11 等系统服务。为构建分配独立目录，只匹配构建专用路径。
BUILD_TMP = Path(tempfile.gettempdir())
if sys.platform == "linux" and BUILD_TMP in (Path("/tmp"), Path("/var/tmp")):
    BUILD_TMP = OUT / "wingapi-tmp"


def path_map():
    home = Path.home()
    paths = {}
    for source, dest in (
        (home, "user"),
        (os.environ.get("CARGO_HOME", home / ".cargo"), "cargo"),
        (os.environ.get("RUSTUP_HOME", home / ".rustup"), "rustup"),
        (BUILD_TMP, "tmp"),
        (ROOT, "source"),
        (OUT, "target"),
    ):
        for path in (Path(source).absolute(), Path(source).resolve()):
            if path.parent != path:
                for prefix in (str(path), path.as_posix()):
                    paths[prefix] = "/build/" + dest
    return paths


def release_env(target=None):
    env = os.environ.copy()
    if sys.platform == "linux":
        BUILD_TMP.mkdir(parents=True, exist_ok=True)
        env["TMPDIR"] = str(BUILD_TMP)
    # 保留调用者的编译参数。Rust 优先匹配最后一条规则，较长的前缀放在后面。
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        flags = env.get("RUSTFLAGS", "").split()
    paths = path_map()
    msvc = False
    if sys.platform == "win32":
        # Rust 可能使用带设备前缀或小写盘符的规范路径。
        for path, dest in list(paths.items()):
            if len(path) > 2 and path[1] == ":":
                for drive in (path[0].lower(), path[0].upper()):
                    name = drive + path[1:]
                    paths[name] = dest
                    paths["\\\\?\\" + name] = dest
        host = target or subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True)
        msvc = "-windows-msvc" in host
        if msvc:
            # 原生依赖的 C 断言会嵌入头文件路径，用 clang-cl 映射路径并保留断言。
            env.setdefault("CC", "clang-cl")
            env.setdefault("CXX", "clang-cl")
            # MSVC 链接器独立写入调试信息，发行程序中只记录 PDB 文件名。
            flags.append("-Clink-arg=/PDBALTPATH:%_PDB%")
    ordered = sorted(paths.items(), key=lambda pair: len(pair[0]))
    if sys.platform == "linux" or msvc:
        prefix = "/clang:" if msvc else ""
        opts = [f"{prefix}-ffile-prefix-map={src}={dst}" for src, dst in ordered]
        env["CC_SHELL_ESCAPED_FLAGS"] = "1"
        for key in ("CFLAGS", "CXXFLAGS"):
            env[key] = (env.get(key, "") + " " + shlex.join(opts)).strip()
    for old, new in ordered:
        flags.append(f"--remap-path-prefix={old}={new}")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(filter(None, flags))
    return env


def check_paths(program):
    data = program.read_bytes().lower()
    for prefix, category in path_map().items():
        for separator in ("/", "\\"):
            for encoding in ("utf-8", "utf-16-le"):
                offset = data.find((prefix + separator).encode(encoding).lower())
                if offset != -1:
                    # 只记录路径类型，避免构建日志显示原始目录。
                    sample = data[offset:offset + 1024].decode(encoding, "ignore").split("\0", 1)[0]
                    kind = next((k for k in (".pdb", ".rs", ".cpp", ".c", ".h") if k in sample), "其他")
                    raise SystemExit(f"{program.name} 含有构建机路径（{category}, {kind}），已停止打包")


def build(target=None):
    command = ["cargo", "build", "--locked", "--release", "--target-dir", str(OUT),
               "-p", "wingapi-desktop", "-p", "wingapi-cli", "--message-format=json-render-diagnostics"]
    if target:
        command += ["--target", target]
    programs = {}
    with subprocess.Popen(command, cwd=ROOT, env=release_env(target), stdout=subprocess.PIPE) as proc:
        for line in proc.stdout:
            msg = json.loads(line)
            if msg.get("executable"):
                programs[msg["target"]["name"]] = Path(msg["executable"])
        if proc.wait():
            raise SystemExit(proc.returncode)
    for name in ("wingapi", "wingapi-desktop"):
        check_paths(programs[name])
    return programs


def licenses(dest):
    dest.mkdir(parents=True, exist_ok=True)
    for source in (ROOT / "LICENSE", ROOT / "licenses/CPUI.LICENSE", ROOT / "licenses/CPUI.NOTICE",
                   *(ROOT / "crates/wingapi-app/vendor").glob("*.LICENSE")):
        shutil.copyfile(source, dest / source.name)
    # 安装包内的许可文件位于同一目录，源码仓库的相对链接需要调整。
    name = "THIRD_PARTY_NOTICES.md"
    text = (ROOT / name).read_text(encoding="utf-8")
    text = text.replace("](licenses/", "](").replace("](crates/wingapi-app/vendor/moment.LICENSE)", "](moment.LICENSE)")
    text = text.replace("[Moment.js 2.30.1](crates/wingapi-app/vendor/README.md)", "Moment.js 2.30.1")
    (dest / name).write_text(text.replace("[Cargo.lock](Cargo.lock)", "Cargo.lock"), encoding="utf-8")


if __name__ == "__main__":
    build()
    if len(sys.argv) > 1:
        licenses(Path(sys.argv[1]))
