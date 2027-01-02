# 发送第一个请求

用 Orbit Books 示例向本机发送一次请求。无需 API 密钥，也不会访问真实业务服务。

## 打开示例
1. [下载示例项目（源码 ZIP）](https://github.com/Calonyction/WingApi/archive/refs/tags/v0.1.4.zip)并解压。无需编译。
2. 在 WingApi 中打开 `examples/orbit-books` 文件夹，选择 **Development** 环境。
3. 打开 **扩展 → 本地 Mock**，启用扩展，填写端口 `8787`，点击 **启动 Mock**。

## 发送并检查结果

选择 **Books → List books**，点击 **发送**。右侧应显示 `200 OK`，第一本书的标题为 `The Quiet Orbit`。

![左侧选择接口，中间编辑参数，右侧查看响应](../../assets/light.png)

接着打开同一接口下的 **Check books**，再发送一次，查看[用例断言](tests.md)。练习结束后回到本地 Mock 停止服务。
