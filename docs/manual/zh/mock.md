# 本地 Mock

后端还没准备好时，用本地服务返回预设的状态码和响应正文。

## 启动与验证

1. 进入 **扩展 → 本地 Mock**。选择目标接口，检查方法、路径、响应正文和延迟。
2. 选择端口并启动服务。在测试环境中把 `baseUrl` 指向显示的本机地址。
3. 预览并发送请求。若返回 404，对照路由检查方法和路径。结束后停止服务。

![本地 Mock 路由](../../assets/mock.png)

[Orbit Books](first.md) 的响应是静态的。修改分页参数不会影响记录数，写请求也不会持久化数据。

## 批量生成（开发版）

0.1.4 暂不支持批量生成。若 `wingapi mock help` 包含 `describe` 和 `batch`，可让 [Skill](skill.md) 读取接口结构，用虚构数据生成响应，先预览差异再保存。参见[批量示例](https://github.com/Calonyction/WingApi/blob/main/skills/wingapi/references/workflows.md#local-mock)。
