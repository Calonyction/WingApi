# 安装 WingApi Skill

先[安装 CLI](cli.md)。Skill 告诉 Codex 和 Claude Code 如何查找接口、预览请求和判断测试结果。

## 手动安装

从[主分支](https://github.com/Calonyction/WingApi/tree/main/skills/wingapi)复制整个 `wingapi` 文件夹，保留 `references/` 和 `agents/`。若已有同名目录，请先检查其内容。

| 客户端 | 安装后的文件 |
| --- | --- |
| Codex | `$HOME/.agents/skills/wingapi/SKILL.md` |
| Claude Code | `$HOME/.claude/skills/wingapi/SKILL.md` |

开发版若有 **设置 → AI 接入 → 官方 Skill**，也可以直接选择客户端安装。

## 验证安装

在源码目录开启新对话，输入以下内容。预期能找到 `case_books`。

```text
使用 WingApi Skill 检查 examples/orbit-books。列出 Books 的用例，在 Development 环境预览 Check books。不要发送请求或修改文件。
```
