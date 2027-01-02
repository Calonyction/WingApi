<p align="center">
  <img src="crates/wingapi-desktop/assets/WingApi.svg" alt="WingApi" width="96">
</p>

<h1 align="center">WingApi</h1>

<p align="center">
  <strong>更轻、更快的 API 客户端。</strong><br>
  本地存储，Git 协作。
</p>

<p align="center">
  macOS · Windows · Linux · <a href="LICENSE">GPL-3.0-only</a> &nbsp; | &nbsp; <a href="README.md">English</a>
</p>

<p align="center">
  <strong><a href="https://wingapi.github.io/zh/">官网</a></strong> ·
  <a href="https://github.com/Calonyction/WingApi/releases/latest">发布说明</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="docs/releases.md">安装指南</a> ·
  <a href="#性能基准">性能基准</a> ·
  <a href="#功能对比">功能对比</a> ·
  <a href="#项目工作流">界面预览</a> ·
  <a href="docs/manual/zh/index.md">使用文档</a> ·
  <a href="SECURITY.md">安全与隐私</a>
</p>

<p align="center">
  <a href="https://wingapi.github.io/"><img src="docs/assets/download.zh-CN.svg" alt="下载 WingApi，支持 macOS、Windows 和 Linux"></a>
</p>

## 概述

WingApi 是用 **Rust** 和 **CPUI** 构建的开源 API 客户端。一份本地接口定义即可用于桌面调试、CLI 测试和文档生成，无需 WingApi 账号。

| 核心能力 | 说明 |
| :--- | :--- |
| [极致性能](#性能基准) | 实测桌面端内存占用 [**27.5 MiB**](#桌面端性能)，CLI 串行执行 1,000 次本地 GET 请求耗时 [**366 ms**](#cli-性能)。 |
| [Git 深度集成](#本地项目与-git-协作) | 逐字段查看接口变更，识别兼容性风险，处理三方合并冲突。 |
| [AI 高度集成](#ai-与-mcp-集成) | 通过 MCP 检索接口、预览修改，分别授权编辑和发送请求。 |
| [数据自主可控](#数据控制与请求配置) | 项目保存在本地，Git 远端由你选择，密钥可存入系统凭据库。 |
| [API 文档](#api-文档) | 中英文对照编辑，支持多站点管理和离线 HTML 导出。 |

## 快速开始

[安装 WingApi](docs/releases.md) 或[从源码运行](#从源码运行)。克隆仓库或解压源码 ZIP，即可在 `examples/orbit-books` 找到 [Orbit Books](examples/orbit-books) 示例。

任选桌面端或 CLI，向本地 Mock 服务发送 `GET /v1/books`，无需 API 密钥。

### 桌面端

1. 打开项目文件夹 `examples/orbit-books`，选择 **Books → List books**。
2. 点击底部状态栏的 **Mock**，再点击 **启动 Mock**。项目里已保存的 Mock 接口共用一个本地端口。
3. 点击右上角 **×** 关闭面板，在环境菜单选择 **本地 Mock**，再点击 **发送**。响应应为 HTTP `200`，首条记录的书名为 `The Quiet Orbit`。

在接口的 **Mock** 标签页编辑响应，点击 **保存 Mock** 后，运行中的服务会自动更新。切回原环境即可发送真实请求。

从源码运行桌面端时，点击侧栏的 **+（新建或导入）**，选择调试协议。

- **SSE** 默认添加 `Accept: text/event-stream`，支持 GET 和 POST。请求头、查询参数用 JSON 对象填写，值为字符串。普通 HTTP 请求也能自动识别事件流。
- **Socket.IO** 通过 WebSocket 直连 v3/v4 服务。地址可包含查询参数，Path 和 Namespace 单独填写。发送文本或 JSON 事件时可勾选 ACK 请求回复。暂不支持 HTTP 长轮询和二进制事件。
- **MQTT** 支持 3.1.1 和 5.0，使用 `mqtt://` 或 `mqtts://` 连接。可以订阅 `books/+`，再向 `books/new` 发布消息。订阅和发布可分别选择 QoS 0、1 或 2。

切换协议或返回工作区会断开连接。Socket.IO 和 MQTT 意外断线后最多尝试重连 5 次，MQTT 会恢复已确认的订阅。两者均保留最近 200 条记录。消息密集时会显示跳过的预览数量，心跳和协议确认继续处理。

### 命令行

安装包已包含 CLI。在仓库根目录执行以下命令。若 `wingapi` 不在 `PATH` 中，请替换为[安装包中的可执行文件路径](docs/releases.md)或[本地构建路径](#从源码运行)。

**终端 1**　启动本地 Mock 服务。

```sh
wingapi --project examples/orbit-books mock start --port 8787
```

**终端 2**　运行关联用例，验证 HTTP 状态码为 `200` 且响应包含 `$.data`。

```sh
wingapi --project examples/orbit-books send case_books --env Development
```

输出中的 `"failures":[]` 表示断言全部通过。回到终端 1，按 **Ctrl+C** 停止服务。

[预览 Postman 导入结果](docs/manual/zh/import.md) · [连接 AI 客户端](docs/manual/zh/mcp.md) · [生成离线文档](#校验项目并生成离线文档)

## 性能基准

以下数据来自同一台 Mac（macOS arm64），WingApi 测试版本为 **0.1.4**。

[![最小化后进程树内存与 CLI 串行执行 1,000 个本地 GET 请求的总耗时](docs/assets/benchmarks.svg)](docs/benchmark.md)

### 桌面端性能

WingApi 使用 Rust 和 CPUI 构建原生桌面端，Postman 和 Apifox 使用 Electron。

| 桌面端 | 进程树物理内存中位数 | 进程数 | 应用磁盘占用 |
| --- | ---: | ---: | ---: |
| **WingApi 0.1.4** | **27.5 MiB** | **1** | **37.2 MiB** |
| Postman 12.42.3 | 617.8 MiB | 4 | 478.8 MiB |
| Apifox 2.8.53 | 875.5 MiB | 11 | 734.6 MiB |

窗口最小化后，每款应用采样 7 次。WingApi 的进程树内存占用中位数比 Postman 低 **95.5%**，比 Apifox 低 **96.9%**。各应用保留原有工作区，后台负载可能不同。

### CLI 性能

| CLI 测试项目 | WingApi 0.1.4 | Postman CLI 1.41.0 | Apifox CLI 2.2.4 |
| --- | ---: | ---: | ---: |
| 单次本地 GET | **13.50 ms** | 2,286.59 ms | 3,136.87 ms |
| 20 次 GET，服务端每次延迟 50 ms | **1.087 s** | 3.468 s | 3.123 s |
| 1,000 个不同路径的 GET 请求 | **0.366 s** | 11.420 s | 12.956 s |
| 1,000 个请求执行期间的峰值 RSS | **15.1 MiB** | 510.7 MiB | 570.0 MiB |

串行访问 1,000 个不同的本地路径时，WingApi 的总耗时比 Postman CLI 短 **96.8%**，比 Apifox CLI 短 **97.2%**。

三款 CLI 访问同一个本地 HTTP 服务。每组预热 1 次，轮换顺序运行 3 次，取中位数。计时从进程启动到退出，包含项目解析和请求执行，也可能受鉴权与上报影响。

[测试方法与复测脚本](docs/benchmark.md) · [桌面端原始数据](docs/measurements/desktop.csv) · [CLI 原始数据](docs/measurements/cli.json)

## 功能对比

[Git 协作](#本地项目与-git-协作) · [AI 与 MCP](#ai-与-mcp-集成) · [请求与认证](#数据控制与请求配置) · [协议与诊断](#协议调试与流量分析) · [API 文档](#api-文档) · [迁移与测试](#迁移与自动化测试) · [Mock 与压测](#mock-与性能测试)

✅ 支持　🟡 有条件支持（内测、范围受限或需外部工具）　⚪ 未内置　— 未核实

WingApi 功能以 **0.1.4** 的源码和测试为准，Postman 和 Apifox 功能依据官方资料整理。部分功能受版本或套餐限制。

[功能对比来源与核对方法](docs/comparison-sources.zh-CN.md) · 核对日期为 2027 年 1 月 1 日（UTC）

### 本地项目与 Git 协作

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| 本地调试 HTTP 请求 | ✅ | ✅ | ✅ |
| 用 Git 管理项目文件 | ✅ | ✅ | 🟡 |
| 接口变更对比 | ✅ | ✅ | ✅ |
| 选择性暂存与 Git 提交 | ✅ | 🟡 | 🟡 |
| Git 变基与储藏 | ✅ | 🟡 | 🟡 |
| Git 三方合并 | ✅ | 🟡 | 🟡 |
| Git 差异按接口字段展示 | ✅ | — | — |
| 标记字段删除、参数改为必填等风险 | ✅ | — | — |

- **WingApi** 在桌面端调用系统 Git，直接管理 YAML 接口定义、测试用例和 Markdown 文档。
- **Postman** 的 Native Git 使用 Collection v3 YAML。提交与合并在终端或 Git 客户端中完成。
- **Apifox** 的离线空间（内测）可用外部 Git 管理。云端项目支持迭代分支和 OpenAPI 仓库连接。

### AI 与 MCP 集成

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| 本地 MCP Server | ✅ | ✅ | 🟡 |
| 通过 MCP 检索接口定义 | ✅ | ✅ | 🟡 |
| 通过 MCP 修改接口或集合 | ✅ | ✅ | 🟡 |
| 通过 MCP 查看 Git 字段差异 | ✅ | — | — |
| 预览批量修改并按计划 ID 写入 | ✅ | — | — |
| 撤销最近一次批量写入 | ✅ | — | — |
| 分别授权项目写入和请求发送 | ✅ | — | — |
| 限定请求的目标地址、次数与有效期 | ✅ | — | — |

- **WingApi** 的本地 MCP 服务默认只读。桌面端的测试授权限定接口和目标地址，5 分钟内仅可执行一次。
- **Postman** 的本地 MCP 服务需要 API 密钥，可选择工具集。
- **Apifox** 使用个人访问令牌读取私有项目。新版 MCP 支持编辑接口和用例，目前处于内测阶段。

连接前请核对 AI 客户端的数据设置。客户端可能将工具输出发送给模型服务商。[安全与隐私](SECURITY.md)

### 数据控制与请求配置

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| HTTP / REST | ✅ | ✅ | ✅ |
| Query、Path 和 Header 参数 | ✅ | ✅ | ✅ |
| JSON、表单与文件上传 | ✅ | ✅ | ✅ |
| 环境变量 | ✅ | ✅ | ✅ |
| 查看变量当前值与作用域 | ✅ | ✅ | ✅ |
| 仅保存在本机的变量值 | ✅ | ✅ | ✅ |
| Cookie 管理 | ✅ | ✅ | ✅ |
| OAuth 2.0 与令牌刷新 | ✅ | ✅ | ✅ |
| 自定义 CA 与客户端证书 | ✅ | ✅ | ✅ |
| 自定义网络代理 | ✅ | ✅ | ✅ |

**WingApi** 可追踪变量来源和覆盖关系。普通本地变量默认以明文保存在 `.wingapi-local/`。请将密钥存入系统凭据库，在项目中用 `{{vault:token}}` 引用。

桌面端默认回传同源 Cookie。在 **应用设置 → Cookie** 中可按项目和环境管理。重启后保留开关设置，清空 Cookie。

**Postman** 提供 Postman Vault。**Apifox** 的变量本地值不随团队同步。

### 协议调试与流量分析

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| SSE 流式响应 | ✅ | ✅ | ✅ |
| GraphQL 查询与变量 | ✅ | ✅ | ✅ |
| WebSocket 双向消息 | ✅ | ✅ | ✅ |
| gRPC 服务反射 | ✅ | ✅ | ✅ |
| gRPC 流式调用 | ✅ | ✅ | ✅ |
| 查看实际发送的请求 | ✅ | ✅ | ✅ |
| HAR 导入 | ✅ | ✅ | ✅ |
| 浏览器扩展抓包 | ✅ | ✅ | — |
| 按 JSON Pointer 对比响应并忽略易变字段 | ✅ | — | — |

**WingApi** 支持 GraphQL 内省与本地 Schema，以及 gRPC 的一元调用、客户端流、服务端流和双向流。通过[浏览器扩展](extensions/browser)或代理捕获的请求可转为测试用例或 Mock。

### API 文档

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| 从接口定义生成文档 | ✅ | ✅ | ✅ |
| Markdown 编辑 | ✅ | ✅ | ✅ |
| 请求与响应示例 | ✅ | ✅ | ✅ |
| 同一项目维护多个文档站点 | ✅ | — | ✅ |
| 中英文原文与译文对照编辑 | ✅ | — | — |
| 缺失和过期译文提醒 | ✅ | — | — |
| 本机 AI 翻译与润色（Ollama） | ✅ | — | — |
| 导出静态站点目录 | ✅ | — | — |
| HTML 文档导出 | ✅ | — | ✅ |
| 单文件离线 HTML | ✅ | — | — |
| 在线文档托管 | 🟡 | ✅ | ✅ |
| 文档站访问控制 | 🟡 | ✅ | ✅ |
| 在发布页直接发送请求 | ⚪ | ✅ | ✅ |

- **WingApi** 默认[导出单文件 HTML](#校验项目并生成离线文档)。添加 `--format site` 可生成静态站点目录，自行部署并配置访问权限。
- **Postman** 通过 Fern 发布交互式文档。
- **Apifox** 支持多站点发布和 HTML 导出，官方资料未明确说明离线文档是否打包为单个 HTML 文件。

WingApi 文档编辑器支持多标签页和自动保存。若文件在外部发生变化，编辑器会保留当前草稿，避免覆盖外部修改。

### 迁移与自动化测试

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| cURL 导入 | ✅ | ✅ | ✅ |
| OpenAPI / Swagger 导入 | ✅ | ✅ | ✅ |
| Postman Collection 2.x 导入 | ✅ | ✅ | ✅ |
| 导入前检查脚本兼容性 | ✅ | — | — |
| 前置与后置脚本 | ✅ | ✅ | ✅ |
| JavaScript 断言 | ✅ | ✅ | ✅ |
| 提取响应值并传给后续请求 | ✅ | ✅ | ✅ |
| 测试用例关联接口定义 | ✅ | — | ✅ |
| CSV / JSON 数据驱动测试 | 🟡 | ✅ | ✅ |
| CLI 批量执行 | ✅ | ✅ | ✅ |
| JSON 与 JUnit 报告 | ✅ | ✅ | ✅ |
| 定时执行 | 🟡 | ✅ | ✅ |

**迁移**　WingApi 还支持导入 Apifox 项目和 Postman v3 HTTP 目录。脚本支持部分 `pm` API 和指定版本的单文件 CommonJS 包。[预览导入结果](docs/manual/zh/import.md)

**执行**　导入的 Postman 集合可用 CSV 或 JSON 数据逐行运行。串行请求可共享变量，并行时最多同时执行 8 个请求。定时任务由 CI 或系统调度器触发。

### Mock 与性能测试

| 功能 | WingApi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| 本地 Mock 服务 | ✅ | ✅ | ✅ |
| 使用响应示例生成 Mock | ✅ | ✅ | ✅ |
| 并发压测 | ✅ | ✅ | ✅ |
| 按固定 RPS 发起请求 | ✅ | — | — |
| 性能测试报告 | ✅ | ✅ | ✅ |

**WingApi** 可从桌面端、CLI 或 MCP 启动本地 Mock，支持自定义路径参数、状态码和延迟。通过 CLI 和 WingApi Skill 可以[自动生成虚构响应并批量配置 Mock](docs/manual/zh/mock.md)。工作区的[自动化测试](docs/manual/zh/load.md)可复用同一组步骤做功能测试和性能测试，支持固定 RPS、固定并发和阶梯加压。报告包含吞吐量、错误统计和 P50、P90、P95、P99 延迟。

## 项目工作流

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dark.png">
    <img src="docs/assets/light.png" width="100%" alt="WingApi 桌面端中的请求参数、响应内容和接口目录">
  </picture>
</p>

[Orbit Books](examples/orbit-books) 包含 64 个接口、8 个关联用例和 2 个文档站点。在已纳入 Git 管理的示例项目中，试着将 `GET /v1/books` 的 `limit` 参数从可选改为必填。

1. **评审变更**　在[接口定义](examples/orbit-books/services/books/list_books.yaml)中为 `limit` 添加 `required: true`，再到 [Git 面板](docs/git.md)查看兼容性风险提示。
2. **运行测试**　[关联用例](examples/orbit-books/cases/books.yaml)已经传入 `limit=3`。按[命令行示例](#命令行)运行 `case_books`，断言应全部通过。
3. **更新文档**　[接口文档](examples/orbit-books/docs/api/list_books.md)通过 `<Params />` 引用参数定义。[重新生成文档](#校验项目并生成离线文档)后，`limit` 会显示为必填。

| [Git 字段评审](docs/git.md) | [AI 授权配置](docs/manual/zh/mcp.md) |
| --- | --- |
| [![Git 差异](docs/assets/git.png)](docs/assets/git.png) | [![AI 授权](docs/assets/ai.png)](docs/assets/ai.png) |
| [文档编辑与预览](docs/manual/zh/publish.md) | [API 参考站点](docs/assets/reference.png) |
| [![文档编辑器](docs/assets/docs.png)](docs/assets/docs.png) | [![API 参考页](docs/assets/reference.png)](docs/assets/reference.png) |

[环境变量](docs/assets/environments.png) · [响应断言](docs/assets/checks.png) · [本地 Mock](docs/assets/mock.png) · [合并冲突](docs/assets/conflict.png) · [浏览器扩展](extensions/browser)

## 从源码运行

安装 [rustup](https://rustup.rs/) 和[平台构建依赖](CONTRIBUTING.md#build-from-source)。rustup 会按 [rust-toolchain.toml](rust-toolchain.toml) 选择 Rust 版本。以下命令均在仓库根目录执行。

**启动桌面端**

```sh
cargo run --locked -p wingapi-desktop
```

**构建 CLI**

```sh
cargo build --locked -p wingapi-cli
```

运行[命令行示例](#命令行)时，将 `wingapi` 替换为 `./target/debug/wingapi`。在 PowerShell 中使用 `.\target\debug\wingapi.exe`。

### 校验项目并生成离线文档

构建 CLI 后，运行以下命令检查示例项目、核对译文并导出 `catalog` 站点。无需启动 Mock 服务。

```sh
./target/debug/wingapi --project examples/orbit-books check
./target/debug/wingapi --project examples/orbit-books docs translations --site catalog
./target/debug/wingapi --project examples/orbit-books docs validate --site catalog
./target/debug/wingapi --project examples/orbit-books docs build --site catalog --output orbit.html
```

用浏览器打开 `orbit.html`。再次导出时请指定新文件名。[导出静态站点](docs/manual/zh/publish.md) · [CLI 命令参考](docs/cli.zh-CN.md)

## 贡献与许可

[贡献指南](CONTRIBUTING.md) · [行为准则](CODE_OF_CONDUCT.md) · [更新记录](CHANGELOG.md) · [安全问题报告](SECURITY.md#report-a-concern)

WingApi 采用 [GNU 通用公共许可证第 3 版](LICENSE)（`GPL-3.0-only`）。[第三方许可声明](THIRD_PARTY_NOTICES.md)
