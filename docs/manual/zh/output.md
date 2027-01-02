# 输出格式与退出码

`ai run` 和 `ai batch` 支持 `--format json`（默认）、`ndjson`（逐行结果）和 `junit`（CI 报告）。脚本应同时读取标准输出、标准错误和退出码。

## 退出码

| 值 | 含义 |
| --- | --- |
| 0 | 命令成功，仍要检查业务结果 |
| 1 | CLI 或本机错误 |
| 2 | 输入或项目校验失败，或普通 `send` 的 `failures` 非空 |
| 3 | 权限不足 |
| 4 | 执行或批次失败 |
| 5 | 单次 AI 运行断言失败 |
| 6 | 项目已改变，需要重新预览 |

## HTTP 错误

0.1.4 单次请求收到 4xx 或 5xx 仍可能返回 0。请显式设置预期状态码并核对断言。开发版会将未预期的 4xx 和 5xx 判为失败。

## 自动化与压测报告

- `ai batch` 的 `items` 按计划顺序排列。数据驱动时，`iteration`、`step` 和 `index` 从 0 开始，`failedAssertions` 中的已保存断言序号从 1 开始。检查 `failed` 和 `skipped`，避免把未执行项计为成功。
- `load --format ndjson` 执行时逐行输出进度，最终以 `event=summary` 的 `data` 为准。默认 JSON 直接返回报告。按 `steps` 定位慢步骤，按 `stages` 比较不同负载，`flows` 统计多步骤流程。
- 先检查退出码和 `state`。即使 `thresholds.passed=true`，仍可能因 `reason=dropped` 退出 4，表示部分计划请求没有发出。检查并发上限、响应耗时和发压机负载后再判断。
