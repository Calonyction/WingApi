# MCP 接入

MCP 让 AI 客户端在指定的 WingApi 项目里搜索接口、预览请求和调用工具。以下接入方式任选一种，建议从只读模式开始。

## 桌面端接入

1. 打开目标项目，进入 **设置 → AI 接入**，保留 **只读**。
2. 已安装 Codex CLI 时，点击 **安装 MCP 到 Codex**，再点击 **检测连接**。其他客户端可打开 **手动配置**，复制 MCP 配置。
3. 重新连接客户端，让 AI 调用 `capabilities_get` 核对 `projectId`，然后用 `api_search` 搜索、`run_plan` 预览用例。默认只读连接应显示 `write:false` 和 `execution:null`。

![桌面端授权面板](../../assets/ai.png)

## 命令行生成配置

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

## 授权一次测试请求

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

## 权限与数据

| 参数 | 授权范围 |
| --- | --- |
| `--allow-run ID` · `--allow-origin ORIGIN` | 仅允许指定 ID 和来源。来源只写协议、主机和可选端口，不带路径。 |
| `--allow-input` · `--allow-result PATH` | 允许覆盖请求参数或读取指定响应字段。 |
| `--allow-values` · `--allow-scripts` | 分别允许读取脱敏定义及脚本源码、执行脚本。先检查继承的脚本。 |
| `--allow-write` · `--allow-delete` | 应用预览过的修改。删除需要两项权限。发送请求需单独授权。 |
| `--allow-mock` · `--allow-capture` | 按需开放本地 Mock 控制或抓包工具。 |

不要把令牌和授权密钥放入共享配置或命令历史。AI 本地运行时，`--env-file FILE` 可读取值为字符串的 JSON 对象。连接前检查 AI 客户端会向模型服务商发送哪些数据。参见[安全与隐私](../../../SECURITY.md)。
