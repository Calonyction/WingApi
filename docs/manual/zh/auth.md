# 身份认证

打开请求的 **认证** 标签，按服务要求选择认证方式。

## Bearer Token

把令牌以 `token` 为名存入系统凭据库。在 Bearer 的令牌栏填 `{{vault:token}}`，不要再手动添加同名 Authorization 请求头。

## 排查 401

检查当前环境、令牌有效期和继承的认证设置。若服务依赖登录会话，请确认[同源 Cookie](settings.md) 已启用。CLI 和 AI 执行不能假定已登录桌面会话。
