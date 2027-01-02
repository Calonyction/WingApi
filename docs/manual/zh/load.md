# 接口压测

仅对已获授权的非生产环境压测。第一次练习可用[本地 Mock](first.md)。

## 预览计划

在工作区打开 **集合 ⋯ → 自动化测试**，勾选并排列步骤，先做功能测试，再切换到 **性能测试**。只测一个请求时可直接用 **请求 ⋯ → 性能测试**。选择固定 RPS、固定并发或阶梯加压。首次可设每秒 2 次、持续 10 秒。点击 **预览压测** 并核对目标地址与请求上限。

## CLI 复用两步计划

在源码根目录使用同一个 POSIX 终端执行。以下两条命令只预览，无需启动 Mock。

```sh
PLAN='{"requests":[{"id":"case_books"},{"id":"case_authors"}]}'
ORIGIN=http://127.0.0.1:8787
printf '%s' "$PLAN" | wingapi --project examples/orbit-books ai run_batch_plan --plan - \
  --env Development --allow-origin "$ORIGIN" --allow-run case_books --allow-run case_authors --max-runs 2
printf '%s' "$PLAN" | wingapi --project examples/orbit-books load --plan - \
  --env Development --allow-origin "$ORIGIN" --stages 2:5s,4:5s --interval 1s \
  --threshold 'p95<500,errorRate<1%'
```

第一次预览应返回 `count=2`。第二次应返回 `sent=0` 和 `plan.maxRequests=30`。两个步骤共用速率，预算为 2 × 5 + 4 × 5。完整跑完一轮需两次请求。

实际运行前先启动[示例 Mock](cli.md)并核对来源。功能测试将第一条命令中的 `ai run_batch_plan` 换成 `ai batch`。确认压测授权后，给第二条命令追加 `--confirm-test --format ndjson`。本地 Mock 只能验证流程和统计。

## 阅读报告

确认后开始压测。先看失败数、错误类型和实际吞吐量，再看 P95（约 95% 的请求在该时间内完成）。异常时立即停止。

每轮独立，支持声明式断言、后置变量提取和可选 Cookie。所有步骤共用 HTTP 速率上限。压测不执行脚本、上传或重定向。参见 [CLI 和 MCP 参数](../../cli.zh-CN.md)。
