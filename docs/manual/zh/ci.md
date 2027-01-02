# 批量回归与 CI/CD

在 CI 中安装 CLI、检出项目，按 [CLI 入门](cli.md) 在后台启动示例 Mock，等待端口就绪。任务结束时停止本次启动的服务。

## 运行批次

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}],"stopOnFailure":false}' |
  wingapi --project examples/orbit-books ai batch - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-run case_books --allow-run case_authors --max-runs 2 \
    --format junit > wingapi.xml
```

使用明确的用例 ID。按集合默认选择原接口，可能包含写请求。只运行关联用例时显式传入 `"kind":"Case"`，并在发送前检查预览。

## 保留结果

保留命令退出码，失败时也上传 `wingapi.xml` 作为 JUnit 报告。预期两个用例通过。需要逐项诊断时，运行前改选 [JSON 输出](output.md)，避免为生成另一份报告重复发送。
