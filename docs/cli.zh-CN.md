# CLI 与 MCP 使用指南

[English](cli.md)

用本地 Mock 跑通第一个接口，再用同一份 WingApi 项目做自动化回归，或通过 MCP 接入 AI 客户端。

## 快速开始

[安装 WingApi](releases.md)，在 **设置 → AI 接入** 中点击 **安装 CLI**，新开终端运行 `wingapi help`。下载或克隆 [WingApi 源码](https://github.com/Calonyction/WingApi)，其中包含 [Orbit Books 示例](../examples/orbit-books/README.md)。下文命令均在 **源码根目录** 执行，假定 `wingapi` 已加入 PATH。

**终端 1**　启动本地 Mock，保持这个终端运行。示例项目中只有 Development 环境指向这个本地服务。

```sh
wingapi --project examples/orbit-books mock start --port 8787
```

**终端 2**　运行 `GET /v1/books` 的关联用例。

```sh
wingapi --project examples/orbit-books send case_books --env Development
```

输出中应有 `"status":200` 和 `"failures":[]`。该用例检查状态码和 `$.data` 是否存在。后续 AI 示例也会用到这个 Mock。全部完成后，在终端 1 按 **Ctrl+C**，或执行 `wingapi --project examples/orbit-books mock stop`。

也可以在 CLI 的 Mock 运行时，用桌面端打开 `examples/orbit-books`，选择 **Books → List books** 和 **Development** 环境，点击 **发送**。第一本书应为 *The Quiet Orbit*。

## CLI 命令速查

基本用法为 `wingapi [--project DIR] 命令`。`DIR` 指向包含 `wingapi.yaml` 的目录，在该目录内可省略 `--project`。大写参数要替换成实际值。支持 `-` 的命令可从标准输入读取数据。多行示例使用 POSIX Shell 语法。

如果找不到命令，可用安装包中的程序替代 `wingapi`，也可执行 `cargo build --locked -p wingapi-cli` 从源码构建。

| 平台 | 可执行文件 |
| --- | --- |
| macOS | `/Applications/WingApi.app/Contents/MacOS/wingapi-cli` |
| Windows | 安装目录下的 `.\wingapi.exe` |
| Linux | Debian 安装后用 `wingapi`，解压版在解压目录用 `./wingapi` |
| 源码构建 | `./target/debug/wingapi` 或 `.\target\debug\wingapi.exe` |

### 帮助

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `help` · `-h` · `--help` | 查看顶层命令。 |
| `ai help` · `mcp help` · `protocol help` · `mock help` · `capture help` · `load help` · `docs help` | 查看各组参数和示例。不同版本支持的选项以本机帮助为准。 |

### 项目与请求

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `init [DIR]` | 创建本地项目。 |
| `collections` · `new NAME` | 列出集合或创建新集合。 |
| `list [TEXT]` · `search [TEXT]` | 搜索接口或用例，查看 ID、方法和路径。 |
| `check` · `lint` | 离线检查项目定义和引用。 |
| `git` | 查看本地项目变更。 |
| `preview ID` · `curl ID` | 预览请求或生成 cURL，分享前检查敏感值。 |
| `send ID` | 发送接口或用例。`--events` 输出 SSE 事件，`--output FILE` 下载到新文件。 |
| `case ID NAME [--bind] [--status 200]` | 保存关联用例，省略 `--bind` 则保存快照。 |
| `diff BEFORE AFTER` | 对比两份响应文件，可加 `--ignore-volatile` 忽略易变字段。 |
| `protocol FILE` | 执行协议配置。`protocol help` 提供 WebSocket 和 gRPC 示例。 |
| `verify` · `probe /lab/echo` | 运行内置导入校验或本机网络探测。这两条命令直接执行，不加 `--project`。 |

### AI 自动化与 MCP

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `ai tools` · `ai TOOL [JSON]` | 列出只读工具和输入格式，或按名称调用工具。JSON 可用 - 从标准输入读取。 |
| `ai search [TEXT]` · `ai get ID` · `ai preview ID` | 搜索、查看定义、预览请求。 |
| `ai run ID [JSON] --allow-origin ORIGIN` | 运行一个接口或用例。用 --allow-input 允许临时输入。 |
| `ai batch - --allow-origin ORIGIN --max-runs N` | 从标准输入读取批次。按集合执行需加 --allow-collection ID。 |
| `ai plan -` · `ai apply PLAN_ID - --allow-write` · `ai undo UNDO_ID --allow-write` | 预览、保存或撤销项目变更。 |
| `ai import_plan -` · `ai import_apply - --allow-write` | 预览或应用导入。 |
| `ai capture_list` · `ai capture_plan -` · `ai capture_apply PLAN_ID -` | 加 --allow-capture --capture-file HAR 读取摘要，转换需 --allow-values，保存另需 --allow-write。 |
| `mcp config [--allow-mock]` · `mcp [--stdio]` | 生成客户端配置或启动 MCP 服务。默认只读。 |

查看 [AI 工具速查](#ai-工具速查) 了解可用的 TOOL 名称。

### 导入与脚本依赖

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `import FILE [--dry-run]` | 支持文件、Postman 目录或标准输入。先用 --dry-run 检查兼容性。 |
| `postman-run COLLECTION --allow-origin ORIGIN [--data FILE]` | 运行 Postman 集合，可用 CSV 或 JSON 驱动。 |
| `packages list` · `packages install NAME@VERSION [--file PATH]` · `packages remove NAME@VERSION` | 列出、安装或移除指定版本的脚本包。 |

### Mock、抓包与压测命令

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `mock list` · `mock save ID` · `mock remove ID` | 查看、保存或删除 Mock。 |
| `mock start [--port PORT]` · `mock status` · `mock reload` · `mock stop` | 启动、查看、重载或停止本机服务。 |
| `mock describe ID` · `mock generate ID --model NAME` · `mock batch FILE [--dry-run]` | 读取结构、生成预览、批量配置。前两项也可用 --collection ID 或 --all 选择范围。 |
| `capture start ORIGIN` · `capture browser-files DIR` | 启动抓包或导出浏览器扩展。 |
| `capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER` | 列出、查看或对比 HAR 记录。 |
| `capture import HAR [--as TYPE] [--apply]` | 将记录转为 api、case 或 mock，默认仅预览。 |
| `load ID --allow-origin ORIGIN [--confirm-test]` | 预览压测计划。仅在授权的非生产环境加 --confirm-test 执行。 |

### 文档与站点

| `wingapi` 后的命令 | 用途 |
| --- | --- |
| `docs sites` · `docs list` · `docs translations` | 查看站点、页面和翻译进度。 |
| `docs tree` · `docs set-tree FILE --if-match VERSION` | 查看或更新大纲。 |
| `docs get ID` · `docs generate ID` | 读取或生成页面。 |
| `docs check ID [FILE]` · `docs preview ID [FILE]` | 检查或预览草稿。 |
| `docs set ID FILE --if-match VERSION` | 按版本保存。set 和 set-tree 均支持 --dry-run。 |
| `docs validate` · `docs build --output FILE` · `docs build --format site --output DIR` | 校验文档、导出单页 HTML 或静态站点。 |

### 读取项目

```sh
wingapi --project examples/orbit-books check
wingapi --project examples/orbit-books list books
wingapi --project examples/orbit-books preview case_books --env Development
```

`--env NAME` 选择环境。`preview`、`curl` 和 `send` 可重复传入 `--var KEY=VALUE` 覆盖变量。先检查脚本和目标地址，再按需启用 `--allow-scripts`。文件上传需要 `--allow-upload`。客户端证书使用 `--client-cert FILE` 和 `--client-key FILE`。

## AI 自动化测试

`ai` 命令向 AI 助手和 CI 返回结构化数据。关闭桌面端也能使用，无需配置模型或 MCP 服务。先搜索用例，预览请求。

```sh
wingapi --project examples/orbit-books ai search books
wingapi --project examples/orbit-books ai get case_books
wingapi --project examples/orbit-books ai preview case_books --env Development
```

`ready:true` 表示预览准备就绪。只读模式下出现 `canSend:false` 是正常的。发送前检查方法、路径、目标环境和断言数量。

### 运行单个用例

```sh
wingapi --project examples/orbit-books ai run case_books \
  --env Development --allow-origin http://127.0.0.1:8787 \
  --allow-result '$.data' --allow-result '$.data[*].id'
```

支持列表提取的版本会在 `resultInfo["$.data"].length` 返回数量 3，在 `result["$.data[*].id"]` 返回三本书的 ID。运行 `wingapi ai help` 核对本机支持情况。旧版可用 `$.data[0].id` 逐项读取。

可重复使用 `--allow-result` 选择非敏感标量、`header.X-Trace-Id` 等响应头，或用一个 `[*]` 提取列表字段。每份响应最多选择 32 项，返回值共用 4096 字节额度。未返回的字段可能受路径、正文完整性或大小限制，先查看 `resultInfo` 再判断。

### 临时覆盖参数

```sh
printf '%s\n' '{"query":{"limit":"1"}}' |
  wingapi --project examples/orbit-books ai run case_books - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-input --allow-result '$.data'
```

`vars`、`params`、`headers`、`query`、`cookies` 的值都用字符串键值对，JSON 请求体需先序列化成 `body` 字符串。这个 Mock 使用静态响应，即使设置 `limit=1`，仍会返回三本书。已有断言检查状态码和字段存在性，无法验证真实分页逻辑。

### 批量回归

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}],"stopOnFailure":false}' |
  wingapi --project examples/orbit-books ai batch - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-run case_books --allow-run case_authors --max-runs 2
```

正常结果为 `finished=2`、`failed=0`、`skipped=0`，共四条断言通过。将 `ai batch` 替换为 `ai run_batch_plan` 可预览列表。部分目标地址和运行时检查会推迟到执行时。

> 回归测试建议明确指定用例 ID。按 `collectionId` 执行会选择集合内的原始接口，可能包含新增和删除操作，且不包含关联用例。

- 每项包含 `id`，使用 `--allow-input` 后可附加 `input`。同一 ID 搭配多组输入即可覆盖边界值。
- 默认允许发送一次。`--max-runs` 设置请求额度（1–2000 次），`--ttl` 设置授权时长（1–3600 秒）。
- 串行批次共享局部变量，加 `--cookies` 可复用同源 Cookie。独立用例可设置 `parallel`（1–8），并行时变量隔离。默认 `stopOnFailure:true`，失败后停止派发新请求。
- `ai run` 和 `ai batch` 支持 `--format json`、`--format ndjson`、`--format junit`。要保存 CI 报告，在执行命令末尾加 `--format junit > wingapi.xml`。避免为切换报告格式重复执行写请求。

## WingApi Skill

官方 Skill 教 AI 助手直接使用 CLI。在 **设置 → AI 接入 → 官方 Skill** 中选择 **安装到 Codex** 或 **安装到 Claude Code**。点击 **复制示例**，粘贴到新对话。示例包含本机 CLI 和项目路径。安装时会保留已有同名目录。

若当前版本没有安装按钮，可手动复制完整的 [Skill 目录](../skills/wingapi)，包括 `references/`。在 [Codex](https://developers.openai.com/codex/skills/) 中放到 `$HOME/.agents/skills/wingapi/`，在 [Claude Code](https://code.claude.com/docs/en/skills) 中放到 `$HOME/.claude/skills/wingapi/`。在源码仓库中可以这样提问。

```text
使用 WingApi Skill 检查 examples/orbit-books。列出 Books 的用例和预期结果，在 Development 环境预览 case_books。不要发送请求或修改文件。
```

Skill 调用的 CLI 使用本机账户权限。桌面端的 MCP 授权仅对相应的 MCP 连接生效。

## MCP

MCP 让 AI 客户端在指定的 WingApi 项目里搜索接口、预览请求和调用工具。以下接入方式任选一种，建议从只读模式开始。

### 桌面端接入

1. 打开目标项目，进入 **设置 → AI 接入 → MCP · 当前项目**，保留 **只读**。
2. 已安装 Codex CLI 时，点击 **安装 MCP 到 Codex**，再点击 **检测连接**。其他客户端可打开 **手动配置**，复制 MCP 配置。
3. 重新连接客户端，让 AI 调用 `capabilities_get` 核对 `projectId`，然后用 `api_search` 搜索、`run_plan` 预览用例。默认只读连接应显示 `write:false` 和 `execution:null`。

### 命令行生成配置

```sh
wingapi --project examples/orbit-books mcp config
```

该命令会输出使用绝对路径的配置。支持 `mcpServers` JSON 的客户端可将生成的 `wingapi` 条目合并到已有配置中，保留其他服务。若客户端分别填写命令和参数，请对应复制。以下为 macOS 配置示例。

```json
{
  "mcpServers": {
    "wingapi": {
      "command": "/Applications/WingApi.app/Contents/MacOS/wingapi-cli",
      "args": ["--project", "/Users/demo/WingApi/examples/orbit-books", "mcp"]
    }
  }
}
```

请以本机生成的路径为准。客户端会启动 `wingapi --project DIR mcp`，通过标准输入输出交换消息，无需填写 HTTP 端口。手动运行 `mcp` 后等待协议消息是正常现象。桌面端可以关闭。

### 授权一次测试请求

在桌面端选中已保存的请求和测试环境，核对目标地址，点击 **应用授权**，再更新客户端配置。桌面测试授权在五分钟内允许发送一次，使用后可撤销或恢复只读。

手动管理 MCP 时，先启动本地 Mock。将生成配置中的 `args` 替换为以下数组，并换成本机示例项目的绝对路径。

```json
[
  "--project", "/Users/demo/WingApi/examples/orbit-books", "mcp",
  "--env", "Development",
  "--allow-run", "case_books",
  "--allow-origin", "http://127.0.0.1:8787",
  "--max-runs", "1", "--ttl", "300"
]
```

重新连接后，让 AI 在同一会话用 `{"id":"case_books"}` 调用 `run_plan`，把返回的 `planId` 交给 `run_start`，再用 `runId` 调用 `run_get`。预期 HTTP 200，两条断言通过。手动启动的授权额度按服务进程计算。完成后恢复只读参数并重新连接。

### 权限与数据

| 参数 | 授权范围 |
| --- | --- |
| `--allow-run ID` · `--allow-origin ORIGIN` | 仅允许指定 ID 和来源。来源只写协议、主机和可选端口，不带路径。 |
| `--allow-input` · `--allow-result PATH` | 允许覆盖请求参数或读取指定响应字段。 |
| `--allow-values` · `--allow-scripts` | 分别允许读取脱敏定义及脚本源码、执行脚本。先检查继承的脚本。 |
| `--allow-write` · `--allow-delete` | 应用预览过的修改。删除需要两项权限。发送请求需单独授权。 |
| `--allow-mock` · `--allow-capture` | 按需开放本地 Mock 控制或抓包工具。 |

不要把令牌和授权密钥放入共享配置或命令历史。AI 本地运行时，`--env-file FILE` 可读取值为字符串的 JSON 对象。连接前检查 AI 客户端会向模型服务商发送哪些数据。参见[安全与隐私](../SECURITY.md)。

## AI 工具速查

`wingapi ai help` 显示命令语法，`wingapi ai tools` 列出只读工具和输入格式。通过 `wingapi --project DIR ai TOOL JSON` 调用工具。使用 MCP 时，以客户端当前会话列出的工具为准。

```sh
wingapi --project examples/orbit-books ai capabilities_get
wingapi --project examples/orbit-books ai project_lint
wingapi --project examples/orbit-books ai api_search '{"kind":"Case","fields":["id","method","path"],"limit":20}'
```

| 场景 | `ai` 后的命令 |
| --- | --- |
| 项目与资源 | `capabilities_get` · `project_lint` · `project_refresh` · `collection_list` · `resource_get` |
| 搜索与查看 | `search` · `get` · `api_search` · `api_get` · `model_search` · `model_get` |
| 预览与执行 | `preview` · `run_plan` · `run_batch_plan` · `run` · `batch` |
| 评审与编辑 | `change_plan` · `change_preview` · `change_apply` · `change_undo` · `plan` · `apply` · `undo` |
| 脚本与历史 | `script_scan` · `script_check` · `git_status` · `git_diff` · `git_history` · `activity_list` |
| 导入与抓包 | `import_plan` · `import_apply` · `capture_list` · `capture_get` · `capture_diff` · `capture_har` · `capture_status` · `capture_clear` · `capture_plan` · `capture_apply` |
| 运行会话 | `run_start` · `run_get` · `run_list` · `run_diff` · `run_cancel` |

可用工具取决于授权。将相同授权参数传给 `ai tools` 查看工具列表。每次 CLI 调用都创建新会话，连续查询运行状态请使用同一个 MCP 连接。

需要保存修改时，先用 `ai plan -` 预览受影响的文件，再将返回的 `planId` 和同一份 JSON 交给 `ai apply PLAN_ID - --allow-write`。项目发生变化后需重新预览。`ai undo UNDO_ID --allow-write` 可撤销最近一次可恢复的变更。参见[完整示例](../skills/wingapi/references/workflows.md)。

## 导入预览

```sh
wingapi --project examples/orbit-books import fixtures/postman.json --include-steps --dry-run
```

`import FILE` 支持导入 Postman、Apifox、OpenAPI 和 cURL 等数据。移除 `--dry-run` 前检查兼容性报告、环境地址、脚本权限和变量存储位置。支持变量存储的导入可指定 `--storage local`、`shared`、`keychain` 或 `template`。

- `postman-run COLLECTION --allow-origin ORIGIN --data FILE` 可按 CSV 或 JSON 数据逐行运行。执行前检查集合里的所有操作。
- `packages list`、`packages install NAME@VERSION` 和 `packages remove NAME@VERSION` 管理脚本依赖。WingApi 支持部分 Postman 脚本 API。

## Mock、抓包与压测

| 命令 | 用法 |
| --- | --- |
| `mock list` · `mock save ID` · `mock remove ID` | 查看、保存或移除 Mock。保存时可指定 `--status`、`--delay-ms`、`--body FILE`。 |
| `mock start` · `mock status` · `mock stop` | 在本机启动、查看或停止 Mock。`--port 0` 自动分配空闲端口。 |
| `mock describe` · `mock generate` · `mock batch` · `mock reload` | 支持这些命令的版本可读取接口结构、用本地 Ollama 模型生成示例、批量导入或重载已保存路由。先查 `mock help`，批量导入前用 `mock batch FILE --dry-run` 预览。 |
| `capture start ORIGIN` · `capture browser-files DIR` | 抓取已授权的流量或导出浏览器扩展。代理参数见 `capture help`。 |
| `capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER` | 查看、筛选或对比本地 HAR 文件中的请求。 |
| `capture import HAR --as case` | 预览转换为 `api`、`case` 或 `mock` 的结果，加 `--apply` 保存。 |

以下命令仅预览压测计划，输出应包含 `sent:0`。只有在获授权的非生产环境才添加 `--confirm-test` 执行。POST 还需 `--allow-post`。并发数、每秒请求数、预热和时长限制见 `load help`。

```sh
wingapi --project examples/orbit-books load case_books \
  --env Development --allow-origin http://127.0.0.1:8787
```

### 生成与批量配置本地 Mock

1. 执行 `wingapi --project examples/orbit-books mock describe --collection books --replace`，查看 HTTP 接口和响应结构。这里的 `--replace` 让预览包含已有 Mock 的接口，这条命令不会修改文件。
2. 让 AI 按响应结构生成虚构数据。将上一步返回的 `revision` 和 `items` 数组保存到 `mocks.json`，每项包含 `id`、`status`、`body`。参见[批量 JSON 示例](../skills/wingapi/references/workflows.md#local-mock)。如需使用本地 Ollama 模型，可用 `mock generate --collection books --model NAME --replace` 生成预览。
3. 执行 `wingapi --project examples/orbit-books mock batch mocks.json --replace --dry-run` 检查改动。确认要覆盖这些 Mock 后再移除 `--dry-run`。若要保留已有 Mock，所有步骤均省略 `--replace`。

## 文档导出

```sh
wingapi --project examples/orbit-books docs sites
wingapi --project examples/orbit-books docs translations
wingapi --project examples/orbit-books docs validate
wingapi --project examples/orbit-books docs build --site catalog --format site --output orbit-site
```

打开 `orbit-site/index.html`。每次导出选择新目录，或省略 `--format site` 并指定新 HTML 文件名来导出单文件。编辑双语文档时可用 `--lang en` 或 `--lang zh-CN` 选择语言。

- `docs list`、`docs get ID`、`docs generate ID` 分别列出、读取和生成页面。
- `docs check ID FILE` 和 `docs preview ID FILE` 检查和预览草稿。使用 `docs get ID` 返回的版本执行 `docs set ID FILE --if-match VERSION --dry-run`。
- `docs tree` 读取站点目录。用 `docs set-tree FILE --if-match VERSION --dry-run` 预览目录变更，确认后移除 `--dry-run` 写入。

## 常见问题

| 现象 | 处理方法 |
| --- | --- |
| 无法连接本地服务 | 检查 `mock status`、端口 8787 和 Development 环境。 |
| `MISSING_VARIABLES` · `NOT_READY` | 运行 `ai preview`，查看 `missingVariables` 和 `reason`，核对环境、参数、脚本和上传权限。 |
| `PERMISSION_DENIED` · `ORIGIN_DENIED` | 在同一会话通过 `capabilities_get` 核对 ID、来源、剩余额度和有效期。 |
| `PROJECT_CHANGED` | 刷新项目，重新预览并核对新计划。 |
| `TRANSPORT_FAILED` | 若 `remoteOutcome` 为 `unknown`，先核实业务记录，避免重复写入。 |

**退出码**　AI 命令中，0 表示命令成功，1 表示 CLI 错误，2 表示输入或项目校验失败，3 表示未授权，4 表示执行或批次失败，5 表示单次断言失败，6 表示项目已变化。普通 `send` 的 `failures` 非空时返回 2。请同时检查标准输出和错误输出。

当前源码版的 `send`、`ai run` 和 `ai batch` 会将非预期 HTTP 4xx、5xx 判为失败。明确断言了对应状态码，且其他检查均通过时，负向用例可以通过。旧版单次执行遇到 HTTP 错误仍可能返回 0。请同时核对 HTTP 状态、断言和预期业务结果。
