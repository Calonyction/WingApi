# 安装与更新

[下载 WingApi](https://github.com/Calonyction/WingApi/releases/latest)。每个安装包都包含桌面端和 [CLI](cli.md)，无需注册。

## 选择安装包

| 系统 | 文件 | 安装方式 |
| --- | --- | --- |
| macOS | Apple Silicon 选 `arm64.dmg`，Intel 选 `x86_64.dmg` | 拖入「应用程序」 |
| Windows x64 | `Setup.exe` 或 `.zip` | 运行安装程序或完整解压 |
| Linux x64 | `.deb` 或 `.tar.gz` | 安装 Debian 包或解压运行 `wingapi-desktop` |

## 更新

保存项目并退出应用。下载同平台的新版本，对照发布页的 `SHA256SUMS` 校验文件后安装。便携版请解压到新目录，再打开原项目。

0.1.4 的 macOS 包未经公证，Windows 和 Linux 包未签名。遇到系统警告时请先核对来源和[安装说明](https://github.com/Calonyction/WingApi/blob/main/docs/releases.md)。
