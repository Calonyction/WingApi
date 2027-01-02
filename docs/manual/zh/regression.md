# AI 自动化测试

先按 [CLI 入门](cli.md) 启动示例 Mock。下面的命令在源码根目录运行，无需连接模型。

## 根据代码选择用例

给已安装 [Skill](skill.md) 的助手一个明确任务。

> 根据本次 Git 变更，找出受影响的 HTTP 路径和 WingApi 用例。列出正常、边界和异常输入，标出没有用例覆盖的分支。只预览，不发送。

## 运行单个用例

```sh
wingapi --project examples/orbit-books ai preview case_books --env Development
```

确认路径、环境和断言数量。只读预览中出现 `canSend:false` 是正常的。允许发送后执行以下命令。

```sh
wingapi --project examples/orbit-books ai run case_books \
  --env Development --allow-origin http://127.0.0.1:8787 \
  --allow-result '$.data[0].id'
```

## 判断是否通过

核对 `httpStatus` 为 200、两条断言通过，再查看 `result["$.data[0].id"]`。失败时报告用例、预期、实际值和缺少的证据。连接中断时先确认服务端是否已经处理写请求。

## 临时覆盖参数

```sh
printf '%s\n' '{"query":{"limit":"1"}}' |
  wingapi --project examples/orbit-books ai run case_books - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-input --allow-result '$.data[1].id'
```

若要求最多一条结果，但还能读到第二条 ID，分页检查就失败了。示例 Mock 固定返回三本书，无法验证真实分页。开发版还可选取 `$.data[*].id`，用 `resultInfo` 查看未返回字段的原因。

[批量回归与 CI 报告](ci.md)
