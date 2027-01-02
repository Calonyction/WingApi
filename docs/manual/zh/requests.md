# 请求与响应

按 `⌘ N` 或 `Ctrl N` 新建请求。使用[示例项目](first.md)时，先启动本地 Mock。

## 发送 HTTP 请求
1. 选择 `GET`，填写 `{{baseUrl}}/v1/books`，环境选 **Development**。
2. 在 **参数** 中添加 Query 参数 `limit=3`。POST 请求可在 **正文** 中选择 JSON。
3. 用 **预览请求** 检查最终 URL 和请求头，再点击 **发送**。按 `⌘ S` 或 `Ctrl S` 保存。

## 阅读响应

先检查状态码、耗时和大小。在正文搜索 `title`，切换到响应头检查 `Content-Type`。如需验证返回值，添加[断言](tests.md)。

## GraphQL

在 **新建或导入** 中选择 GraphQL，填写端点、查询和变量。服务未开放内省时，可加载本地 Schema。检查响应里的 `errors`，即使 HTTP 状态为 200。
