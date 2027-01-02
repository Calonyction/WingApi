# 安装与使用 CLI

[安装 WingApi](install.md)，在 **设置 → AI 接入** 中点击 **安装 CLI**，新开终端运行 `wingapi help`。下载或克隆 [WingApi 源码](https://github.com/Calonyction/WingApi)，其中包含 [Orbit Books 示例](../../../examples/orbit-books/README.md)。下文命令均在 **源码根目录** 执行，假定 `wingapi` 已加入 PATH。

如果找不到命令，可用安装包中的程序替代 `wingapi`，也可执行 `cargo build --locked -p wingapi-cli` 从源码构建。

| 平台 | 可执行文件 |
| --- | --- |
| macOS | `/Applications/WingApi.app/Contents/MacOS/wingapi-cli` |
| Windows | 安装目录下的 `.\wingapi.exe` |
| Linux | Debian 安装后用 `wingapi`，解压版在解压目录用 `./wingapi` |
| 源码构建 | `./target/debug/wingapi` 或 `.\target\debug\wingapi.exe` |

## 核对当前 CLI

macOS 和 Linux 可在终端执行以下命令。Windows 使用 `Get-Command wingapi -All` 查看路径。

```sh
command -v wingapi
wingapi ai help
wingapi load help
```

如果有多个版本，核对 AI 客户端和终端实际使用的路径。开发版的 `ai help` 包含 `run_batch_plan` 和 `--plan`，`load help` 包含 `--stages` 和 `--threshold`。同一版本号下的本机构建也可能有不同功能。

从源码更新时，在仓库根目录执行 `cargo build --locked --release -p wingapi-cli`。可直接使用 `./target/release/wingapi`，或将它安装到 PATH 中的用户目录。更新前检查旧命令是否链接到应用包，避免覆盖包内程序。随后同步更新[官方 Skill](skill.md)。

想先检查计划，可直接运行[两步测试预览](load.md)，无需启动服务。

## 发送第一个请求

**终端 1**　启动本地 Mock，保持这个终端运行。示例项目中只有 Development 环境指向这个本地服务。

```sh
wingapi --project examples/orbit-books mock start --port 8787
```

**终端 2**　运行 `GET /v1/books` 的关联用例。

```sh
wingapi --project examples/orbit-books send case_books --env Development
```

输出中应有 `"status":200` 和 `"failures":[]`。该用例检查状态码和 `$.data` 是否存在。后续 AI 示例也会用到这个 Mock。全部完成后，在终端 1 按 **Ctrl+C**，或执行 `wingapi --project examples/orbit-books mock stop`。

查看[命令参考](../../cli.zh-CN.md)和[退出码](output.md)。
