# 从其他工具迁移

已有 Postman、Apifox、OpenAPI 或 cURL 数据时，可直接导入一个空项目。

## 先预览再导入
1. 打开 **新建或导入 → 导入**，选择文件或粘贴内容。单条请求也可以直接粘贴 cURL。
2. 点击 **预览导入**，检查接口数量、用例和未识别字段。需要脚本时才勾选包含前后置操作。
3. 点击 **确认导入**。核对[变量](variables.md)和测试地址后，先发送一个只读请求。

## 导入预览

在源码根目录用 CLI 检查示例文件。保留 `--dry-run` 不会写入项目。

```sh
wingapi --project examples/orbit-books import fixtures/postman.json --include-steps --dry-run
```

Postman 脚本只支持部分 `pm` API。先检查[脚本](scripts.md)和凭据引用，再决定是否启用。
