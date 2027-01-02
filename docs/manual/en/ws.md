# WebSocket and Socket.IO

Choose a connection type under **+ → New or import** in the sidebar.

## WebSocket

Enter your test service’s `ws://` or `wss://` URL, configure auth headers and connect. Send `hello` to an echo service and compare the received text. Disconnect when finished.

## Socket.IO

Use a v3/v4 server. Enter URL, Path and Namespace separately. Send an event name and JSON payload. Select ACK for acknowledgement. Only direct WebSocket connections are supported, without long polling or binary events.
