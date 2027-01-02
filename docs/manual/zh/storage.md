# 数据存储与安全

项目保存在本机文件夹中。提交 Git 或打包前，逐项检查以下内容。

| 路径 | 内容 |
| --- | --- |
| `wingapi.yaml` | 集合、环境定义、共享变量 |
| `services/` | 请求、脚本和 Mock 响应 |
| `cases/` · `models/` | 用例、断言和模型 |
| `docs/` | 站点目录及中英文内容 |
| `.wingapi-local/` | 本机明文变量，排除在 Git 和压缩包之外 |

## 保护凭据

密钥存入[系统凭据库](auth.md)。分享 cURL、导出文档或将结果交给 AI 前，检查正文、请求头和示例中的敏感内容。参见[安全说明](https://github.com/Calonyction/WingApi/blob/main/SECURITY.md)。
