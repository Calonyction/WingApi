# CLI 命令参考

[English](cli.md) · [安装 CLI](manual/zh/cli.md) · [退出码](manual/zh/output.md) · [WingApi Skill](manual/zh/skill.md) · [复用测试计划](manual/zh/load.md)

基本用法为 `wingapi [--project DIR] 命令`。在包含 `wingapi.yaml` 的目录内可省略 `--project`。大写参数需替换成实际值。支持 `-` 的命令可从标准输入读取数据。

展开命令查看用法。示例在项目目录执行，请替换文件名和 ID。

## 帮助

<details>
<summary><code>help</code> · <code>-h</code> · <code>--help</code> <span>命令帮助</span></summary>

查看顶层命令。

`help` · `-h` · `--help`

```sh
wingapi help
```

</details>

<details>
<summary><code>ai help</code> · <code>mock help</code> · … <span>分组帮助</span></summary>

查看各组参数和示例。不同版本支持的选项以本机帮助为准。

`ai help` · `mcp help` · `protocol help` · `mock help` · `capture help` · `load help` · `docs help`

```sh
wingapi mock help
```

</details>

## 项目与请求

<details>
<summary><code>init</code> <span>创建项目</span></summary>

创建本地项目。

`init [DIR]`

```sh
wingapi init demo
```

</details>

<details>
<summary><code>collections</code> · <code>new</code> <span>管理集合</span></summary>

列出集合或创建新集合。

`collections` · `new NAME`

```sh
wingapi collections
```

</details>

<details>
<summary><code>list</code> · <code>search</code> <span>搜索接口与用例</span></summary>

搜索接口或用例，查看 ID、方法和路径。

`list [TEXT]` · `search [TEXT]`

```sh
wingapi list books
```

</details>

<details>
<summary><code>check</code> · <code>lint</code> <span>校验项目</span></summary>

离线检查项目定义和引用。

`check` · `lint`

```sh
wingapi check
```

</details>

<details>
<summary><code>git</code> <span>查看变更</span></summary>

查看本地项目变更。

`git`

```sh
wingapi git
```

</details>

<details>
<summary><code>preview</code> · <code>curl</code> <span>预览请求</span></summary>

预览请求或生成 cURL，分享前检查敏感值。

`preview ID` · `curl ID`

```sh
wingapi preview case_books --env Development
```

</details>

<details>
<summary><code>send</code> <span>发送请求</span></summary>

发送接口或用例。`--events` 输出 SSE 事件，`--output FILE` 下载到新文件。

`send ID [--env NAME] [--var KEY=VALUE] [--allow-scripts] [--allow-upload] [--capture]`

```sh
wingapi send case_books --env Development
```

</details>

<details>
<summary><code>case</code> <span>保存用例</span></summary>

保存关联用例，省略 `--bind` 则保存快照。

`case ID NAME [--bind] [--status 200]`

```sh
wingapi case list_books "Check status" --bind --status 200
```

</details>

<details>
<summary><code>diff</code> <span>对比响应</span></summary>

对比两份响应文件，可加 `--ignore-volatile` 忽略易变字段。

`diff BEFORE AFTER`

```sh
wingapi diff before.json after.json --ignore-volatile
```

</details>

<details>
<summary><code>protocol</code> <span>协议调试</span></summary>

执行协议配置。`protocol help` 提供 WebSocket 和 gRPC 示例。

`protocol FILE`

```sh
wingapi protocol request.json
```

</details>

<details>
<summary><code>verify</code> · <code>probe /lab/echo</code> <span>本机检查</span></summary>

运行内置导入校验或本机网络探测。这两条命令直接执行，不加 `--project`。

`verify` · `probe /lab/echo`

```sh
wingapi verify
```

</details>

## AI 自动化与 MCP

<details>
<summary><code>ai tools</code> · <code>ai TOOL</code> <span>工具列表与调用</span></summary>

列出只读工具和输入格式，或按名称调用工具。JSON 可用 - 从标准输入读取。

`ai tools` · `ai TOOL [JSON]`

```sh
wingapi ai tools
```

</details>

<details>
<summary><code>ai search</code> · <code>ai get</code> · <code>ai preview</code> <span>查找与预览</span></summary>

搜索、查看定义、预览请求。

`ai search [TEXT]` · `ai get ID` · `ai preview ID`

```sh
wingapi ai preview case_books --env Development
```

</details>

<details>
<summary><code>ai run</code> <span>单次执行</span></summary>

运行一个接口或用例。用 --allow-input 允许临时输入。参见[参数覆盖](manual/zh/regression.md)。

`ai run ID [JSON] --allow-origin ORIGIN`

```sh
wingapi ai run case_books --env Development --allow-origin http://127.0.0.1:8787
```

</details>

<details>
<summary><code>ai batch</code> <span>批量回归</span></summary>

保存以下内容为 `flow.json`。两种测试共用这份有序步骤。

```json
{"requests":[{"id":"case_books"},{"id":"case_authors"}]}
```

```sh
wingapi ai run_batch_plan --plan flow.json --env Development \
  --allow-run case_books --allow-run case_authors --allow-origin http://127.0.0.1:8787 --max-runs 2
wingapi ai batch --plan flow.json --env Development \
  --allow-run case_books --allow-run case_authors --allow-origin http://127.0.0.1:8787 --max-runs 2
```

第一条命令只预览，第二条会发送请求。执行前查看 `steps`、`count` 和 `truncated`。预览最多列出前 100 步，发送前逐步复核来源。可用 `--plan -` 读取标准输入。

- 按集合只执行用例时使用 `{"collectionId":"books","kind":"Case"}` 和 `--allow-collection books`。省略 `kind` 默认选原接口，可能包含写入。
- 功能测试可加 `"iterations":3` 或传入 `--data rows.csv --allow-input`（也支持 JSON 对象数组），二者互斥。每轮独立，串行步骤可传变量和可选的 `--cookies`。并行度 1–8，并行步骤互相隔离。
- `--max-runs` 按步骤数乘轮数授权，最多 2000 次。执行可选 `--format json|ndjson|junit`。参见[批量回归与 CI](manual/zh/ci.md)。

</details>

<details>
<summary><code>ai plan</code> · <code>ai apply</code> · <code>ai undo</code> <span>项目变更</span></summary>

预览、保存或撤销项目变更。

`ai plan -` · `ai apply PLAN_ID - --allow-write` · `ai undo UNDO_ID --allow-write`

```sh
wingapi ai plan - < changes.json
```

</details>

<details>
<summary><code>ai import_plan</code> · <code>ai import_apply</code> <span>导入</span></summary>

预览或应用导入。

`ai import_plan -` · `ai import_apply - --allow-write`

```sh
wingapi ai import_plan - < import.json
```

</details>

<details>
<summary><code>ai capture_list</code> · <code>ai capture_plan</code> · <code>ai capture_apply</code> <span>抓包转换</span></summary>

加 --allow-capture --capture-file HAR 读取摘要，转换需 --allow-values，保存另需 --allow-write。

`ai capture_list` · `ai capture_plan -` · `ai capture_apply PLAN_ID -`

```sh
wingapi ai capture_list --allow-capture --capture-file sample.har
```

</details>

<details>
<summary><code>mcp config</code> · <code>mcp</code> <span>连接 AI 客户端</span></summary>

生成客户端配置或启动 MCP 服务。默认只读。

`mcp config [--allow-mock]` · `mcp [--stdio]`

```sh
wingapi mcp config
```

</details>

## 导入与脚本依赖

<details>
<summary><code>import</code> <span>导入项目</span></summary>

支持文件、Postman 目录或标准输入。先用 --dry-run 检查兼容性。

`import FILE [--dry-run]`

```sh
wingapi import sample.json --dry-run
```

</details>

<details>
<summary><code>postman-run</code> <span>执行集合</span></summary>

运行 Postman 集合，可用 CSV 或 JSON 驱动。

`postman-run COLLECTION --allow-origin ORIGIN [--data FILE]`

```sh
wingapi postman-run collection.json --allow-origin http://127.0.0.1:8787 --data tests.csv
```

</details>

<details>
<summary><code>packages list</code> · <code>packages install</code> · <code>packages remove</code> <span>脚本依赖</span></summary>

列出、安装或移除指定版本的脚本包。

`packages list` · `packages install NAME@VERSION [--file PATH]` · `packages remove NAME@VERSION`

```sh
wingapi packages list
```

</details>

## Mock、抓包与压测命令

<details>
<summary><code>mock list</code> · <code>mock save</code> · <code>mock remove</code> <span>配置响应</span></summary>

查看、保存或删除 Mock。

`mock list` · `mock save ID [--status CODE] [--body FILE] [--delay-ms N]` · `mock remove ID`

```sh
wingapi mock list
```

</details>

<details>
<summary><code>mock start</code> · <code>mock status</code> · <code>mock stop</code> <span>控制服务</span></summary>

启动、查看或停止本地服务。

`mock start [--port PORT]` · `mock status` · `mock stop`

```sh
wingapi mock start --port 8787
```

</details>

<details>
<summary><code>mock describe</code> · <code>mock generate</code> · <code>mock batch</code> · <code>mock reload</code> <span>批量生成 · 开发版</span></summary>

开发版 · 读取结构、生成、批量配置和重载。

`mock describe ID` · `mock generate ID --model NAME` · `mock batch FILE [--dry-run]` · `mock reload`

```sh
wingapi mock describe --collection books --replace
```

</details>

<details>
<summary><code>capture start</code> · <code>capture browser-files</code> <span>开始抓包</span></summary>

启动抓包或导出浏览器扩展。

`capture start ORIGIN` · `capture browser-files DIR`

```sh
wingapi capture start http://127.0.0.1:8787
```

</details>

<details>
<summary><code>capture list</code> · <code>capture get</code> · <code>capture diff</code> <span>查看记录</span></summary>

列出、查看或对比 HAR 记录。

`capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER`

```sh
wingapi capture list sample.har --filter books
```

</details>

<details>
<summary><code>capture import</code> <span>转换记录</span></summary>

将记录转为 api、case 或 mock，默认仅预览。

`capture import HAR [--as TYPE] [--apply]`

```sh
wingapi capture import sample.har --as case
```

</details>

<details>
<summary><code>load</code> <span>接口压测</span></summary>

预览压测计划。仅在授权的非生产环境加 --confirm-test 执行。

```sh
wingapi load case_books --env Development --allow-origin http://127.0.0.1:8787
wingapi load --plan flow.json --env Development --allow-origin http://127.0.0.1:8787 \
  --stages 2:5s,5:5s --concurrency 4 --interval 1s --threshold 'p95<500,errorRate<1%'
```

- 用 ID 压测单个接口或用例，或复用上面的 `flow.json`。支持 1–100 个同源串行步骤，每步仅填 `id`。支持 GET、HEAD 和明确授权的 POST（另加 `--allow-post`），保留声明式断言和非临时后置提取。禁止脚本、前置操作、上传和重定向。步骤失败结束本轮。
- 固定速率用 `--rps N --duration S`，固定并发用 `--vus N --duration S`，阶梯模式用 `--stages RPS:秒数,...`。全流程合计最多 100 HTTP 请求/秒、32 并发、60 秒，另可加 `--warmup 0..10`。超时用 `--timeout-ms`。用 `--data FILE` 循环读取 CSV/JSON，`--cookies` 仅在当轮共享。
- 确认目标、请求上限和副作用后才加 `--confirm-test`。执行时加 `--format ndjson` 可读进度和最终汇总。检查 `state`、`reason`、`dropped`、`stages`、`intervals`、`steps` 和 `flows`。延迟以毫秒计。默认要求零失败，可用 `errorRate` 指定容许范围。阈值未通过、无样本、漏发等失败退出 4。
- MCP 单独启动 `mcp --allow-load-plan flow.json --env Development --allow-origin http://127.0.0.1:8787 --stages 2:5s,5:5s`，单项用 `--allow-load ID`。同一连接先调用 `load_plan`，再用返回的 `planId` 调用 `load_start`，通过 `load_status` 查询或 `load_stop` 停止。启动后 5 分钟内仅能授权执行一次。

</details>

## 文档与站点

<details>
<summary><code>docs sites</code> · <code>docs list</code> · <code>docs translations</code> <span>站点与翻译</span></summary>

查看站点、页面和翻译进度。

`docs sites` · `docs list` · `docs translations`

```sh
wingapi docs sites
```

</details>

<details>
<summary><code>docs tree</code> · <code>docs set-tree</code> <span>站点目录</span></summary>

查看或更新大纲。

`docs tree` · `docs set-tree FILE --if-match VERSION`

```sh
wingapi docs tree --site catalog
```

</details>

<details>
<summary><code>docs get</code> · <code>docs generate</code> <span>读取与生成</span></summary>

读取或生成页面。

`docs get ID` · `docs generate ID`

```sh
wingapi docs get list_books
```

</details>

<details>
<summary><code>docs check</code> · <code>docs preview</code> <span>校验与预览</span></summary>

检查或预览草稿。

`docs check ID [FILE]` · `docs preview ID [FILE]`

```sh
wingapi docs preview list_books draft.md
```

</details>

<details>
<summary><code>docs set</code> <span>保存页面</span></summary>

按版本保存。set 和 set-tree 均支持 --dry-run。

`docs set ID FILE --if-match VERSION`

```sh
wingapi docs set list_books draft.md --if-match VERSION --dry-run
```

</details>

<details>
<summary><code>docs validate</code> · <code>docs build</code> <span>验证与导出</span></summary>

校验文档、导出单页 HTML 或静态站点。

`docs validate` · `docs build --output FILE` · `docs build --format site --output DIR`

```sh
wingapi docs build --site catalog --output catalog.html
```

</details>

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
| 搜索与查看 | `api_search` · `api_get` · `model_search` · `model_get` |
| 预览与执行 | `run_plan` · `run_batch_plan` |
| 评审与编辑 | `change_plan` · `change_preview` · `change_apply` · `change_undo` |
| 脚本与历史 | `script_scan` · `script_check` · `git_status` · `git_diff` · `git_history` · `activity_list` |
| 导入与抓包 | `import_plan` · `import_apply` · `capture_list` · `capture_get` · `capture_diff` · `capture_har` · `capture_status` · `capture_clear` · `capture_plan` · `capture_apply` |
| 运行会话 | `run_start` · `run_get` · `run_list` · `run_diff` · `run_cancel` |

可用工具取决于授权。将相同授权参数传给 `ai tools` 查看工具列表。每次 CLI 调用都创建新会话，连续查询运行状态请使用同一个 MCP 连接。

## 相关指南

- <a id="mcp"></a>[MCP](manual/zh/mcp.md)
- <a id="导入预览"></a>[迁移项目](manual/zh/import.md)
- <a id="文档导出"></a>[编写与导出 API 文档](manual/zh/publish.md)
- <a id="生成与批量配置本地-mock"></a>[本地 Mock 与批量生成](manual/zh/mock.md)
