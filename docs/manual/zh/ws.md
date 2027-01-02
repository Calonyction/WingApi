# WebSocket 与 Socket.IO

在侧栏 **+ → 新建或导入** 中选择连接方式。

## WebSocket

输入测试服务的 `ws://` 或 `wss://` 地址，配置认证请求头并连接。向回显服务发送 `hello`，检查接收记录是否返回相同文本。完成后断开连接。

## Socket.IO

使用 v3/v4 服务。把连接地址、Path 和 Namespace 分开填写，发送事件名和 JSON 数据。需要服务端确认时勾选 ACK。仅支持 WebSocket 直连，不支持长轮询和二进制事件。
