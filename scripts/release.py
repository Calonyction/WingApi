#!/usr/bin/env python3
"""提交 WingApi 工作区并推送正式版标签，由 GitHub Actions 构建和发布。"""
import argparse
import os
import plistlib
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "Cargo.toml"
LOCK = ROOT / "Cargo.lock"
INFO = ROOT / "crates/wingapi-desktop/assets/Info.plist"
LOG = ROOT / "CHANGELOG.md"
REPO = "https://github.com/Calonyction/WingApi"
VERSION = r"(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}"


def git(*args):
    return subprocess.check_output(["git", *args], text=True).rstrip()


def changes():
    return git("--no-optional-locks", "-c", "core.quotePath=false", "status", "--short", "--untracked-files=all")


def number(version):
    return tuple(map(int, version.split(".")))


def changelog(version, previous, message):
    text = LOG.read_text(encoding="utf-8")
    heading = f"## {version}"
    entry = re.search(rf"^{re.escape(heading)}$\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if entry:
        if message or not entry[1].strip():
            sys.exit(f"请直接编辑 CHANGELOG.md 已有的 {heading} 段落并去掉 -m。")
        return text, entry[1].strip()

    if message:
        notes = message
    else:
        subjects = git("log", "--no-merges", "--format=%s", f"{previous}..HEAD").splitlines()
        changes = [f"- {s}" for s in subjects if s]
        changes.append(f"[完整变更]({REPO}/compare/{previous}...v{version})")
        notes = "\n".join(changes)
    first = text.index("\n## ")
    return text[:first] + f"\n{heading}\n\n{notes}\n" + text[first:], notes


def prepare(version, log):
    original = {p: p.read_bytes() for p in (MANIFEST, LOCK, INFO, LOG)}
    try:
        manifest = MANIFEST.read_text(encoding="utf-8")
        manifest = re.sub(r'(?m)^(version = ")[^"]+"$', rf'\g<1>{version}"', manifest, count=1)
        if tomllib.loads(manifest)["workspace"]["package"]["version"] != version:
            sys.exit("无法更新 Cargo.toml 工作区版本。")
        MANIFEST.write_text(manifest, encoding="utf-8")
        info = plistlib.loads(original[INFO])
        info["CFBundleShortVersionString"] = version
        info["CFBundleVersion"] = str(int(info["CFBundleVersion"]) + 1)
        xml = INFO.read_text(encoding="utf-8")
        for key in ("CFBundleShortVersionString", "CFBundleVersion"):
            xml = re.sub(rf"(<key>{key}</key>\s*<string>)[^<]+", rf"\g<1>{info[key]}", xml)
        if plistlib.loads(xml.encode()) != info:
            sys.exit("无法更新 macOS 应用版本。")
        INFO.write_text(xml, encoding="utf-8")
        LOG.write_text(log, encoding="utf-8")
        subprocess.run(["cargo", "update", "--workspace", "--offline"], check=True)
    except (Exception, SystemExit, KeyboardInterrupt):
        for path, data in original.items():
            path.write_bytes(data)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", nargs="?", help="正式版号，例如 0.2.0，默认递增补丁版本")
    parser.add_argument("-m", "--message", type=str.strip, help="发布说明，默认使用上次正式版以来的提交标题和对比链接")
    parser.add_argument("--dry-run", action="store_true", help="仅用本地信息预览，不修改文件或推送")
    parser.add_argument("-y", "--yes", action="store_true", help="确认提交所有未忽略的改动并发布，跳过交互")
    args = parser.parse_args()
    os.chdir(ROOT)
    if git("branch", "--show-current") != "main":
        sys.exit("请在 main 分支发布。")
    if any(Path(git("rev-parse", "--git-path", name)).exists()
           for name in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge")):
        sys.exit("请先完成正在进行的 Git 操作。")
    if not args.dry_run:
        git("fetch", "--tags", "origin", "main")
        git("merge-base", "--is-ancestor", "FETCH_HEAD", "HEAD")

    tags = [t for t in git("tag", "--list", "v*").splitlines() if re.fullmatch("v" + VERSION, t)]
    if not tags:
        sys.exit("未找到正式版标签，请先获取远端标签。")
    previous = max(tags, key=lambda t: number(t[1:]))
    if not args.dry_run and not git("ls-remote", "--refs", "origin", f"refs/tags/{previous}"):
        sys.exit(f"最新标签 {previous} 只存在于本地，请先检查上次推送。")
    major, minor, patch = number(previous[1:])
    current = tomllib.loads(MANIFEST.read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    version = (args.version or f"{major}.{minor}.{patch + 1}").removeprefix("v")
    if not re.fullmatch(VERSION, version) or number(version) <= number(previous[1:]) or number(version) < number(current):
        sys.exit(f"请输入高于 {previous} 且不低于工作区版本 {current} 的正式版号。")
    tag = "v" + version
    git("merge-base", "--is-ancestor", previous, "HEAD")
    head = git("rev-parse", "HEAD")
    status = changes()
    if not status and git("rev-parse", f"{previous}^{{commit}}") == head:
        sys.exit(f"自 {previous} 以来没有新改动。")
    log, notes = changelog(version, previous, args.message)
    remote = re.sub(r"(https?://)[^/]+@", r"\1", git("remote", "get-url", "--push", "origin"))
    print(f"发布 WingApi {tag} → {remote} (main)")
    print("将按工作区最终内容提交全部改动，包括未跟踪文件和删除操作")
    print(status or "工作区干净")
    print("自动更新 Cargo.toml、Cargo.lock、Info.plist 和 CHANGELOG.md")
    print(f"\n发布说明\n{notes}\n", flush=True)
    if args.dry_run:
        return
    if not args.yes and input("确认提交并推送 main 和版本标签？[y/N] ").strip().lower() not in ("y", "yes"):
        return

    if git("branch", "--show-current") != "main" or head != git("rev-parse", "HEAD") or status != changes():
        sys.exit("分支或改动清单已变化，请重新运行脚本。")
    prepare(version, log)
    git("add", "-A")
    title = f"发布 WingApi {version}"
    git("commit", "-m", title)
    if changes():
        sys.exit("提交后仍有未提交的改动，请检查后重新运行脚本。")
    git("tag", "-a", tag, "-m", title)
    try:
        # 同一次推送更新两个引用，远端拒绝任一引用时不会只更新其中一个。
        git("push", "--atomic", "origin", "refs/heads/main", f"refs/tags/{tag}")
    except subprocess.CalledProcessError:
        sys.exit(f"已保留本地提交和标签。核对远端后重试 git push --atomic origin main {tag}")
    print(f"已推送 {tag}，等待 GitHub Actions 测试和构建。")
    print(f"{REPO}/actions/workflows/desktop.yml?query=branch%3A{tag}")
    print(f"构建成功后查看 {REPO}/releases/tag/{tag}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as e:
        if e.cmd[1] == "merge-base":
            sys.exit("本地 main 不包含远端 main 或最新正式版，请先同步。")
        sys.exit(f"执行失败：{' '.join(e.cmd)}")
    except (OSError, ValueError, EOFError) as e:
        sys.exit(f"发布中止：{e}")
