# 安装 WingApi Skill

先[安装 CLI](cli.md)。Skill 告诉 Codex 和 Claude Code 如何查找接口、预览请求和判断测试结果。

## 手动安装

从[主分支](https://github.com/Calonyction/WingApi/tree/main/skills/wingapi)复制整个 `wingapi` 文件夹，保留 `references/` 和 `agents/`。若已有同名目录，请先检查其内容。

| 客户端 | 安装后的文件 |
| --- | --- |
| Codex | `$HOME/.agents/skills/wingapi/SKILL.md` |
| Claude Code | `$HOME/.claude/skills/wingapi/SKILL.md` |

开发版若有 **设置 → AI 接入 → 官方 Skill**，也可以直接选择客户端安装。

## 已有安装如何更新

桌面安装器会保留已有同名目录。更新时先备份自定义内容，再从与 CLI 相同的源码版本同步 `SKILL.md`、`references/workflows.md` 和 `agents/openai.yaml`。两个客户端分别读取各自的目录。新建对话后，先让助手报告实际使用的 CLI 路径和可用命令。

Skill 可直接调用 CLI，无需启用 MCP。若使用 [MCP](mcp.md)，请单独核对服务启动命令和授权。更新 Skill 不会改变已有连接。

## 验证安装

在源码目录开启新对话，输入以下内容。预期能找到 `case_books`。

```text
使用 WingApi Skill 检查 examples/orbit-books。列出 Books 的用例，在 Development 环境预览 Check books。不要发送请求或修改文件。
```

## 让 AI 复用同一组用例

> 使用 WingApi Skill，在 examples/orbit-books 的 Development 环境按顺序预览 case_books 和 case_authors。然后复用这两个步骤，预览 2 RPS 持续 5 秒、4 RPS 持续 5 秒的阶梯压测。只允许 http://127.0.0.1:8787。列出方法、断言数和请求上限，不发送请求，不修改项目。

预期功能计划为 2 次，压测上限为 30 次，实际发送 0 次。对照[可执行示例](load.md)核验。授权功能回归后，仍需单独确认压测范围。
