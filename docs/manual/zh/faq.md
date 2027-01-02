# 常见问题

## 桌面端

**找不到本地 Mock？** 0.1.4 在扩展里启用。若同时启动了 CLI Mock，先停止其中一个，避免端口冲突。

**切换环境后仍访问旧地址？** 检查请求是否写死了域名，再查看[变量来源](variables.md)。

**登录状态消失？** 重启后 Cookie 会清空。核对项目、环境和[Cookie 设置](settings.md)。

## CLI 与 AI

| 现象 | 处理方法 |
| --- | --- |
| 无法连接本地服务 | 检查 `mock status`、端口 8787 和 Development 环境。 |
| `MISSING_VARIABLES` · `NOT_READY` | 运行 `ai preview`，查看 `missingVariables` 和 `reason`，核对环境、参数、脚本和上传权限。 |
| `PERMISSION_DENIED` · `ORIGIN_DENIED` | 在同一会话通过 `capabilities_get` 核对 ID、来源、剩余额度和有效期。 |
| `PROJECT_CHANGED` | 刷新项目，重新预览并核对新计划。 |
| `TRANSPORT_FAILED` | 若 `remoteOutcome` 为 `unknown`，先核实业务记录，避免重复写入。 |
