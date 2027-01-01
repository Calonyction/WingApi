# Changelog

## 0.1.4

WingApi’s first public release brings the desktop app and CLI together around one local API project. Open a folder, send a request and review the changes in Git. No WingApi account is required.

### ✨ Features

- Debug HTTP, GraphQL, WebSocket and gRPC calls. Inspect server-sent events as they arrive.
- Review field-level changes in Git, spot potential breaking changes and resolve three-way merge conflicts.
- Connect an AI client over local MCP. Start with read-only access and grant permission to edit files or send requests separately.
- Write API documentation in English and Simplified Chinese. Track outdated translations and export a static site or a single offline HTML file.
- Run the Orbit Books example against a local mock server, then run the same test cases from the CLI.

### ⚡ Workflow improvements

- Desktop HTTP and GraphQL requests now reuse same-origin cookies by default. Open **Settings → Cookies** to manage each project and environment independently.
- Clear cookies individually or all at once. WingApi remembers the setting across restarts and keeps cookie values in memory only.
- Browse the API reference in a continuous sidebar that follows the current section.

<details>
<summary>中文更新日志</summary>

WingApi 首次公开发布。桌面端与 CLI 共用本地 API 项目，打开文件夹即可调试接口、运行测试并通过 Git 评审变更，无需注册 WingApi 账号。

### ✨ 主要功能

- 支持 HTTP、GraphQL、WebSocket 和 gRPC 调试，可实时查看 SSE 事件。
- 在 Git 中逐字段查看接口差异，识别兼容性风险，处理三方合并冲突。
- 通过本地 MCP 接入 AI 客户端。默认只读，修改项目和发送请求分别授权。
- 中英文对照编写 API 文档，检查过期译文，导出静态站点或单文件离线 HTML。
- 使用内置的 Orbit Books 示例和本地 Mock 服务调试接口，在 CLI 中复用同一组测试用例。

### ⚡ 体验优化

- 桌面端 HTTP 和 GraphQL 请求默认自动回传同源 Cookie。在 **应用设置 → Cookie** 中按项目和环境独立管理。
- 支持单条删除和一键清空。重启后保留开关设置，Cookie 内容仅存于内存。
- API 文档侧栏连续展示目录，随阅读位置高亮当前章节。

</details>
