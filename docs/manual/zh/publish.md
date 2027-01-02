# 编写 API 文档

在接口的 **文档** 标签中补充用途、参数约束和响应示例。打开底栏 **API 文档** 查看完整站点。

## 编辑与预览

选择站点和页面，用 Markdown 编写说明。在预览中检查参数表和示例。切换中英文时，先处理已过期的译文。

![API 文档编辑与预览](../../assets/docs.png)

## 导出站点

在[源码根目录](cli.md)运行以下命令，打开 `orbit-site/index.html`。每次导出请使用新目录。

```sh
wingapi --project examples/orbit-books docs validate
wingapi --project examples/orbit-books docs build --site catalog --format site --output orbit-site
```

只想分享一个文件时，移除 `--format site`，改用 `--output orbit.html`。发布前检查示例中是否有敏感数据。
